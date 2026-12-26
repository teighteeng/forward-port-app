//! A file of the state folder with something that the user has chosen: `saved.json` and
//! `settings.json`. Nothing can bring that back, so unlike the journal it survives a power cut, and
//! a file that cannot be read is never lost:
//!
//! - One from a newer build is never written to.
//! - Of a damaged one, a copy is made before it is replaced.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::log;
use crate::paths::{replace_file, sync_folder};
use crate::proto::reply::Error;
use crate::proto::state::FileProblem;

/// Of both files. Raise the one that changes when an older build could not read the file, would
/// lose something of it or would open something that it should not.
const VERSION: u64 = 1;

#[derive(Serialize)]
struct Stored<'a, T> {
    version: u64,
    #[serde(flatten)]
    value: &'a T,
}

#[derive(Deserialize)]
struct Version {
    version: u64,
}

pub struct Store<T> {
    file: PathBuf,
    is_fine: fn(&T) -> bool,
    /// Why it could not be read at the start. Until it is replaced.
    pub problem: Option<FileProblem>,
    /// What is in the file for certain.
    written: Option<T>,
    /// A write has failed, so it can have the old text or the new one.
    is_unsure: bool,
}

impl<T: Clone + PartialEq + Serialize + DeserializeOwned> Store<T> {
    /// Also what is in it, and `default` if there is no file or if it cannot be used. `is_fine`
    /// tells whether it has only values that an action would accept.
    pub fn open(file: PathBuf, default: T, is_fine: fn(&T) -> bool) -> (Self, T) {
        let found = read(&file, is_fine);
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let problem = found.as_ref().err().copied();
        match problem {
            None => {}
            Some(FileProblem::NeedsNewerBuild) => {
                log(&format!("{name} is from a newer build: left alone"));
            }
            Some(FileProblem::Damaged) => log(&format!("{name} cannot be read")),
        }
        let store = Self {
            file,
            is_fine,
            problem,
            written: found.as_ref().ok().cloned().flatten(),
            is_unsure: false,
        };
        (store, found.ok().flatten().unwrap_or(default))
    }

    /// What is in it for certain.
    pub fn written(&self) -> Option<&T> {
        self.written.as_ref()
    }

    pub fn is_unsure(&self) -> bool {
        self.is_unsure
    }

    /// When this returns, it is there also after a power cut. After an error, nothing may act as
    /// if it was.
    pub fn write(&mut self, value: &T) -> Result<(), Error> {
        if self.written.as_ref() == Some(value) {
            return Ok(());
        }
        self.try_write(value).map_err(|e| {
            log(&format!("cannot write {}: {e}", self.file.display()));
            Error::CannotSave
        })
    }

    fn try_write(&mut self, value: &T) -> io::Result<()> {
        // Now, and not from the start: somebody can have put another one there.
        match read(&self.file, self.is_fine) {
            Ok(_) => {}
            Err(FileProblem::NeedsNewerBuild) => {
                return Err(io::Error::other("it is from a newer build"));
            }
            Err(FileProblem::Damaged) => keep_copy(&self.file)?,
        }
        let version = VERSION;
        let mut text = serde_json::to_vec_pretty(&Stored { version, value })?;
        text.push(b'\n');
        (self.written, self.is_unsure) = (None, true);
        replace_file(&self.file, &text)?;
        (self.written, self.is_unsure, self.problem) = (Some(value.clone()), false, None);
        self.end_for_a_test();
        Ok(())
    }

    /// As in a crash after the file is written and before anybody has heard of it.
    fn end_for_a_test(&self) {
        if cfg!(debug_assertions) && self.file.with_file_name("test-end-after-saving").exists() {
            // SAFETY: only ends this process.
            unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
        }
    }
}

/// Nothing when there is no file.
fn read<T: DeserializeOwned>(
    file: &Path,
    is_fine: fn(&T) -> bool,
) -> Result<Option<T>, FileProblem> {
    match fs::read(file) {
        Ok(text) => parse(&text, is_fine).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(FileProblem::Damaged),
    }
}

fn parse<T: DeserializeOwned>(text: &[u8], is_fine: fn(&T) -> bool) -> Result<T, FileProblem> {
    let damaged = |_| FileProblem::Damaged;
    let Version { version } = serde_json::from_slice(text).map_err(damaged)?;
    if version > VERSION {
        return Err(FileProblem::NeedsNewerBuild);
    }
    let value = serde_json::from_slice(text).map_err(damaged)?;
    match is_fine(&value) {
        true => Ok(value),
        false => Err(FileProblem::Damaged),
    }
}

/// `saved.json` becomes `saved.damaged-<time>.json` as well. Without reading it, because that may
/// be what does not work.
fn keep_copy(file: &Path) -> io::Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |time| time.as_secs());
    for number in now..now + 100 {
        let copy = file.with_extension(format!("damaged-{number}.json"));
        match fs::hard_link(file, &copy) {
            Ok(()) => return file.parent().map_or(Ok(()), sync_folder),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::state::Settings;

    fn is_fine(settings: &Settings) -> bool {
        settings.scan_every_seconds > 0
    }

    const DEFAULT: Settings = Settings {
        scan_every_seconds: 10,
        auto_reconnect: true,
    };

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("fwd-store.{}.{name}", std::process::id());
            let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
            let folder = target.join(name);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn open(&self) -> (Store<Settings>, Settings) {
            Store::open(self.0.join("settings.json"), DEFAULT, is_fine)
        }

        fn files(&self) -> Vec<String> {
            let files = fs::read_dir(&self.0).unwrap();
            let name = |file: io::Result<fs::DirEntry>| file.unwrap().file_name();
            let names = files.map(|file| name(file).into_string().unwrap());
            let mut names: Vec<_> = names.collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_was_written_is_read_again() {
        let folder = Folder::new("again");
        let (mut store, value) = folder.open();
        assert_eq!((store.problem, &value), (None, &DEFAULT));
        assert!(folder.files().is_empty());
        let new = Settings {
            scan_every_seconds: 30,
            auto_reconnect: false,
        };
        store.write(&new).unwrap();
        assert_eq!(folder.open().1, new);
        assert_eq!(folder.files(), ["settings.json"]);
    }

    #[test]
    fn a_damaged_one_is_kept_and_a_newer_one_is_never_touched() {
        for (number, text) in ["", "{", r#"{"version":1}"#].iter().enumerate() {
            let folder = Folder::new(&format!("damaged{number}"));
            let file = folder.0.join("settings.json");
            fs::write(&file, text).unwrap();
            let (mut store, value) = folder.open();
            assert_eq!(store.problem, Some(FileProblem::Damaged));
            assert_eq!(value, DEFAULT);
            assert_eq!(folder.files(), ["settings.json"]);
            // Also when the new value is the default.
            store.write(&DEFAULT).unwrap();
            assert_eq!(store.problem, None);
            store.write(&DEFAULT).unwrap();
            let files = folder.files();
            assert_eq!(files.len(), 2, "{files:?}");
            assert!(files[0].starts_with("settings.damaged-"), "{files:?}");
            assert_eq!(fs::read_to_string(folder.0.join(&files[0])).unwrap(), *text);
            assert_eq!(folder.open().0.problem, None);
        }
        let value = r#""scan_every_seconds":0,"auto_reconnect":true"#;
        let bad = format!(r#"{{"version":1,{value}}}"#);
        assert_eq!(parse(bad.as_bytes(), is_fine), Err(FileProblem::Damaged));

        let folder = Folder::new("newer");
        let file = folder.0.join("settings.json");
        let newer = r#"{"version":2,"scan_every_seconds":"x"}"#;
        // Also one that comes while the daemon runs.
        let (mut early, _) = folder.open();
        fs::write(&file, newer).unwrap();
        let (mut store, _) = folder.open();
        assert_eq!(store.problem, Some(FileProblem::NeedsNewerBuild));
        for store in [&mut early, &mut store] {
            assert_eq!(store.write(&DEFAULT), Err(Error::CannotSave));
            assert_eq!(fs::read_to_string(&file).unwrap(), newer);
        }
        assert_eq!(folder.files(), ["settings.json"]);
    }
}

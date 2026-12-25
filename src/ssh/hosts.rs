//! The host names in the SSH config, and whether reading a host's settings would run a command.
//! Follows `Include` the way ssh does. ssh itself reads the config through the file that
//! [`super::command`] writes.

use std::collections::HashSet;
use std::ffi::{CStr, CString, OsStr};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::paths::Paths;

/// How deep ssh follows `Include`. Beyond that it refuses the whole config. Our own file is the
/// first level.
const MAX_DEPTH: usize = 16;

/// For all files together. A config where every file includes others twice never ends.
const MAX_FILES: usize = 2000;

const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

const SYSTEM_CONFIG: &str = "/etc/ssh/ssh_config";

#[derive(Debug, Default, PartialEq)]
pub struct Config {
    /// Only full names, in the order of the files. The system's config counts for the rest but
    /// not here: what a distribution puts there is not the user's host.
    pub names: Vec<String>,
    /// There is a `Match exec`, or a part that could hide one. Then every `ssh -G` can run
    /// commands of the config.
    pub runs_commands: bool,
    /// Another one after any change in any of the files.
    pub fingerprint: u64,
}

pub fn read(paths: &Paths) -> Config {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let home_of_ssh = super::environment::account().map(|account| account.home);
    read_as(
        paths,
        home.map(PathBuf::from).as_deref(),
        home_of_ssh.as_deref(),
    )
}

/// ssh takes the home folder from the system's list of users and not from `HOME`. When they are
/// not the same, the config of ssh is one that nobody has looked at, so it may run commands.
fn read_as(paths: &Paths, home: Option<&Path>, home_of_ssh: Option<&Path>) -> Config {
    let mut config = read_with_home(paths, home);
    let is_same = |(home, of_ssh): (&Path, &Path)| {
        home == of_ssh
            || fs::canonicalize(home)
                .ok()
                .is_some_and(|home| fs::canonicalize(of_ssh).is_ok_and(|of_ssh| home == of_ssh))
    };
    if paths.ssh_config.is_none() && !home.zip(home_of_ssh).is_some_and(is_same) {
        config.runs_commands = true;
    }
    config
}

/// `Include` looks for `~` in this home folder.
pub fn read_with_home(paths: &Paths, home: Option<&Path>) -> Config {
    let mut reader = Reader {
        home,
        takes_names: true,
        config: Config::default(),
        known: HashSet::new(),
        open: vec![],
        files: 0,
        hasher: DefaultHasher::new(),
    };
    if let Some(config) = &paths.ssh_config {
        reader.file(config, 1, &[]);
    } else {
        if let Some(home) = home {
            reader.file(&home.join(".ssh/config"), 1, &[]);
        }
        reader.takes_names = false;
        reader.file(Path::new(SYSTEM_CONFIG), 1, &[]);
    }
    let mut config = reader.config;
    config.runs_commands.hash(&mut reader.hasher);
    config.fingerprint = reader.hasher.finish();
    config
}

struct Reader<'a> {
    home: Option<&'a Path>,
    takes_names: bool,
    config: Config,
    known: HashSet<String>,
    /// Device and number of the files that are being read, to notice circles.
    open: Vec<(u64, u64)>,
    files: usize,
    hasher: DefaultHasher,
}

impl Reader<'_> {
    /// `scopes` has the patterns of every `Host` line around the `Include` that led here: ssh
    /// reads the file only for hosts that match them all.
    fn file(&mut self, path: &Path, depth: usize, scopes: &[Vec<String>]) {
        if depth >= MAX_DEPTH {
            return;
        }
        self.files += 1;
        if self.files > MAX_FILES {
            self.config.runs_commands = true;
            return;
        }
        let (id, text) = match content(path) {
            Content::Text(id, text) => (id, text),
            Content::Nothing => return,
            Content::Unknown => {
                self.config.runs_commands = true;
                return;
            }
        };
        if self.open.contains(&id) {
            return;
        }
        path.hash(&mut self.hasher);
        text.hash(&mut self.hasher);
        self.open.push(id);
        self.lines(&String::from_utf8_lossy(&text), depth, scopes);
        self.open.pop();
    }

    fn lines(&mut self, text: &str, depth: usize, outer: &[Vec<String>]) {
        let mut scopes = outer.to_vec();
        for line in text.lines() {
            // ssh stops at a NUL, and drops these at the end: also a form feed, which is no
            // space for it anywhere else.
            let line = line.split('\0').next().unwrap_or_default();
            let line = line.trim_end_matches(|c| is_space(c) || c == '\u{c}');
            let Some((keyword, rest)) = keyword(line) else {
                continue;
            };
            match keyword.to_ascii_lowercase().as_str() {
                "host" => {
                    scopes.truncate(outer.len());
                    scopes.push(words(rest));
                    self.host_line(&scopes);
                }
                "match" => {
                    // Which hosts it is for cannot be told here.
                    scopes.truncate(outer.len());
                    self.config.runs_commands |= words(rest).iter().any(|word| is_exec(word));
                }
                "include" => {
                    for word in words(rest) {
                        for path in self.included(&word) {
                            self.file(&path, depth + 1, &scopes);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The last of the scopes is the line itself.
    fn host_line(&mut self, scopes: &[Vec<String>]) {
        if !self.takes_names {
            return;
        }
        for name in scopes.last().into_iter().flatten() {
            // One that starts with "-" would be an option for ssh, and of one with a user or a
            // scheme in front, ssh looks for the rest only.
            let plain = !name.is_empty()
                && !name.starts_with('-')
                && !name.contains(['*', '?', '!', '@'])
                && !name.starts_with("ssh://");
            let applies = || scopes.iter().all(|patterns| matches(patterns, name));
            if plain && !self.known.contains(name) && applies() {
                self.known.insert(name.clone());
                self.config.names.push(name.clone());
            }
        }
    }

    /// The files that one word of an `Include` line names.
    fn included(&mut self, word: &str) -> Vec<PathBuf> {
        let Some(pattern) = self.expand(word) else {
            return vec![];
        };
        let mut full = Vec::new();
        if pattern.starts_with('/') {
            full.extend(pattern.as_bytes());
        } else {
            let (folder, rest) = match pattern.strip_prefix('~') {
                None => ("/.ssh/", pattern.as_str()),
                Some(rest) if rest.is_empty() || rest.starts_with('/') => ("", rest),
                Some(_) => {
                    // The home folder of another user: what is in there stays unknown.
                    self.config.runs_commands = true;
                    return vec![];
                }
            };
            let Some(home) = self.home else {
                return vec![];
            };
            for &byte in home.as_os_str().as_bytes() {
                if matches!(byte, b'*' | b'?' | b'[' | b'\\') {
                    full.push(b'\\');
                }
                full.push(byte);
            }
            full.extend(folder.as_bytes());
            full.extend(rest.as_bytes());
        }
        glob(&full)
    }

    /// Fills in `${NAME}` and `%d`. The other `%` letters depend on the host, so they become a
    /// `*`: that finds the files for every host. None where ssh gives up.
    fn expand(&self, word: &str) -> Option<String> {
        let mut text = String::new();
        let mut rest = word;
        while let Some(place) = rest.find(['%', '$']) {
            text.push_str(&rest[..place]);
            rest = &rest[place..];
            if let Some(after) = rest.strip_prefix("${") {
                let (name, after) = after.split_once('}')?;
                text.push_str(&super::environment::variable(name)?);
                rest = after;
            } else if let Some(after) = rest.strip_prefix('%') {
                let letter = after.chars().next()?;
                match letter {
                    '%' => text.push('%'),
                    'd' => text.push_str(self.home?.to_str()?),
                    _ => text.push('*'),
                }
                rest = &after[letter.len_utf8()..];
            } else {
                text.push('$');
                rest = &rest[1..];
            }
        }
        text.push_str(rest);
        Some(text)
    }
}

enum Content {
    Text((u64, u64), Vec<u8>),
    /// ssh finds nothing there either.
    Nothing,
    /// It is there, but reading it could take for ever.
    Unknown,
}

fn content(path: &Path) -> Content {
    // Opening a named pipe would wait for its other end.
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path);
    let Ok(file) = file else {
        return Content::Nothing;
    };
    let Ok(info) = file.metadata() else {
        return Content::Nothing;
    };
    let kind = info.file_type();
    // `/dev/null` is a usual way to say "no config".
    if kind.is_dir() || kind.is_char_device() {
        return Content::Nothing;
    }
    if !kind.is_file() || info.len() > MAX_FILE_BYTES {
        return Content::Unknown;
    }
    let mut text = Vec::new();
    match file.take(MAX_FILE_BYTES).read_to_end(&mut text) {
        Ok(_) => Content::Text((info.dev(), info.ino()), text),
        Err(_) => Content::Nothing,
    }
}

/// Sorted by name, as in ssh.
fn glob(pattern: &[u8]) -> Vec<PathBuf> {
    let Ok(pattern) = CString::new(pattern) else {
        return vec![];
    };
    // SAFETY: an all-zero `glob_t` is valid, `glob` fills it in, and what it holds is copied
    // before `globfree`, which is right after every `glob`, also after one that failed.
    unsafe {
        let mut found: libc::glob_t = std::mem::zeroed();
        let mut paths = Vec::new();
        if libc::glob(pattern.as_ptr(), 0, None, &mut found) == 0 {
            for place in 0..found.gl_pathc as usize {
                let path = CStr::from_ptr(*found.gl_pathv.add(place)).to_bytes();
                paths.push(PathBuf::from(OsStr::from_bytes(path)));
            }
        }
        libc::globfree(&mut found);
        paths
    }
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r')
}

/// The first word of a line and the rest, taken apart as ssh does: a `=` can come after the
/// word, and the word can have quotes.
fn keyword(line: &str) -> Option<(String, &str)> {
    let line = line.trim_start_matches(|c| is_space(c) || c == '=');
    let end = line.find(|c| is_space(c) || c == '=' || c == '"');
    let (word, rest) = line.split_at(end.unwrap_or(line.len()));
    if let Some(quoted) = rest.strip_prefix('"') {
        let (more, rest) = quoted.split_once('"')?;
        return Some((format!("{word}{more}"), rest.trim_start_matches(is_space)));
    }
    let rest = rest.trim_start_matches(is_space);
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    Some((word.to_string(), rest.trim_start_matches(is_space)))
}

/// Separated by spaces, unless in quotes. A `#` at the start of a word starts a comment.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = text.trim_end_matches(is_space).chars().peekable();
    loop {
        while chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
        if matches!(chars.peek(), None | Some('#')) {
            return words;
        }
        let mut word = String::new();
        let mut quote = None;
        while let Some(c) = chars.next() {
            let next = chars.peek().copied();
            match c {
                '\\' if matches!(next, Some('\'' | '"' | '\\'))
                    || (quote.is_none() && next == Some(' ')) =>
                {
                    word.extend(chars.next());
                }
                ' ' | '\t' if quote.is_none() => break,
                '\'' | '"' if quote.is_none() => quote = Some(c),
                _ if quote == Some(c) => quote = None,
                _ => word.push(c),
            }
        }
        words.push(word);
    }
}

/// `exec`, `!exec` and `exec=...` on a `Match` line.
fn is_exec(word: &str) -> bool {
    let name = word.trim_start_matches('!').split('=').next();
    name.is_some_and(|name| name.eq_ignore_ascii_case("exec"))
}

/// The patterns of a `Host` line: one of them has to match and no negated one may.
fn matches(patterns: &[String], name: &str) -> bool {
    let is_like = |pattern: &str| is_like(pattern.as_bytes(), name.as_bytes());
    let negated = |pattern: &String| pattern.strip_prefix('!').is_some_and(is_like);
    patterns.iter().any(|pattern| is_like(pattern)) && !patterns.iter().any(negated)
}

/// `*` is any text and `?` any one character.
fn is_like(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    // Behind the last star, and where the text went on after it.
    let mut star = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(b'*') => {
                p += 1;
                star = Some((p, t));
            }
            Some(&byte) if byte == b'?' || byte == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match &mut star {
                Some((after, start)) => {
                    *start += 1;
                    (p, t) = (*after, *start);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&byte| byte == b'*')
}

/// `~/` at the start of a path stands for the home folder.
pub fn expand_home(path: &str) -> Option<PathBuf> {
    let Some(rest) = path.strip_prefix("~/") else {
        return Some(PathBuf::from(path));
    };
    let mut home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    home.push("/");
    home.push(rest);
    Some(PathBuf::from(OsStr::from_bytes(&home.into_vec())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under `target`, with a home folder in it.
    struct Files(PathBuf);

    impl Files {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("target/reader-test.{}.{name}", std::process::id()));
            let this = Self(dir);
            fs::create_dir_all(this.0.join(".ssh")).unwrap();
            files.iter().for_each(|(path, text)| this.write(path, text));
            this
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// Of the file `config`.
        fn read(&self) -> Config {
            let paths = Paths {
                ssh_config: Some(self.0.join("config")),
                state_dir: PathBuf::new(),
            };
            read_with_home(&paths, Some(&self.0))
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_full_names_of_host_lines() {
        let config = "
# Host commented
Host atlas birch   # both
  HostName 192.0.2.1
  HostKeyAlias not-a-host
host=cedar
\tHOST = \"two words\" elm
Host *
Host web-? !web-1 fir
Host -oProxyCommand=evil oak me@pine ssh://yew
Host atlas
Host ash !as*
\"Host\" larch
Match host maple
";
        let files = Files::new("names", &[("config", config)]);
        let expected = [
            "atlas",
            "birch",
            "cedar",
            "two words",
            "elm",
            "fir",
            "oak",
            "larch",
        ];
        assert_eq!(files.read().names, expected);
        files.write("config", "Host");
        assert!(files.read().names.is_empty());
        files.write("config", "Host \"open end");
        assert_eq!(files.read().names, ["open end"]);
    }

    #[test]
    fn an_include_is_followed_as_ssh_does() {
        let files = Files::new(
            "include",
            &[
                (
                    "config",
                    "Include more/*.conf \"with space\" missing\n\
                     Include ~/other ${HOME_IS_NOT_SET}/x\n\
                     Host last\n",
                ),
                (".ssh/more/b.conf", "Host b"),
                (".ssh/more/a.conf", "Host a\nHost *\nInclude nested"),
                (".ssh/more/a.conf.off", "Host off"),
                (".ssh/nested", "Host nested"),
                (".ssh/with space", "Host spaced"),
                ("other", "Host home"),
            ],
        );
        let names = files.read().names;
        assert_eq!(names, ["a", "nested", "b", "spaced", "home", "last"]);
        // An absolute path, and a letter that stands for the host.
        let dir = files.0.display();
        files.write("config", &format!("Include {dir}/by-%h/%%x"));
        files.write("by-one/%x", "Host one");
        assert_eq!(files.read().names, ["one"]);
        assert!(!files.read().runs_commands);
    }

    #[test]
    fn an_include_below_a_host_line_is_only_for_that_host() {
        let files = Files::new(
            "scope",
            &[
                (
                    "config",
                    "Host a web-*\nInclude inner\nHost *\nInclude all\nMatch user x\nInclude match",
                ),
                (".ssh/inner", "Host a b web-1\nInclude deeper"),
                (".ssh/deeper", "Host web-1 web-2"),
                (".ssh/all", "Host c"),
                (".ssh/match", "Host d"),
            ],
        );
        assert_eq!(files.read().names, ["a", "web-1", "c", "d"]);
    }

    #[test]
    fn circles_and_deep_chains_end() {
        let files = Files::new(
            "circle",
            &[
                ("config", "Host a\nHost *\nInclude one"),
                (".ssh/one", "Host b\nHost *\nInclude one two two"),
                (".ssh/two", "Include one\nHost c"),
            ],
        );
        assert_eq!(files.read().names, ["a", "b", "c"]);

        for depth in 0..20 {
            let text = format!("Host n{depth}\nHost *\nInclude {}", depth + 1);
            files.write(&format!(".ssh/{depth}"), &text);
        }
        files.write("config", "Include 0");
        let names = files.read().names;
        // Our own file, `config`, then these: 16 in all.
        assert_eq!(names.last().unwrap(), "n13");

        for depth in 0..20 {
            let next = depth + 1;
            files.write(&format!(".ssh/{depth}"), &format!("Include {next} {next}"));
        }
        assert!(files.read().runs_commands, "nobody has read all of it");
    }

    #[test]
    fn a_command_in_any_file_is_found() {
        let files = Files::new("exec", &[("config", "Include ssh.conf")]);
        for (line, expected) in [
            ("Match host a exec \"true\"", true),
            ("match = !EXEC true", true),
            ("Match host=a exec=true", true),
            ("Match e\"xec\" true", true),
            ("\"Match\" exec true", true),
            ("=Match exec true", true),
            ("# Match exec true", false),
            ("Match host execbox # exec", false),
            ("Host exec", false),
        ] {
            files.write(".ssh/ssh.conf", line);
            assert_eq!(files.read().runs_commands, expected, "{line}");
        }
        // What ssh drops from the end of an `Include` line must not hide the file.
        files.write(".ssh/ssh.conf", "Host found\nMatch exec true");
        for end in [
            "\u{c}",
            " \u{c}\t\u{c}\r",
            "\0",
            "\0 more",
            "\u{c}\0x",
            "\u{c}\r\n",
        ] {
            files.write("config", &format!("Include ssh.conf{end}\nHost next"));
            let config = files.read();
            assert!(config.runs_commands, "{end:?}");
            assert_eq!(config.names, ["found", "next"], "{end:?}");
        }
        files.write("config", "Include ~somebody/config");
        assert!(files.read().runs_commands);
    }

    /// The system's own config is read too, so nothing here says that there is no command.
    #[test]
    fn a_home_that_ssh_does_not_use_could_hide_a_command() {
        let files = Files::new("home", &[(".ssh/config", "Host a"), ("other/x", "")]);
        let link = files.0.join("link");
        std::os::unix::fs::symlink(&files.0, &link).unwrap();
        let read = |config: Option<PathBuf>, home, of_ssh| {
            let paths = Paths {
                ssh_config: config,
                state_dir: PathBuf::new(),
            };
            read_as(&paths, home, of_ssh)
        };
        let (home, other) = (files.0.as_path(), files.0.join("other"));
        let same = read(None, Some(home), Some(home));
        assert_eq!(same.names, ["a"]);
        let linked = read(None, Some(&link), Some(home));
        assert_eq!(linked.runs_commands, same.runs_commands);
        for (home, of_ssh) in [
            (Some(home), Some(other.as_path())),
            (Some(home), None),
            (None, Some(home)),
        ] {
            assert!(read(None, home, of_ssh).runs_commands, "{home:?}");
        }
        // Then no home folder has a part in it.
        let config = Some(home.join(".ssh/config"));
        assert!(!read(config, Some(home), Some(&other)).runs_commands);
    }

    #[test]
    fn a_pipe_is_not_waited_for() {
        let files = Files::new("pipe", &[("config", "Include pipe\nHost a")]);
        let pipe = files.0.join(".ssh/pipe");
        let made = std::process::Command::new("mkfifo").arg(pipe).status();
        assert!(made.unwrap().success());
        let config = files.read();
        assert!(config.runs_commands);
        assert_eq!(config.names, ["a"]);
    }

    #[test]
    fn the_fingerprint_changes_with_any_file() {
        let files = Files::new("print", &[("config", "Include a"), (".ssh/a", "User x")]);
        let first = files.read().fingerprint;
        assert_eq!(files.read().fingerprint, first);
        files.write(".ssh/a", "User y");
        assert_ne!(files.read().fingerprint, first);
    }

    #[test]
    fn patterns() {
        for (pattern, text, expected) in [
            ("*", "", true),
            ("a*c*e", "abcde", true),
            ("a*c*e", "abcd", false),
            ("web-?", "web-1", true),
            ("web-?", "web-", false),
            ("web-1", "web-10", false),
            ("*b", "abab", true),
        ] {
            let result = is_like(pattern.as_bytes(), text.as_bytes());
            assert_eq!(result, expected, "{pattern} {text}");
        }
    }
}

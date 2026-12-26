//! The ssh programs of one login: the one for the host and one for each jump host. Each logs in
//! as somebody else and asks its own questions, so every question has to be matched with the
//! settings of the one that asks.

use std::process::Command;
use std::time::Duration;

use super::environment;
use super::run::run;
use super::settings::{self, Settings};
use crate::proto::Label;

/// More is a mistake in the config, and ssh would never get anywhere either.
const MAX_LEGS: usize = 16;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Way {
    /// The host itself comes first. The ssh of each one is started by the one before it, so the
    /// place here is also how deep it is below the first.
    pub legs: Vec<Leg>,
    /// This ssh puts "(user@host) " before what a server wrote, so a server cannot write a
    /// question that looks like ssh's own.
    pub marks_server_text: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    /// As in the SSH config.
    pub name: String,
    pub settings: Settings,
    /// The jump hosts before this one, when one `ProxyJump` lists them all. As for `-J`. Else its
    /// own settings say how to get there.
    pub through: Option<String>,
}

/// `command` makes a new one from [`super::command`]. Ends early where settings cannot be read:
/// then ssh itself will not get there either.
pub fn read(command: impl Fn() -> std::io::Result<Command>, host: &str) -> Way {
    let read = |name: &str, user: Option<&str>, port: Option<u16>| {
        let mut command = command().ok()?;
        if let Some(user) = user {
            command.args(["-l", user]);
        }
        if let Some(port) = port {
            command.args(["-p", &port.to_string()]);
        }
        let settings = settings::read(command, name).ok()?;
        let name = name.to_string();
        Some(Leg {
            name,
            settings,
            through: None,
        })
    };
    let mut legs: Vec<Leg> = read(host, None, None).into_iter().collect();
    let mut last = 0;
    // The ssh for the last jump host gets the others with `-J`, and the first one in the list
    // can have a `ProxyJump` of its own.
    while let Some(Leg { settings, .. }) = legs.get(last).cloned() {
        let jumps: Vec<_> = settings.jumps().collect();
        for (place, jump) in jumps.iter().enumerate().rev() {
            // ssh would take it for an option.
            if legs.len() >= MAX_LEGS || jump.name.starts_with('-') {
                break;
            }
            match read(jump.name, jump.user, jump.port) {
                Some(leg) => legs.push(Leg {
                    through: settings.jumps_before(place),
                    ..leg
                }),
                None => break,
            }
        }
        if legs.len() - 1 == last {
            break;
        }
        last = legs.len() - 1;
    }
    Way {
        legs,
        marks_server_text: marks_server_text(),
    }
}

fn marks_server_text() -> bool {
    let mut command = Command::new("ssh");
    command.arg("-V");
    environment::apply(&mut command);
    let output = run(command, b"", Duration::from_secs(5));
    let text = output.map(|output| String::from_utf8_lossy(&output.stderr).into_owned());
    text.is_ok_and(|text| is_marking(&text))
}

/// Since OpenSSH 8.5, as its source says.
fn is_marking(version: &str) -> bool {
    let numbers = version.strip_prefix("OpenSSH_").and_then(|rest| {
        let (major, rest) = rest.split_once('.')?;
        let minor: String = rest.chars().take_while(char::is_ascii_digit).collect();
        Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?))
    });
    numbers.is_some_and(|numbers| numbers >= (8, 5))
}

impl Leg {
    pub fn label(&self) -> Label {
        Label::new(&self.name)
    }

    /// The key files as ssh opens them, and names them in its questions.
    pub fn key_files(&self) -> Vec<String> {
        let files = self.settings.identity_files.iter();
        files.filter_map(|file| self.expand(file)).collect()
    }

    /// The files with known host keys.
    pub fn known_hosts(&self) -> Vec<String> {
        let settings = &self.settings;
        let user = split_files(&settings.user_known_hosts);
        let global = split_files(&settings.global_known_hosts);
        let files = user.into_iter().chain(global);
        files.filter_map(|file| self.expand(&file)).collect()
    }

    /// Fills in `~`, `${NAME}` and the letters after a `%`. None for the letters that are not
    /// worth it: then the file is only not recognized.
    fn expand(&self, path: &str) -> Option<String> {
        let home = || Some(environment::account()?.home.to_str()?.to_string());
        let mut text = String::new();
        let mut rest = path;
        if let Some(after) = path.strip_prefix("~/") {
            text = home()?;
            text.push('/');
            rest = after;
        }
        while let Some(place) = rest.find(['%', '$']) {
            text.push_str(&rest[..place]);
            rest = &rest[place..];
            if let Some(after) = rest.strip_prefix("${") {
                let (name, after) = after.split_once('}')?;
                text.push_str(&environment::variable(name)?);
                rest = after;
            } else if let Some(after) = rest.strip_prefix('%') {
                let settings = &self.settings;
                match after.chars().next()? {
                    '%' => text.push('%'),
                    'd' => text.push_str(&home()?),
                    'h' => text.push_str(&settings.address),
                    'n' => text.push_str(&self.name),
                    'p' => text.push_str(&settings.port.to_string()),
                    'r' => text.push_str(&settings.user),
                    'k' => text.push_str(settings.host_key_alias.as_ref().unwrap_or(&self.name)),
                    // SAFETY: takes nothing and cannot fail.
                    'i' => text.push_str(&unsafe { libc::getuid() }.to_string()),
                    _ => return None,
                }
                rest = &after[1..];
            } else {
                text.push('$');
                rest = &rest[1..];
            }
        }
        text.push_str(rest);
        Some(text)
    }
}

/// ssh prints several files with a space in between and without quotes, so a space only counts
/// where a new path starts.
fn split_files(text: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match files.last_mut() {
            Some(file) if !word.starts_with(['/', '~']) => {
                file.push(' ');
                file.push_str(word);
            }
            _ => files.push(word.to_string()),
        }
    }
    files
}

/// With `~` again, as people know it.
pub fn short_path(path: &str) -> Label {
    let home = environment::account().and_then(|a| a.home.to_str().map(String::from));
    let rest = home.and_then(|home| path.strip_prefix(&format!("{home}/")).map(String::from));
    match rest {
        Some(rest) => Label::new(&format!("~/{rest}")),
        None => Label::new(path),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn leg(name: &str, user: &str, address: &str, port: u16) -> Leg {
        Leg {
            name: name.into(),
            through: None,
            settings: Settings {
                user: user.into(),
                address: address.into(),
                port,
                jump_host: None,
                has_proxy_command: false,
                identity_files: vec![],
                identities_only: false,
                host_key_alias: None,
                user_known_hosts: "/made/up/known_hosts".into(),
                global_known_hosts: "/dev/null".into(),
                connect_timeout: "none".into(),
                shares_connection: false,
            },
        }
    }

    #[test]
    fn the_version_of_ssh_decides_whether_its_questions_can_be_trusted() {
        for (text, expected) in [
            ("OpenSSH_10.2p1 Ubuntu-2ubuntu3.8, OpenSSL 3.5.5", true),
            ("OpenSSH_9.9p2, LibreSSL 3.3.6", true),
            ("OpenSSH_8.5p1", true),
            ("OpenSSH_8.4p1", false),
            ("OpenSSH_7.10", false),
            ("dropbear", false),
            ("", false),
        ] {
            assert_eq!(is_marking(text), expected, "{text}");
        }
    }

    #[test]
    fn paths_are_filled_in_as_ssh_does() {
        let home = environment::account().unwrap().home;
        let home = home.to_str().unwrap();
        let leg = leg("box", "me", "192.0.2.1", 2222);
        for (path, expected) in [
            (
                "/a b/%h-%r-%p-%n",
                Some("/a b/192.0.2.1-me-2222-box".into()),
            ),
            ("~/x%%y", Some(format!("{home}/x%y"))),
            ("%d/x", Some(format!("{home}/x"))),
            ("/a/%C", None),
            ("/a/${NOT_SET_ANYWHERE}", None),
            ("/a/%", None),
        ] {
            assert_eq!(leg.expand(path), expected, "{path}");
        }
        assert_eq!(short_path(&format!("{home}/x")).as_str(), "~/x");
        assert_eq!(short_path("/x").as_str(), "/x");
        assert_eq!(split_files("/a b/c ~/d /e"), ["/a b/c", "~/d", "/e"]);
    }
}

//! The hosts added by hand and the hidden ones: `hosts.json`, and what may be in it.
//!
//! What a user types ends up in a config that ssh reads for every host, so nothing typed may
//! become a second line or another option there. [`AddedHost::check`] refuses all of that, when a
//! host is added and again when the file is read.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};

use super::hosts::expand_home;
use super::settings::Settings;
use crate::paths::{Paths, replace_file};
use crate::proto::reply::{Field, ValueProblem};
use crate::proto::state::HostsFileProblem;

/// Raise it when an older build could not read the file or would lose something of it.
const VERSION: u64 = 1;

const MAX_CHARS: usize = 255;
const MAX_PATH_CHARS: usize = 4000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddedHost {
    pub name: String,
    pub address: String,
    pub port: u16,
    pub user: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump_host: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HostsFile {
    pub added: Vec<AddedHost>,
    /// By name, also of hosts that are not in the SSH config right now.
    pub hidden: BTreeSet<String>,
}

#[derive(Serialize)]
struct Stored<'a> {
    version: u64,
    #[serde(flatten)]
    hosts: &'a HostsFile,
}

#[derive(Deserialize)]
struct Version {
    version: u64,
}

impl HostsFile {
    /// Empty when there is no file.
    pub fn read(paths: &Paths) -> Result<Self, HostsFileProblem> {
        match fs::read(paths.hosts_file()) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(HostsFileProblem::Damaged),
        }
    }

    fn parse(text: &[u8]) -> Result<Self, HostsFileProblem> {
        let damaged = |_| HostsFileProblem::Damaged;
        let Version { version } = serde_json::from_slice(text).map_err(damaged)?;
        if version > VERSION {
            return Err(HostsFileProblem::NeedsNewerBuild);
        }
        let hosts: Self = serde_json::from_slice(text).map_err(damaged)?;
        let mut names = BTreeSet::new();
        let is_fine = |host: &AddedHost| host.check().is_ok() && names.insert(host.name.clone());
        match hosts.added.iter().all(is_fine) {
            true => Ok(hosts),
            false => Err(HostsFileProblem::Damaged),
        }
    }

    pub fn write(&self, paths: &Paths) -> io::Result<()> {
        let stored = Stored {
            version: VERSION,
            hosts: self,
        };
        let mut text = serde_json::to_vec_pretty(&stored)?;
        text.push(b'\n');
        replace_file(&paths.hosts_file(), &text)
    }
}

/// What an address, a user and a path must not have, beside what is only wrong in one of them.
fn is_control(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Whether ssh takes the name apart nowhere, also after `ProxyJump`. There, "none" means that
/// there is no jump host.
pub fn is_plain_name(name: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    !name.is_empty()
        && name.len() <= MAX_CHARS
        && !name.starts_with('-')
        && name.chars().all(is_fine)
        && !name.eq_ignore_ascii_case("none")
}

fn is_address(address: &str) -> bool {
    // Nobody can mean "host:22" here: that is an IPv6 address or a mistake.
    address.parse::<Ipv6Addr>().is_ok()
        || (address.len() <= MAX_CHARS
            && !address.starts_with('-')
            && (address.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
}

/// A command in the user's config can get the user name through a shell, so nothing with a
/// meaning there is allowed. A `\` is part of names like `DOMAIN\me`.
fn is_user(user: &str) -> bool {
    let is_bad =
        |c: char| is_control(c) || c.is_whitespace() || "'\"`$%;&|<>(){}[]*?!#~".contains(c);
    user.len() <= MAX_CHARS
        && !user.starts_with('-')
        && !user.ends_with('\\')
        && !user.contains(is_bad)
}

fn is_key_file(path: &str) -> bool {
    (path.starts_with('/') || path.starts_with("~/"))
        && path.len() <= MAX_PATH_CHARS
        && !path.contains(is_control)
        // ssh puts the value of a variable there, and there is no way to say that it should not.
        && !path.contains("${")
}

impl AddedHost {
    /// Only the texts themselves. Whether names and files exist is for the caller.
    pub fn check(&self) -> Result<(), (Field, ValueProblem)> {
        let texts = [
            (
                Field::Name,
                Some(&self.name),
                is_plain_name as fn(&str) -> bool,
            ),
            (Field::Address, Some(&self.address), is_address),
            (Field::User, Some(&self.user), is_user),
            (Field::KeyFile, self.key_file.as_ref(), is_key_file),
            (Field::JumpHost, self.jump_host.as_ref(), is_plain_name),
        ];
        for (field, text, is_fine) in texts {
            match text {
                Some(text) if text.is_empty() => return Err((field, ValueProblem::Empty)),
                Some(text) if !is_fine(text) => return Err((field, ValueProblem::NotAllowed)),
                _ => {}
            }
        }
        match self.port {
            0 => Err((Field::Port, ValueProblem::NotAllowed)),
            _ => Ok(()),
        }
    }

    /// The key file as ssh gets it: with the home folder, and every `%` twice, because ssh
    /// replaces a `%` and a letter.
    fn identity_file(&self) -> Option<String> {
        let path = expand_home(self.key_file.as_ref()?)?;
        Some(path.to_str()?.replace('%', "%%"))
    }

    /// Its block in our own SSH config.
    pub fn block(&self) -> String {
        let mut text = format!(
            "Host {}\n  HostName {}\n  Port {}\n  User {}\n  CanonicalizeHostname no\n",
            self.name,
            self.address,
            self.port,
            quoted(&self.user)
        );
        if let Some(file) = self.identity_file() {
            text += &format!("  IdentityFile {}\n  IdentitiesOnly yes\n", quoted(&file));
        }
        if let Some(jump_host) = &self.jump_host {
            text += &format!("  ProxyJump {jump_host}\n");
        }
        text
    }

    /// The first field where ssh ends up with something else than what was typed.
    pub fn differs(&self, settings: &Settings) -> Option<Field> {
        let key = self.identity_file();
        let fields = [
            (
                Field::Address,
                self.address.eq_ignore_ascii_case(&settings.address),
            ),
            (Field::Port, self.port == settings.port),
            (Field::User, self.user == settings.user),
            (
                Field::KeyFile,
                self.key_file.is_none()
                    || (key.is_some()
                        && key.as_ref() == settings.identity_files.first()
                        && settings.identities_only),
            ),
            (
                Field::JumpHost,
                self.jump_host.is_none() || self.jump_host == settings.jump_host,
            ),
        ];
        (fields.into_iter()).find_map(|(field, is_same)| (!is_same).then_some(field))
    }
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> AddedHost {
        AddedHost {
            name: "web-1".into(),
            address: "192.0.2.1".into(),
            port: 22,
            user: "me".into(),
            key_file: None,
            jump_host: None,
        }
    }

    #[test]
    fn a_typed_text_never_becomes_a_line_or_an_option() {
        use Field::*;
        type Set = fn(&mut AddedHost, String);
        let fields: [(Field, Set, &[&str], &[&str]); 5] = [
            (
                Name,
                |host, text| host.name = text,
                &["a", "Web_1.example"],
                &[
                    "-oProxyCommand=x",
                    "a b",
                    "a*",
                    "a?",
                    "!a",
                    "a\nb",
                    "é",
                    "a,b",
                    "none",
                    "a@b",
                ],
            ),
            (
                Address,
                |host, text| host.address = text,
                &["example.com", "fe80::1", "::1", "a_b"],
                &[
                    "-oProxyCommand=x",
                    "a\nProxyCommand x",
                    "a b",
                    "\"a\"",
                    "%h",
                    "$HOME",
                    "host:22",
                    "[::1]",
                    "a\r",
                    "a\0",
                    "#a",
                    " a",
                    "a'",
                ],
            ),
            (
                User,
                |host, text| host.user = text,
                &["me", "DOMAIN\\me", "me@example.com", "é", "a+b"],
                &[
                    "-x",
                    "a b",
                    "a\nb",
                    "a\"",
                    "a'",
                    "%r",
                    "$x",
                    "a;b",
                    "a`b",
                    "a\\",
                    "a\u{2028}b",
                ],
            ),
            (
                KeyFile,
                |host, text| host.key_file = Some(text),
                &["~/keys/a b", "/a/100% \"x\" \\ 'y'", "/$x"],
                &[
                    "key",
                    "~me/key",
                    "/a\nProxyCommand x",
                    "/${HOME}/x",
                    "-i",
                    "/a\tb",
                ],
            ),
            (
                JumpHost,
                |host, text| host.jump_host = Some(text),
                &["edge"],
                &["-x", "a,b", "a:22", "me@a", "None", "a\nb"],
            ),
        ];
        for (field, set, good, bad) in fields {
            let check = |text: &str| {
                let mut host = host();
                set(&mut host, text.to_string());
                let lines = host.block().lines().count();
                (host.check(), lines)
            };
            for text in good {
                assert_eq!(check(text).0, Ok(()), "{field:?} {text:?}");
                assert!(check(text).1 <= 7);
            }
            for text in bad {
                let expected = Err((field, ValueProblem::NotAllowed));
                assert_eq!(check(text).0, expected, "{field:?} {text:?}");
            }
            assert_eq!(check("").0, Err((field, ValueProblem::Empty)));
            let long = format!("/{}", "a".repeat(5000));
            assert!(check(&long).0.is_err());
        }
        let no_port = AddedHost { port: 0, ..host() };
        assert_eq!(no_port.check(), Err((Port, ValueProblem::NotAllowed)));
    }

    #[test]
    fn a_file_of_another_build_or_with_a_bad_host_is_refused() {
        use HostsFileProblem::*;
        let hosts = HostsFile {
            added: vec![host()],
            hidden: ["old".to_string()].into(),
        };
        let stored = Stored {
            version: VERSION,
            hosts: &hosts,
        };
        let text = serde_json::to_string(&stored).unwrap();
        assert_eq!(HostsFile::parse(text.as_bytes()), Ok(hosts));

        let newer = text.replace("\"version\":1", "\"version\":2");
        assert_eq!(HostsFile::parse(newer.as_bytes()), Err(NeedsNewerBuild));
        // Even if nothing else in it makes sense here.
        let newer = br#"{"version":2,"added":"x"}"#;
        assert_eq!(HostsFile::parse(newer), Err(NeedsNewerBuild));

        let evil = text.replace("192.0.2.1", "a\\n ProxyCommand x");
        for bad in ["", "[]", "{}", &text[..20], &evil] {
            assert_eq!(HostsFile::parse(bad.as_bytes()), Err(Damaged), "{bad}");
        }
    }
}

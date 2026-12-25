//! A host key that is not the saved one: what ssh wrote about it, as facts. A server can write
//! into the same text (its banner), so everything has to fit the settings of the login, and the
//! command to remove the key is made from those.
//!
//! A host may say this about itself and about the hosts behind it, which it could cut off anyway.
//! It may not say it about a jump host in front of it: the user would remove a key that is right.
//! So what the text says about a jump host only counts when that one, asked alone, gives the same.

use std::fs;
use std::process::Command;
use std::time::Duration;

use super::environment;
use super::run::run;
use super::way::{Leg, Way, short_path};
use crate::proto::Label;
use crate::proto::state::Connection;

/// The text is about a jump host, and that one does not say the same.
#[derive(Debug, PartialEq)]
pub struct NotConfirmed;

/// None when the text does not say it all. Then only the text itself can be shown. `greeting_of`
/// asks a jump host alone, and gives what ssh writes then.
pub fn read(
    text: &str,
    way: &Way,
    greeting_of: impl FnOnce(&Leg) -> Option<String>,
) -> Result<Option<Connection>, NotConfirmed> {
    let Some((place, changed)) = read_place(text, way) else {
        return Ok(None);
    };
    if place == 0 {
        return Ok(Some(changed));
    }
    let leg = &way.legs[place];
    let alone = Way {
        legs: vec![leg.clone()],
        ..*way
    };
    let greeting = greeting_of(leg).ok_or(NotConfirmed)?;
    match read_place(&greeting, &alone) {
        Some((_, mut changed)) => {
            if let Connection::HostKeyChanged { jump_host, .. } = &mut changed {
                *jump_host = Some(leg.label());
            }
            Ok(Some(changed))
        }
        None => Err(NotConfirmed),
    }
}

/// Also which leg of the way it is about.
fn read_place(text: &str, way: &Way) -> Option<(usize, Connection)> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let end = " has changed and you have requested strict checking.";
    let last = lines.iter().rposition(|line| line.ends_with(end))?;
    let name = lines[last].strip_prefix("Host key for ")?;
    let name = name.strip_suffix(end)?;
    // ssh cuts it too.
    let place = way.legs.iter().position(|leg| {
        let key_name = leg.settings.key_name();
        key_name.len() <= 200 && key_name == name
    })?;
    let leg = &way.legs[place];

    let before = &lines[..last];
    let sent = "The fingerprint for the ";
    let start = before.iter().rposition(|line| line.starts_with(sent))?;
    let key_type = before[start].strip_prefix(sent)?;
    let key_type = key_type.strip_suffix(" key sent by the remote host is")?;
    let fingerprint = before.get(start + 1)?.trim_end_matches('.');
    let offending = before.iter().rev().find_map(|line| {
        let (_, place) = line.strip_prefix("Offending ")?.split_once(" key in ")?;
        let (file, number) = place.rsplit_once(':')?;
        Some((file, number.parse::<usize>().ok()?))
    });
    let (file, number) = offending?;
    if !leg.known_hosts().iter().any(|known| known == file) {
        return None;
    }
    let changed = Connection::HostKeyChanged {
        key_type: Label::new(key_type),
        saved_fingerprint: saved_fingerprint(file, number),
        fingerprint: Label::new(fingerprint),
        remove_command: remove_command(file, name)?,
        jump_host: None,
    };
    Some((place, changed))
}

fn remove_command(file: &str, name: &str) -> Option<Label> {
    let command = match short_path(file).as_str() {
        // The one that ssh-keygen takes by itself.
        "~/.ssh/known_hosts" => format!("ssh-keygen -R {}", quoted(name)),
        _ => format!("ssh-keygen -f {} -R {}", quoted(file), quoted(name)),
    };
    // A command that lost a character is another command.
    let label = Label::new(&command);
    (label.as_str() == command).then_some(label)
}

/// For any shell. zsh takes brackets for a pattern.
fn quoted(word: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-:@+,".contains(c);
    match word.chars().all(is_plain) {
        true => word.to_string(),
        false => format!("'{}'", word.replace('\'', r"'\''")),
    }
}

fn saved_fingerprint(file: &str, number: usize) -> Option<Label> {
    let text = fs::read(file).ok()?;
    let line = text
        .split(|&byte| byte == b'\n')
        .nth(number.checked_sub(1)?)?;
    let mut command = Command::new("ssh-keygen");
    command.args(["-l", "-f", "-"]);
    environment::apply(&mut command);
    // Without an end of the line it reads nothing.
    let output = run(command, &[line, b"\n"].concat(), Duration::from_secs(5)).ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let fingerprint = text.split(' ').nth(1).filter(|_| output.status.success())?;
    Some(Label::new(fingerprint))
}

#[cfg(test)]
mod tests {
    use super::super::way::tests::leg;
    use super::*;

    fn said(host: &str, file: &str) -> String {
        format!(
            "@@@@@@@\r\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\r\n\
             The fingerprint for the ED25519 key sent by the remote host is\nSHA256:new.\r\n\
             Please contact your system administrator.\r\n\
             Add correct host key in {file} to get rid of this message.\r\n\
             Offending RSA key in {file}:7\r\n\
             Host key for {host} has changed and you have requested strict checking.\r\n\
             Host key verification failed.\r\n"
        )
    }

    #[test]
    fn the_facts_have_to_fit_the_login() {
        let way = Way {
            legs: vec![
                leg("box", "me", "192.0.2.1", 22),
                leg("gate", "jump", "192.0.2.9", 2222),
            ],
            marks_server_text: true,
        };
        let file = "/made/up/known_hosts";
        let changed = |jump: Option<&str>, remove: &str| {
            Ok(Some(Connection::HostKeyChanged {
                key_type: "ED25519".into(),
                saved_fingerprint: None,
                fingerprint: "SHA256:new".into(),
                remove_command: remove.into(),
                jump_host: jump.map(Label::from),
            }))
        };
        let nobody = |_: &Leg| panic!("no jump host has to be asked");
        assert_eq!(
            read(&said("192.0.2.1", file), &way, nobody),
            changed(None, "ssh-keygen -f /made/up/known_hosts -R 192.0.2.1")
        );
        let gate = "[192.0.2.9]:2222";
        // The type of the key and its print come from the jump host itself.
        let of_target = said(gate, file).replace("SHA256:new", "SHA256:made-up");
        let greeting = |text: String| {
            |leg: &Leg| {
                assert_eq!(leg.name, "gate");
                Some(text)
            }
        };
        assert_eq!(
            read(&of_target, &way, greeting(said(gate, file))),
            changed(
                Some("gate"),
                "ssh-keygen -f /made/up/known_hosts -R '[192.0.2.9]:2222'"
            )
        );
        // It says something else: about the host behind it, for example.
        for text in [String::new(), said("192.0.2.1", file)] {
            assert_eq!(read(&of_target, &way, greeting(text)), Err(NotConfirmed));
        }
        assert_eq!(read(&of_target, &way, |_| None), Err(NotConfirmed));
        for text in [
            said("192.0.2.3", file),
            said("192.0.2.1", "/home/me/something/else"),
            said("192.0.2.1", file).replace("Offending", "x"),
            String::new(),
        ] {
            assert_eq!(read(&text, &way, nobody), Ok(None), "{text}");
        }
    }

    #[test]
    fn a_command_can_be_pasted() {
        assert_eq!(quoted("/a-b/c_d.e:1"), "/a-b/c_d.e:1");
        assert_eq!(quoted("a b"), "'a b'");
        assert_eq!(quoted("$(x)'`"), r"'$(x)'\''`'");
        assert_eq!(quoted("~/x"), "'~/x'");
        assert_eq!(remove_command("/a\u{202e}b", "x"), None);
    }
}

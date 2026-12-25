//! A host key that is not the saved one: what ssh wrote about it, as facts. A server can write
//! into the same text (its banner), so everything has to fit the settings of the login, and the
//! command to remove the key is made from those.

use std::fs;
use std::process::Command;
use std::time::Duration;

use super::environment;
use super::run::run;
use super::way::{Way, short_path};
use crate::proto::Label;
use crate::proto::state::Connection;

/// None when the text does not say it all. Then only the text itself can be shown.
pub fn read(text: &str, way: &Way) -> Option<Connection> {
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
    Some(Connection::HostKeyChanged {
        key_type: Label::new(key_type),
        saved_fingerprint: saved_fingerprint(file, number),
        fingerprint: Label::new(fingerprint),
        remove_command: remove_command(file, name)?,
        jump_host: (place > 0).then(|| leg.label()),
    })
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
            Some(Connection::HostKeyChanged {
                key_type: "ED25519".into(),
                saved_fingerprint: None,
                fingerprint: "SHA256:new".into(),
                remove_command: remove.into(),
                jump_host: jump.map(Label::from),
            })
        };
        assert_eq!(
            read(&said("192.0.2.1", file), &way),
            changed(None, "ssh-keygen -f /made/up/known_hosts -R 192.0.2.1")
        );
        assert_eq!(
            read(&said("[192.0.2.9]:2222", file), &way),
            changed(
                Some("gate"),
                "ssh-keygen -f /made/up/known_hosts -R '[192.0.2.9]:2222'"
            )
        );
        for text in [
            said("192.0.2.3", file),
            said("192.0.2.1", "/home/me/something/else"),
            said("192.0.2.1", file).replace("Offending", "x"),
            String::new(),
        ] {
            assert_eq!(read(&text, &way), None, "{text}");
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

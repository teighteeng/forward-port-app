//! Reads what `ss -ltnp` prints.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::proto::Label;
use crate::proto::state::ListeningPort;

/// One entry per port and program. Lines it does not understand are left out.
pub fn parse<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<ListeningPort> {
    let mut found: BTreeMap<(u16, Option<Label>), Vec<Label>> = BTreeMap::new();
    for line in lines {
        let Some((addresses, port)) = local_address(line) else {
            continue;
        };
        let known = found.entry((port, program(line))).or_default();
        for address in addresses {
            let address = Label::new(&address.to_string());
            if !known.contains(&address) {
                known.push(address);
            }
        }
    }
    let entries = found.into_iter();
    let entries = entries.map(|((port, program), addresses)| ListeningPort {
        port,
        addresses,
        program,
        usually: None,
        system: false,
    });
    entries.collect()
}

/// What `ss -tan` still shows of a port that was closed.
#[derive(Debug, PartialEq)]
pub enum Left {
    Nothing,
    /// Only connections that one side has ended.
    Ending,
    Open,
}

/// `ours` is where the port listened. Another program can have the same port on another address.
/// Empty: nobody knows, so everything counts.
pub fn left_of_port<'a>(lines: impl Iterator<Item = &'a str>, ours: &[Label]) -> Left {
    let mut left = Left::Nothing;
    for line in lines {
        if !ours.is_empty() && !can_be_of(line, ours) {
            continue;
        }
        match line.split_whitespace().next() {
            // The heading, and connections that both sides have ended.
            None | Some("State" | "TIME-WAIT") => {}
            Some("FIN-WAIT-1" | "FIN-WAIT-2" | "CLOSE-WAIT" | "LAST-ACK" | "CLOSING") => {
                left = Left::Ending;
            }
            _ => return Left::Open,
        }
    }
    left
}

/// Also when the line cannot be read.
fn can_be_of(line: &str, ours: &[Label]) -> bool {
    let Some((addresses, _)) = any_address(line) else {
        return true;
    };
    let is_ours = |address: IpAddr| ours.iter().any(|our| our.as_str().parse() == Ok(address));
    let all = |address: &IpAddr| match address {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    // A connection has one address, also when the port listens on all of them.
    let is_connection = line.split_whitespace().next() != Some("LISTEN");
    (addresses.iter()).any(|address| is_ours(*address) || is_connection && is_ours(all(address)))
}

fn local_address(line: &str) -> Option<(Vec<IpAddr>, u16)> {
    let is_listening = line.split_whitespace().next() == Some("LISTEN");
    any_address(line).filter(|_| is_listening)
}

/// `LISTEN 0 128 127.0.0.1:5432 0.0.0.0:* ...`
fn any_address(line: &str) -> Option<(Vec<IpAddr>, u16)> {
    let mut words = line.split_whitespace();
    let (address, port) = words.nth(3)?.rsplit_once(':')?;
    let port = port.parse().ok()?;
    // `[::1]`, `127.0.0.53%lo`, `[fe80::1]%eth0`
    let address = address.split('%').next()?;
    let address = address.trim_start_matches('[').trim_end_matches(']');
    if address == "*" {
        // One socket for both.
        let both = [Ipv4Addr::UNSPECIFIED.into(), Ipv6Addr::UNSPECIFIED.into()];
        return Some((both.to_vec(), port));
    }
    // `::ffff:127.0.0.1` is an IPv4 address on an IPv6 socket.
    let address: IpAddr = address.parse().ok()?;
    Some((vec![address.to_canonical()], port))
}

/// `users:(("nginx",pid=12,fd=6),("nginx",pid=13,fd=6))`. The first one is enough: they share
/// the socket.
fn program(line: &str) -> Option<Label> {
    let (_, users) = line.split_once("users:((\"")?;
    let (name, _) = users.split_once("\",pid=")?;
    Some(Label::new(name)).filter(|name| !name.as_str().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ended_connections_are_nothing() {
        let left = |states: &[&str]| {
            let lines = states
                .iter()
                .map(|state| format!("{state} 0 0 127.0.0.1:80 x"));
            let lines: Vec<_> = ["State Recv-Q".into()].into_iter().chain(lines).collect();
            left_of_port(lines.iter().map(String::as_str), &[])
        };
        assert_eq!(left(&[]), Left::Nothing);
        assert_eq!(left(&["TIME-WAIT"]), Left::Nothing);
        assert_eq!(left(&["TIME-WAIT", "FIN-WAIT-2"]), Left::Ending);
        for state in ["LISTEN", "ESTAB", "SYN-RECV", "NEW-WORD"] {
            assert_eq!(left(&["CLOSE-WAIT", state]), Left::Open);
        }
    }

    #[test]
    fn only_our_addresses_are_left() {
        let left = |line: &str, ours: &[&str]| {
            let ours: Vec<Label> = ours.iter().map(|&address| address.into()).collect();
            left_of_port([line].into_iter(), &ours)
        };
        let private = ["127.0.0.1", "::1"];
        let public = ["0.0.0.0", "::"];
        for (line, is_private, is_public) in [
            ("LISTEN 0 5 127.0.0.1:80 0.0.0.0:*", true, false),
            ("LISTEN 0 5 [::1]:80 [::]:*", true, false),
            ("LISTEN 0 5 *:80 *:*", false, true),
            ("LISTEN 0 5 192.0.2.7:80 0.0.0.0:*", false, false),
            ("ESTAB 0 0 127.0.0.1:80 127.0.0.1:9", true, true),
            ("ESTAB 0 0 [::ffff:127.0.0.1]:80 [::1]:9", true, true),
            ("ESTAB 0 0 192.0.2.7:80 192.0.2.8:9", false, true),
            ("ESTAB 0 0 [2001:db8::7]:80 [2001:db8::8]:9", false, true),
            ("ESTAB something else", true, true),
        ] {
            let expected = |is_ours| if is_ours { Left::Open } else { Left::Nothing };
            assert_eq!(left(line, &private), expected(is_private), "{line}");
            assert_eq!(left(line, &public), expected(is_public), "{line}");
            assert_eq!(left(line, &[]), Left::Open);
        }
        // Without IPv6, another program can have the port there.
        assert_eq!(
            left("ESTAB 0 0 [::1]:80 [::1]:9", &["0.0.0.0"]),
            Left::Nothing
        );
    }

    #[test]
    fn reads_every_form_of_address_and_name() {
        // From iproute2 6.x, with names and addresses changed.
        let text = r#"State  Recv-Q Send-Q  Local Address:Port  Peer Address:PortProcess
LISTEN 0      4096    127.0.0.53%lo:53         0.0.0.0:*
LISTEN 0      128           0.0.0.0:22         0.0.0.0:*    users:(("sshd",pid=1,fd=3))
LISTEN 0      128              [::]:22            [::]:*    users:(("sshd",pid=1,fd=4))
LISTEN 0      511           0.0.0.0:80         0.0.0.0:*    users:(("nginx",pid=12,fd=6),("nginx",pid=13,fd=6))
LISTEN 0      5                   *:8080             *:*    users:(("java",pid=9,fd=9))
LISTEN 0      5  [::ffff:127.0.0.1]:9000             *:*    users:(("tmux: server",pid=9,fd=9))
LISTEN 0      5    [fe80::1]%eth0:9001            [::]:*
LISTEN 0      5         127.0.0.1:5173         0.0.0.0:*    users:(("vite",pid=5,fd=9))
LISTEN 0      5             [::1]:5173            [::]:*    users:(("node",pid=6,fd=9))
LISTEN 0      5         127.0.0.1:99999        0.0.0.0:*
LISTEN 0      5
nonsense
"#;
        let ports: Vec<_> = parse(text.lines())
            .into_iter()
            .map(|port| {
                let addresses: Vec<_> = port.addresses.iter().map(Label::as_str).collect();
                let program = port.program.map_or(String::new(), String::from);
                format!("{} {} {program}", port.port, addresses.join(","))
            })
            .collect();
        let expected = [
            "22 0.0.0.0,:: sshd",
            "53 127.0.0.53 ",
            "80 0.0.0.0 nginx",
            "5173 ::1 node",
            "5173 127.0.0.1 vite",
            "8080 0.0.0.0,:: java",
            "9000 127.0.0.1 tmux: server",
            "9001 fe80::1 ",
        ];
        assert_eq!(ports, expected);
    }
}

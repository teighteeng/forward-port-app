//! Reads what `ss -ltnp` and `ss -tan` print.

use super::rows::{ALL_V4, ALL_V6, Phase, Row, address};
use crate::proto::Label;

/// `LISTEN 0 128 127.0.0.1:5432 0.0.0.0:* ...`. `None` for the heading.
pub fn row(line: &str) -> Option<Row> {
    let mut words = line.split_whitespace();
    let phase = match words.next()? {
        "State" => return None,
        "LISTEN" => Phase::Listening,
        "FIN-WAIT-1" | "FIN-WAIT-2" | "CLOSE-WAIT" | "LAST-ACK" | "CLOSING" => Phase::Ending,
        "TIME-WAIT" => Phase::Ended,
        _ => Phase::Open,
    };
    let local = words.nth(2).and_then(|word| word.rsplit_once(':'));
    Some(Row {
        phase,
        port: local.and_then(|(_, port)| port.parse().ok()),
        addresses: match local {
            // One socket for both.
            Some(("*", _)) => vec![ALL_V4, ALL_V6],
            Some((text, _)) => address(text).into_iter().collect(),
            None => vec![],
        },
        program: program(line),
    })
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
    use super::super::rows::{Left, left_of_port, ports, show};
    use super::*;

    fn left(lines: &[String], ours: &[&str]) -> Left {
        let ours: Vec<Label> = ours.iter().map(|&address| address.into()).collect();
        let rows: Vec<_> = lines.iter().filter_map(|line| row(line)).collect();
        left_of_port(&rows, 80, &ours)
    }

    #[test]
    fn only_ended_connections_are_nothing() {
        let left = |states: &[&str]| {
            let lines = states
                .iter()
                .map(|state| format!("{state} 0 0 127.0.0.1:80 x"));
            let lines: Vec<_> = ["State Recv-Q".into()].into_iter().chain(lines).collect();
            left(&lines, &[])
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
        let left = |line: &str, ours: &[&str]| left(&[line.to_string()], ours);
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
nonsense
"#;
        let expected = [
            "22 0.0.0.0,:: sshd",
            "53 127.0.0.53 ?",
            "80 0.0.0.0 nginx",
            "5173 ::1 node",
            "5173 127.0.0.1 vite",
            "8080 0.0.0.0,:: java",
            "9000 127.0.0.1 tmux: server",
            "9001 fe80::1 ?",
        ];
        let read = |text: &str| ports(&text.lines().filter_map(row).collect::<Vec<_>>());
        let (ports, is_complete) = read(text);
        assert_eq!(show(&ports), expected);
        assert!(is_complete);
        for bad in ["LISTEN 0 5 127.0.0.1:99999 0.0.0.0:*", "LISTEN 0 5"] {
            assert_eq!(read(bad), (vec![], false));
        }
    }
}

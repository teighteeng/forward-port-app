//! Reads what `netstat` prints. There are two forms that differ in how they write an address, a
//! state and a program: the one of Linux (net-tools and BusyBox), and the one of macOS and the
//! BSDs. Also what the `nettop` of macOS prints, which writes an address almost like the second.

use super::rows::{ALL_V4, ALL_V6, Phase, Row, address};
use crate::proto::Label;

/// `tcp 0 0 127.0.0.1:5432 0.0.0.0:* LISTEN 1234/postgres`. `None` for headings.
pub fn linux_row(line: &str) -> Option<Row> {
    let words = line.split_whitespace();
    let words: Vec<_> = words.take_while(|_| line.starts_with("tcp")).collect();
    let local = words.first().and(words.get(3).copied().or(Some("")))?;
    let (host, port) = local.rsplit_once(':').unwrap_or_default();
    let addresses: Vec<_> = address(host).into_iter().collect();
    Some(Row {
        phase: phase(words.get(5).copied()),
        port: port.parse().ok(),
        addresses,
        program: linux_program(line),
    })
}

/// The rest of the line after the state: `1234/tmux: server`, or `-`. The tool cuts the name so
/// that it has 19 characters together with the number.
fn linux_program(line: &str) -> Option<Label> {
    let (_, rest) = line.split_once(" LISTEN ")?;
    let (number, name) = rest.trim().split_once('/')?;
    number.parse::<u32>().ok()?;
    Label::visible(name)
}

/// `tcp4 0 0 127.0.0.1.5432 *.* LISTEN`. `None` for headings and other protocols.
pub fn bsd_row(line: &str) -> Option<Row> {
    let words: Vec<_> = line.split_whitespace().collect();
    let protocol = words.first().filter(|word| word.starts_with("tcp"))?;
    let local = words.get(3).copied().unwrap_or_default();
    // OpenBSD adds the name of an RPC service: `*.111[portmap]`.
    let local = match local.split_once('[') {
        Some((local, _)) => local,
        None => local,
    };
    let (host, port) = local.rsplit_once('.').unwrap_or_default();
    let addresses = match (host, *protocol) {
        ("*", "tcp46") => vec![ALL_V4, ALL_V6],
        ("*", "tcp6") => vec![ALL_V6],
        ("*", "tcp" | "tcp4") => vec![ALL_V4],
        _ => address(host).into_iter().collect(),
    };
    Some(Row {
        phase: phase(words.get(5).copied()),
        port: match port {
            // A socket that has no port yet.
            "*" => Some(0),
            _ => port.parse().ok(),
        },
        addresses,
        program: None,
    })
}

/// `tcp4 127.0.0.1:3000<->*:*,Listen,` or `tcp6 ::1.3000<->*.*,Listen,`. `None` for headings and
/// for the line of each program. A socket for both kinds of address is shown as one for IPv6.
pub fn nettop_row(line: &str) -> Option<Row> {
    let (protocol, rest) = line.split_once(' ')?;
    let (separator, all) = match protocol {
        "tcp4" => (':', ALL_V4),
        "tcp6" => ('.', ALL_V6),
        _ => return None,
    };
    let (local, rest) = rest.split_once("<->")?;
    let (host, port) = local.rsplit_once(separator).unwrap_or_default();
    Some(Row {
        phase: match rest.split(',').nth(1) {
            Some("Listen") => Phase::Listening,
            _ => Phase::Open,
        },
        port: port.parse().ok(),
        addresses: match host {
            "*" => vec![all],
            _ => address(host).into_iter().collect(),
        },
        program: None,
    })
}

fn phase(state: Option<&str>) -> Phase {
    match state {
        Some("LISTEN") => Phase::Listening,
        Some("TIME_WAIT") => Phase::Ended,
        Some(
            "FIN_WAIT1" | "FIN_WAIT2" | "FIN_WAIT_1" | "FIN_WAIT_2" | "CLOSE_WAIT" | "LAST_ACK"
            | "CLOSING" | "CLOSE" | "CLOSED",
        ) => Phase::Ending,
        _ => Phase::Open,
    }
}

#[cfg(test)]
mod tests {
    use super::super::rows::{Left, left_of_port, ports, show, widen};
    use super::*;

    /// From net-tools 2.10 on Linux, with names and addresses changed.
    const LINUX: &str = "\
Active Internet connections (only servers)
Proto Recv-Q Send-Q Local Address           Foreign Address         State       PID/Program name    
tcp        0      0 127.0.0.1:3000          0.0.0.0:*               LISTEN      153160/node         
tcp        0      0 127.0.0.53:53           0.0.0.0:*               LISTEN      -                   
tcp        0      0 0.0.0.0:22              0.0.0.0:*               LISTEN      -                   
tcp        0      0 127.0.0.1:37309         0.0.0.0:*               LISTEN      3210143/sshd: /usr/ 
tcp6       0      0 :::22                   :::*                    LISTEN      -                   
tcp6       0      0 ::1:3000                :::*                    LISTEN      153160/node         
tcp6       0      0 :::28431                :::*                    LISTEN      3464379/my prog     
tcp6       0      0 127.0.0.1:28432         :::*                    LISTEN      3464379/my prog     
";

    /// Not from a real machine: written after Apple's source of `netstat -anl -p tcp`.
    const MACOS: &str = "\
Active Internet connections (including servers)
Proto Recv-Q Send-Q  Local Address                                 Foreign Address                               (state)    
tcp4       0      0  192.0.2.7.52144                               198.51.100.9.443                              ESTABLISHED
tcp6       0      0  2001:db8:1111:2222:3333:4444:5555:6666.52145  2001:db8::9.443                               ESTABLISHED
tcp4       0      0  127.0.0.1.3000                                *.*                                           LISTEN     
tcp6       0      0  ::1.3000                                      *.*                                           LISTEN     
tcp46      0      0  *.8080                                        *.*                                           LISTEN     
tcp4       0      0  *.22                                          *.*                                           LISTEN     
tcp6       0      0  *.22                                          *.*                                           LISTEN     
tcp6       0      0  fe80::1%lo0.8021                              *.*                                           LISTEN     
tcp4       0      0  *.*                                           *.*                                           CLOSED     
tcp4       0      0  127.0.0.1.3000                                127.0.0.1.52146                               FIN_WAIT_2 
tcp4       0      0  192.0.2.7.52147                               198.51.100.9.443                              TIME_WAIT  
";

    fn rows(text: &str, row: fn(&str) -> Option<Row>) -> Vec<Row> {
        text.lines().filter_map(row).collect()
    }

    /// From macOS 27.3, with names and addresses changed.
    #[test]
    fn reads_nettop() {
        let text = "\
,state,
launchd.1,,
tcp6 *.22<->*.*,Listen,
tcp4 *:22<->*:*,Listen,
Python.28778,,
tcp4 127.0.0.1:62796<->127.0.0.1:62797,Established,
tcp6 *.62792<->*.*,Listen,
tcp6 ::1.62794<->*.*,Listen,
tcp6 fe80::1%lo0.62795<->*.*,Listen,
tcp4 127.0.0.1:62796<->*:*,Listen,
";
        let mut rows = rows(text, nettop_row);
        assert_eq!(rows.len(), 7);
        widen(&mut rows, &[]);
        let (ports, is_complete) = ports(&rows);
        assert!(is_complete);
        let expected = [
            "22 ::,0.0.0.0 ?",
            "62792 ::,0.0.0.0 ?",
            "62794 ::1 ?",
            "62795 fe80::1 ?",
            "62796 127.0.0.1 ?",
        ];
        assert_eq!(show(&ports), expected);
        // Nobody can read it, so the scan may miss a port.
        let row = nettop_row("tcp4 what<->*:*,Listen,").unwrap();
        assert_eq!(row.port, None);
    }

    #[test]
    fn reads_the_linux_form() {
        let mut rows = rows(LINUX, linux_row);
        widen(&mut rows, &[]);
        let (ports, is_complete) = ports(&rows);
        let expected = [
            "22 0.0.0.0,:: ?",
            "53 127.0.0.53 ?",
            "3000 127.0.0.1,::1 node",
            "28431 ::,0.0.0.0 my prog",
            "28432 127.0.0.1 my prog",
            "37309 127.0.0.1 sshd: /usr/",
        ];
        assert_eq!(show(&ports), expected);
        assert!(is_complete);
    }

    #[test]
    fn reads_the_form_of_macos_and_the_bsds() {
        let (found, is_complete) = ports(&rows(MACOS, bsd_row));
        let expected = [
            "22 0.0.0.0,:: ?",
            "3000 127.0.0.1,::1 ?",
            "8021 fe80::1 ?",
            "8080 0.0.0.0,:: ?",
        ];
        assert_eq!(show(&found), expected);
        assert!(is_complete);
        // Not from a real machine either. FreeBSD has one space less, OpenBSD no number for
        // IPv4 and the names of RPC services.
        let bsd = "\
tcp4       0      0 127.0.0.1.25           *.*                    LISTEN     
tcp          0      0  *.111[portmap]         *.*                    LISTEN
udp          0      0  *.514                  *.*                   
";
        let (found, is_complete) = ports(&rows(bsd, bsd_row));
        assert_eq!(show(&found), ["25 127.0.0.1 ?", "111 0.0.0.0 ?"]);
        assert!(is_complete);
    }

    /// Without the option for long addresses.
    #[test]
    fn an_address_that_is_cut_off_is_not_left_out_in_silence() {
        let bsd = "tcp6 0 0 2001:db8:1111:22.3000 *.* LISTEN";
        let linux = "tcp6 0 0 2001:db8:1111:222:3000 :::* LISTEN -";
        for row in [bsd_row(bsd), linux_row(linux), bsd_row("tcp6 0 0")] {
            let row = row.unwrap();
            assert!(row.addresses.is_empty(), "{row:?}");
        }
        assert!(!ports(&rows(bsd, bsd_row)).1);
        assert!(!ports(&rows(linux, linux_row)).1);
    }

    #[test]
    fn open_connections_are_seen_in_both_forms() {
        let linux = |state: &str| format!("tcp 0 0 127.0.0.1:80 127.0.0.1:9 {state}");
        let bsd = |state: &str| format!("tcp4 0 0 127.0.0.1.80 127.0.0.1.9 {state}");
        for (state, expected) in [
            ("ESTABLISHED", Left::Open),
            ("SYN_RECV", Left::Open),
            ("SYN_RCVD", Left::Open),
            ("LISTEN", Left::Open),
            ("7", Left::Open),
            ("", Left::Open),
            ("FIN_WAIT2", Left::Ending),
            ("FIN_WAIT_2", Left::Ending),
            ("CLOSE_WAIT", Left::Ending),
            ("CLOSED", Left::Ending),
            ("TIME_WAIT", Left::Nothing),
        ] {
            for rows in [rows(&linux(state), linux_row), rows(&bsd(state), bsd_row)] {
                assert_eq!(left_of_port(&rows, 80, &[]), expected, "{state}");
                assert_eq!(left_of_port(&rows, 80, &["127.0.0.1".into()]), expected);
                assert_eq!(left_of_port(&rows, 80, &["::1".into()]), Left::Nothing);
                assert_eq!(left_of_port(&rows, 81, &[]), Left::Nothing);
            }
        }
        let macos = rows(MACOS, bsd_row);
        assert_eq!(left_of_port(&macos, 52144, &[]), Left::Open);
        assert_eq!(left_of_port(&macos, 52147, &[]), Left::Nothing);
        assert_eq!(left_of_port(&macos, 4000, &[]), Left::Nothing);
    }
}

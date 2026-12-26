//! Which ports listen, on the server and on this machine.
//!
//! What each tool can show ([`script`] says which one is asked):
//!
//! | | every port | programs | open connections |
//! |---|---|---|---|
//! | `ss` | yes | those of the user | yes |
//! | `netstat` on Linux | yes | those of the user | yes |
//! | `netstat` on macOS and the BSDs | yes | none; `lsof` adds those of the user | yes |
//! | `nettop` on macOS, where that `netstat` is blind | yes | none; `lsof` adds those of the user | not read |
//! | `lsof` alone | those of the user | those of the user | those of the user |
//!
//! FreeBSD can be set to show a user only their own sockets. Its `netstat` then does not have
//! every port, and [`script`] asks for that setting.
//!
//! What a tool cannot show is "cannot tell" and never "not there": see
//! `may_miss_ports` in [`Scan`], and the `None` of [`is_port_unused`].

pub mod local;
mod lsof;
mod netstat;
mod rows;
mod script;
mod ss;
mod system;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::proto::Label;
use crate::proto::state::{ListeningPort, Scan, WhoCanConnect};
use crate::ssh::master::Master;
use crate::ssh::run::{Output, RunError, run};
use rows::{Left, Row};
use script::{Part, Question, Tool};

/// The login shell can need seconds before it runs anything.
const SCAN_LIMIT: Duration = Duration::from_secs(10);

/// Through the connection. Can take as long as the time limit.
pub fn server(master: &Master) -> Scan {
    read(on_server(master, Question::Listening))
}

fn on_server(master: &Master, question: Question) -> Result<Output, RunError> {
    master.on_server(
        "exec /bin/sh",
        script::text(question).as_bytes(),
        SCAN_LIMIT,
    )
}

/// Whether nothing of a port is left on the server: it does not listen, and no connection to it
/// is open. `None` when that cannot be told. For `ours`, see [`rows::left_of_port`].
pub fn is_port_unused(master: &Master, port: u16, ours: &[Label]) -> Option<bool> {
    // A connection that is just ending can need a moment.
    const TRIES: usize = 4;
    for attempt in 1.. {
        let answer = script::answer(on_server(master, Question::Connections(port)));
        match left_of_port(&answer.ok()?, port, ours)? {
            Left::Nothing => return Some(true),
            Left::Ending if attempt < TRIES => thread::sleep(Duration::from_millis(300)),
            _ => return Some(false),
        }
    }
    None
}

/// `None` when the tool cannot tell.
fn left_of_port(answer: &[Part], port: u16, ours: &[Label]) -> Option<Left> {
    let part = answer.first()?;
    let rows: Vec<Row> = match part.tool {
        Tool::Ss => rows_of(part, ss::row),
        Tool::LinuxNetstat => rows_of(part, netstat::linux_row),
        Tool::BsdNetstat => rows_of(part, netstat::bsd_row),
        // The server's end of our ports belongs to sshd, which it may not show. The other one is
        // not asked for connections.
        Tool::Lsof | Tool::Nettop => return None,
    };
    // It has those of every port, so at least our own connection has to be there.
    if part.tool != Tool::Ss && rows.is_empty() {
        return None;
    }
    Some(rows::left_of_port(&rows, port, ours))
}

/// Whether the login is root. `None` when the server does not say.
pub fn is_root(master: &Master) -> Option<bool> {
    let script = b"echo \"fwd-user $(id -u)\"\n";
    let output = master.on_server("exec /bin/sh", script, SCAN_LIMIT).ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let user = text.lines().find_map(|line| line.strip_prefix("fwd-user "));
    user.and_then(|id| id.parse().ok()).map(|id: u32| id == 0)
}

/// Of this machine. Like every scan here it has all ports, see [`Scan::whole`].
pub fn this_machine() -> Scan {
    let mut scan = read(run(
        Command::new("/bin/sh"),
        script::text(Question::Listening).as_bytes(),
        SCAN_LIMIT,
    ));
    if let Scan::Done { ports, .. } = &mut scan {
        system::mark(ports, cfg!(target_os = "macos"));
    }
    scan
}

fn read(result: Result<Output, RunError>) -> Scan {
    match script::answer(result) {
        Ok(answer) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            listening(&answer, now.map_or(0, |time| time.as_secs()))
        }
        Err(scan) => scan,
    }
}

fn listening(answer: &[Part], now: u64) -> Scan {
    let mut rows = Vec::new();
    // A machine where nothing listens at all is rarer than a tool that is not allowed to look.
    let mut is_blind = false;
    for part in answer {
        match part.tool {
            Tool::Ss => rows = rows_of(part, ss::row),
            Tool::LinuxNetstat => {
                rows = rows_of(part, netstat::linux_row);
                rows::widen(&mut rows, &[]);
            }
            Tool::BsdNetstat => rows = rows_of(part, netstat::bsd_row),
            Tool::Nettop if rows.is_empty() => {
                rows = rows_of(part, netstat::nettop_row);
                rows::widen(&mut rows, &[]);
            }
            Tool::Nettop => {}
            Tool::Lsof => {
                let named = lsof::rows(part.lines.iter().map(String::as_str));
                // It only adds names, so it does not make up for a netstat that sees nothing.
                is_blind = rows::ports(&rows).0.is_empty();
                lsof::name(&mut rows, named);
            }
        }
    }
    let (ports, is_readable) = rows::ports(&rows);
    is_blind |= ports.is_empty() || answer.iter().any(|part| part.is_partial);
    let mut scan = Scan::whole(now, ports);
    if let Scan::Done { may_miss_ports, .. } = &mut scan {
        *may_miss_ports = is_blind || !is_readable;
    }
    scan
}

fn rows_of(part: &Part, row: fn(&str) -> Option<Row>) -> Vec<Row> {
    part.lines.iter().filter_map(|line| row(line)).collect()
}

/// The program that a connection from the machine itself to this port reaches, and the address
/// for it. Two programs can have the same port on different addresses.
pub fn reached_by(scan: &Scan, port: u16) -> Option<(&ListeningPort, IpAddr)> {
    let Scan::Done { ports, .. } = scan else {
        return None;
    };
    let rows = ports.iter().enumerate().filter(|(_, row)| row.port == port);
    let (place, address) = first_reached(rows)?;
    Some((&ports[place], address))
}

/// The place of the row that a connection reaches, and the address for it. All rows have the same
/// port.
fn first_reached<'a>(
    rows: impl Iterator<Item = (usize, &'a ListeningPort)>,
) -> Option<(usize, IpAddr)> {
    rows.flat_map(|(place, row)| row.addresses.iter().map(move |address| (place, address)))
        .filter_map(|(place, address)| Some((place, address.as_str().parse().ok()?)))
        .map(|(place, address): (_, IpAddr)| match address {
            // The system prefers the exact address to all of its kind.
            IpAddr::V4(v4) if v4 == Ipv4Addr::LOCALHOST => (0, place, address),
            IpAddr::V4(v4) if v4.is_unspecified() => (1, place, Ipv4Addr::LOCALHOST.into()),
            IpAddr::V6(v6) if v6.is_loopback() => (2, place, address),
            IpAddr::V6(v6) if v6.is_unspecified() => (3, place, Ipv6Addr::LOCALHOST.into()),
            _ => (4, place, address),
        })
        .min_by_key(|(rank, ..)| *rank)
        .map(|(_, place, address)| (place, address))
}

/// Marks the rows that [`reached_by`] never gives, so that no client has to know that rule.
pub fn mark_not_reached(scan: &mut Scan) {
    let Scan::Done { ports, .. } = scan else {
        return;
    };
    // They are sorted by port.
    for rows in ports.chunk_by_mut(|a, b| a.port == b.port) {
        let reached = first_reached(rows.iter().enumerate()).map(|(place, _)| place);
        for (place, row) in rows.iter_mut().enumerate() {
            row.not_reached = reached.is_some_and(|reached| reached != place);
        }
    }
}

/// The program that has the port on exactly this address, or on all of its kind.
pub fn listens_on(scan: &Scan, port: u16, address: IpAddr) -> Option<&ListeningPort> {
    let Scan::Done { ports, .. } = scan else {
        return None;
    };
    let all: IpAddr = match address {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    // The system prefers the exact one.
    [address, all].into_iter().find_map(|wanted| {
        let has = |row: &&ListeningPort| {
            let mut addresses = row.addresses.iter();
            row.port == port && addresses.any(|a| a.as_str().parse() == Ok(wanted))
        };
        ports.iter().find(has)
    })
}

/// Whether something answers at the end of a tunnel to this address, and the row of the program
/// there. Without an address the tunnel leads to `localhost`: that can be both of them, and only
/// the machine itself knows which one comes first. So a row counts then only when it is the
/// same in any case.
pub fn behind(scan: &Scan, port: u16, address: Option<IpAddr>) -> (bool, Option<&ListeningPort>) {
    let on = |address: IpAddr| listens_on(scan, port, address);
    let (one, other) = match address {
        Some(address) => (on(address), None),
        None => (
            on(Ipv4Addr::LOCALHOST.into()),
            on(Ipv6Addr::LOCALHOST.into()),
        ),
    };
    match (one, other) {
        (Some(one), Some(other)) => (true, std::ptr::eq(one, other).then_some(one)),
        (one, other) => {
            let row = one.or(other);
            (row.is_some(), row)
        }
    }
}

/// An address as ssh wants it in a `-L` or `-R`. Without one it is `localhost`.
pub fn target(address: Option<IpAddr>, port: u16) -> String {
    match address {
        Some(IpAddr::V6(address)) => format!("[{address}]:{port}"),
        Some(address) => format!("{address}:{port}"),
        None => format!("localhost:{port}"),
    }
}

/// Whether the scan has every row of this port, so that a missing one is not there. Rows that did
/// not fit are cut off at the end.
pub fn is_complete_for(scan: &Scan, port: u16) -> bool {
    match scan {
        Scan::Done {
            may_miss_ports: true,
            ..
        } => false,
        Scan::Done {
            ports_left_out: 0, ..
        } => true,
        Scan::Done { ports, .. } => ports.last().is_some_and(|last| last.port > port),
        _ => false,
    }
}

/// Where something listens on this port.
pub fn addresses(scan: &Scan, port: u16) -> Vec<Label> {
    let Scan::Done { ports, .. } = scan else {
        return vec![];
    };
    let rows = ports.iter().filter(|row| row.port == port);
    rows.flat_map(|row| row.addresses.clone()).collect()
}

/// Where the server opened a port for us: what was there in the scan `before` is not ours.
/// Nothing when one of the scans does not have every row of the port: what is left of it can be
/// another program.
pub fn opened_since(before: &Scan, now: &Scan, port: u16) -> Vec<Label> {
    if !is_complete_for(before, port) || !is_complete_for(now, port) {
        return vec![];
    }
    let others = addresses(before, port);
    let mut ours = addresses(now, port);
    ours.retain(|address| !others.contains(address));
    ours
}

/// Who can connect to a port that the server opened for us, right after that.
pub fn who_can_connect(before: &Scan, now: &Scan, port: u16) -> WhoCanConnect {
    match is_complete_for(before, port) {
        true => who_still_can(now, port, &opened_since(before, now, port)),
        false => WhoCanConnect::NotConfirmed,
    }
}

/// The same later. The server never changes where a port listens, so `ours` stay the same, and
/// any other address belongs to another program. IPv4 and IPv6 count together: one address for
/// everybody is enough for "anyone". Whatever the scan does not show for certain is
/// `NotConfirmed`.
pub fn who_still_can(now: &Scan, port: u16, ours: &[Label]) -> WhoCanConnect {
    let there = addresses(now, port);
    if ours.is_empty() || !is_complete_for(now, port) || !ours.iter().all(|a| there.contains(a)) {
        return WhoCanConnect::NotConfirmed;
    }
    let is_loopback = |address: &Label| {
        let address: Result<IpAddr, _> = address.as_str().parse();
        address.is_ok_and(|address| address.is_loopback())
    };
    match ours.iter().all(is_loopback) {
        true => WhoCanConnect::ServerOnly,
        false => WhoCanConnect::Anyone,
    }
}

#[cfg(test)]
mod tests {
    use super::script::failed;
    use super::*;

    fn sh(script: &str) -> Scan {
        let limit = Duration::from_secs(10);
        read(run(Command::new("/bin/sh"), script.as_bytes(), limit))
    }

    const SS: &str = "echo fwd-scan-tool ss";
    const ROW: &str = "echo 'LISTEN 0 5 127.0.0.1:80 0.0.0.0:*'";

    #[test]
    fn only_a_complete_scan_counts() {
        let scan = sh(&format!(
            "echo Welcome; echo fwd-scan-begin; {SS}; {ROW}; echo fwd-scan-end"
        ));
        let Scan::Done { ports, .. } = scan else {
            panic!("{scan:?}");
        };
        assert_eq!(ports.len(), 1);
        for (script, expected) in [
            ("echo fwd-scan-begin; echo fwd-scan-no-tool", Scan::NoTool),
            ("echo This account is not available.; exit 1", Scan::NoShell),
            ("echo closed >&2; exit 255", failed("closed")),
            // Nobody says how to read it.
            ("echo fwd-scan-begin; echo x; echo fwd-scan-end", failed("")),
            (
                "echo fwd-scan-begin; echo no memory >&2",
                failed("no memory"),
            ),
        ] {
            assert_eq!(sh(script), expected);
        }
        let cut_off = sh(&format!("echo fwd-scan-begin; {SS}; {ROW}"));
        assert_eq!(cut_off, failed(""));
    }

    #[test]
    fn a_connection_reaches_the_program_on_the_loopback_address() {
        let row = |port, program: &str, addresses: &[&str]| ListeningPort {
            port,
            addresses: addresses.iter().map(|&a| a.into()).collect(),
            program: Some(program.into()),
            usually: None,
            system: false,
            not_reached: false,
        };
        let mut scan = Scan::done(
            0,
            vec![
                row(80, "public", &["192.0.2.1"]),
                row(80, "private", &["127.0.0.1"]),
                row(81, "all", &["0.0.0.0", "::"]),
                row(82, "six", &["::"]),
                row(83, "other", &["192.0.2.1"]),
                row(85, "exact", &["127.0.0.1"]),
                row(85, "wide", &["0.0.0.0"]),
                row(86, "four", &["127.0.0.1"]),
                row(86, "only six", &["::1"]),
            ],
        );
        for (port, program, address) in [
            (80, "private", "127.0.0.1"),
            (81, "all", "127.0.0.1"),
            (82, "six", "::1"),
            (83, "other", "192.0.2.1"),
            (85, "exact", "127.0.0.1"),
        ] {
            let (row, reached) = reached_by(&scan, port).unwrap();
            assert_eq!(row.program, Some(program.into()));
            assert_eq!(reached.to_string(), address);
        }
        assert!(reached_by(&scan, 84).is_none());
        assert!(reached_by(&Scan::NoTool, 80).is_none());
        mark_not_reached(&mut scan);
        let Scan::Done { ports, .. } = &scan else {
            panic!("not done");
        };
        let not_reached = ports.iter().filter(|row| row.not_reached);
        let names: Vec<_> = not_reached.filter_map(|row| row.program.clone()).collect();
        assert_eq!(names, ["public".into(), "wide".into(), "only six".into()]);
        for (port, address, expected) in [
            (81, None, (true, Some("all"))),
            (82, None, (true, Some("six"))),
            // Only on an address that `localhost` never is.
            (83, None, (false, None)),
            (83, Some("192.0.2.1"), (true, Some("other"))),
            (84, None, (false, None)),
            (85, None, (true, Some("exact"))),
            // Nobody knows which one `localhost` is there.
            (86, None, (true, None)),
            (86, Some("127.0.0.1"), (true, Some("four"))),
            (86, Some("::1"), (true, Some("only six"))),
        ] {
            let address = address.map(|address| address.parse().unwrap());
            let (answers, row) = behind(&scan, port, address);
            let program = row.map(|row| row.program.clone().unwrap());
            let (expected_answer, expected_program) = expected;
            assert_eq!(answers, expected_answer, "{port} {address:?}");
            assert_eq!(program, expected_program.map(Label::new), "{port}");
        }
        for (port, address, program) in [
            (80, "127.0.0.1", Some("private")),
            (80, "::1", None),
            (81, "::1", Some("all")),
            (82, "127.0.0.1", None),
        ] {
            let found = listens_on(&scan, port, address.parse().unwrap());
            assert_eq!(
                found.map(|row| row.program.clone().unwrap()),
                program.map(Label::new)
            );
        }
    }

    #[test]
    fn the_worse_address_decides_who_can_connect() {
        use WhoCanConnect::*;
        let scan = |rows: &[(u16, &str)]| {
            let lines = rows
                .iter()
                .map(|(port, address)| match address.contains(':') {
                    true => format!("LISTEN 0 5 [{address}]:{port} [::]:*"),
                    false => format!("LISTEN 0 5 {address}:{port} 0.0.0.0:*"),
                });
            let lines: Vec<_> = lines.collect();
            let rows: Vec<_> = lines.iter().filter_map(|line| ss::row(line)).collect();
            Scan::done(0, rows::ports(&rows).0)
        };
        let nothing = scan(&[]);
        for (addresses, expected) in [
            (&["127.0.0.1", "::1"][..], ServerOnly),
            (&["::1"], ServerOnly),
            (&["::ffff:127.0.0.1"], ServerOnly),
            (&["0.0.0.0", "::"], Anyone),
            (&["127.0.0.1", "::"], Anyone),
            (&["0.0.0.0", "::1"], Anyone),
            (&["192.0.2.1"], Anyone),
            (&["127.0.0.1", "fe80::1"], Anyone),
            (&["::ffff:0.0.0.0"], Anyone),
            (&[], NotConfirmed),
        ] {
            let rows: Vec<_> = addresses.iter().map(|&address| (3000, address)).collect();
            let now = scan(&rows);
            assert_eq!(who_can_connect(&nothing, &now, 3000), expected);
            let ours = super::addresses(&now, 3000);
            assert_eq!(who_still_can(&now, 3000, &ours), expected);
            // Of another port.
            assert_eq!(who_can_connect(&nothing, &now, 3001), NotConfirmed);
            for unknown in [Scan::NoTool, Scan::NoShell, Scan::Scanning, failed("")] {
                assert_eq!(who_can_connect(&nothing, &unknown, 3000), NotConfirmed);
                assert_eq!(who_can_connect(&unknown, &now, 3000), NotConfirmed);
            }
        }
        // What was there before is not ours, whatever it is.
        let before = scan(&[(3000, "192.0.2.1")]);
        let now = scan(&[(3000, "192.0.2.1"), (3000, "127.0.0.1")]);
        assert_eq!(who_can_connect(&before, &now, 3000), ServerOnly);
        assert_eq!(who_can_connect(&before, &before, 3000), NotConfirmed);

        // The rows of this port may be among the ones that are cut off.
        let mut cut = scan(&[(3000, "127.0.0.1"), (3001, "127.0.0.1")]);
        let Scan::Done { ports_left_out, .. } = &mut cut else {
            panic!("not done");
        };
        *ports_left_out = 1;
        assert_eq!(who_can_connect(&nothing, &cut, 3000), ServerOnly);
        assert_eq!(who_can_connect(&nothing, &cut, 3001), NotConfirmed);
        assert_eq!(opened_since(&nothing, &cut, 3000).len(), 1);
        assert!(opened_since(&nothing, &cut, 3001).is_empty());
        assert!(opened_since(&cut, &now, 3001).is_empty());
    }

    fn part(tool: Tool, lines: &[&str]) -> Part {
        let lines = lines.iter().map(|line| line.to_string()).collect();
        Part {
            tool,
            lines,
            is_partial: false,
        }
    }

    fn partial(part: Part) -> Part {
        Part {
            is_partial: true,
            ..part
        }
    }

    #[test]
    fn what_a_tool_cannot_show_is_not_missing() {
        let bsd = "tcp4 0 0 127.0.0.1.80 *.* LISTEN";
        let linux = "tcp 0 0 127.0.0.1:80 0.0.0.0:* LISTEN -";
        let mine = ["p1", "cmine", "f1", "tIPv4", "n127.0.0.1:80"];
        let other = ["p1", "cmine", "f1", "tIPv4", "n127.0.0.1:81"];
        let row = "LISTEN 0 5 127.0.0.1:80 0.0.0.0:*";
        for (answer, may_miss) in [
            (vec![part(Tool::Ss, &[row])], false),
            (vec![part(Tool::Ss, &[row, "LISTEN 0 5 what"])], true),
            (vec![part(Tool::Ss, &["State Recv-Q"])], true),
            (vec![part(Tool::LinuxNetstat, &[linux])], false),
            (vec![part(Tool::LinuxNetstat, &[])], true),
            (vec![part(Tool::BsdNetstat, &[bsd])], false),
            (vec![part(Tool::BsdNetstat, &[])], true),
            (vec![part(Tool::Lsof, &mine)], true),
            (vec![part(Tool::Lsof, &[])], true),
            (
                vec![part(Tool::BsdNetstat, &[bsd]), part(Tool::Lsof, &mine)],
                false,
            ),
            // No program of the user listens.
            (
                vec![part(Tool::BsdNetstat, &[bsd]), part(Tool::Lsof, &[])],
                false,
            ),
            // It started after the first one had looked.
            (
                vec![part(Tool::BsdNetstat, &[bsd]), part(Tool::Lsof, &other)],
                false,
            ),
            // It shows only the sockets of the user.
            (vec![partial(part(Tool::BsdNetstat, &[bsd]))], true),
            // The first one is blind, and the second one is not.
            (
                vec![
                    part(Tool::BsdNetstat, &[]),
                    part(Tool::Nettop, &["tcp4 127.0.0.1:80<->*:*,Listen,"]),
                    part(Tool::Lsof, &mine),
                ],
                false,
            ),
            // Both are.
            (
                vec![
                    part(Tool::BsdNetstat, &[]),
                    part(Tool::Nettop, &[",state,"]),
                    part(Tool::Lsof, &mine),
                ],
                true,
            ),
            // The first one is blind.
            (
                vec![part(Tool::BsdNetstat, &[]), part(Tool::Lsof, &mine)],
                true,
            ),
        ] {
            let scan = listening(&answer, 0);
            assert_eq!(is_complete_for(&scan, 80), !may_miss, "{answer:?}");
            assert_eq!(is_complete_for(&scan, 9), !may_miss, "{answer:?}");
            let blind = Scan::done(0, vec![]);
            let expected = match may_miss {
                true => WhoCanConnect::NotConfirmed,
                false => WhoCanConnect::ServerOnly,
            };
            assert_eq!(who_can_connect(&blind, &scan, 80), expected);
        }
    }

    #[test]
    fn only_a_tool_that_sees_connections_says_that_none_is_left() {
        let bsd = "tcp4 0 0 127.0.0.1.80 127.0.0.1.9 ESTABLISHED";
        let linux = "tcp 0 0 127.0.0.1:80 127.0.0.1:9 ESTABLISHED";
        for (tool, lines, of_80, of_81) in [
            (
                Tool::BsdNetstat,
                &[bsd][..],
                Some(Left::Open),
                Some(Left::Nothing),
            ),
            (
                Tool::LinuxNetstat,
                &[linux],
                Some(Left::Open),
                Some(Left::Nothing),
            ),
            (Tool::BsdNetstat, &["Active Internet"], None, None),
            (Tool::LinuxNetstat, &[], None, None),
            (Tool::Lsof, &[], None, None),
            // Only asked for the one port, so nothing is an answer.
            (
                Tool::Ss,
                &["State Recv-Q"],
                Some(Left::Nothing),
                Some(Left::Nothing),
            ),
        ] {
            let answer = [part(tool, lines)];
            assert_eq!(left_of_port(&answer, 80, &[]), of_80, "{tool:?}");
            assert_eq!(left_of_port(&answer, 81, &[]), of_81, "{tool:?}");
        }
        assert_eq!(left_of_port(&[], 80, &[]), None);
    }

    /// The real script, with made-up tools.
    fn answer_with(system: &str, tools: &[(&str, &str)]) -> Result<Vec<Part>, Scan> {
        // Functions, because `command -v` finds them and no folder is needed. An `exit` in
        // one would end the script.
        let mut script = format!("PATH=/nowhere; uname() {{ echo {system}; }}\n");
        for (name, body) in tools {
            script += &format!("{name}() ( {body}\n)\n");
        }
        // The folders that it adds can have real tools.
        let text = script::text(Question::Listening);
        script += &text.replace("PATH=\"$PATH:/usr/sbin:/sbin\"\n", "");
        let limit = Duration::from_secs(10);
        script::answer(run(Command::new("/bin/sh"), script.as_bytes(), limit))
    }

    #[test]
    fn a_bsd_that_hides_the_sockets_of_others_may_miss_ports() {
        let netstat = ("netstat", "echo tcp4 0 0 127.0.0.1.80 '*.*' LISTEN");
        let lsof = ("lsof", "exit 1");
        let (user, root) = (("id", "echo 1001"), ("id", "echo 0"));
        // The real one prints one line for each name.
        let says = |values: &'static str| ("sysctl", values);
        let (open, uids, gids) = (
            says("[ $# = 3 ] && echo 1 && echo 1"),
            says("echo 0; echo 1"),
            says("echo 1; echo 0"),
        );
        let unknown = says("echo unknown oid >&2; exit 1");
        for (tools, may_miss) in [
            (&[netstat, user, open][..], false),
            (&[netstat, user, uids], true),
            (&[netstat, user, gids], true),
            (&[netstat, lsof, user, uids], true),
            (&[netstat, root, uids], false),
            // Nobody knows who it is.
            (&[netstat, uids], true),
            (&[netstat, user, unknown], false),
            (&[netstat, user], false),
        ] {
            let scan = listening(&answer_with("FreeBSD", tools).unwrap(), 0);
            assert_eq!(is_complete_for(&scan, 80), !may_miss, "{tools:?}");
            assert_eq!(addresses(&scan, 80), ["127.0.0.1".into()], "{tools:?}");
        }
    }

    #[test]
    fn the_first_tool_that_is_there_answers() {
        // (system, tools with what they do, the parts of the answer)
        type Case<'a> = (
            &'a str,
            &'a [(&'a str, &'a str)],
            Result<&'a [(Tool, &'a [&'a str])], Scan>,
        );
        let args = "echo \"$*\"";
        let ss = ("ss", args);
        let netstat = ("netstat", args);
        let lsof = ("lsof", "echo lsof");
        const FIELDS: &str = "lsof";
        // It does not know the option for long addresses, and says so in the wrong place.
        let old = (
            "netstat",
            "case $* in *W* | *l\\ * | *v*) echo usage; exit 1;; esac; echo \"$*\"",
        );
        let broken = |name| (name, "echo half; echo no >&2; exit 2");
        let cases: &[Case] = &[
            ("Linux", &[ss, netstat, lsof], Ok(&[(Tool::Ss, &["-ltnp"])])),
            (
                "Linux",
                &[netstat, lsof],
                Ok(&[(Tool::LinuxNetstat, &["-ltnpW"])]),
            ),
            ("Linux", &[old], Ok(&[(Tool::LinuxNetstat, &["-ltnp"])])),
            ("Linux", &[lsof], Ok(&[(Tool::Lsof, &[FIELDS])])),
            ("Linux", &[], Err(Scan::NoTool)),
            // Another tool would not show the same.
            ("Linux", &[broken("ss"), netstat, lsof], Err(failed("no"))),
            (
                "Linux",
                &[broken("netstat"), lsof],
                Err(failed("no\nno\nno")),
            ),
            ("Linux", &[broken("lsof")], Err(failed("no"))),
            // Nothing to show.
            ("Linux", &[("lsof", "exit 1")], Ok(&[(Tool::Lsof, &[])])),
            (
                "Darwin",
                &[ss, netstat, lsof],
                Ok(&[
                    (Tool::BsdNetstat, &["-anl -p tcp"]),
                    (Tool::Lsof, &[FIELDS]),
                ]),
            ),
            (
                "Darwin",
                &[netstat, ("nettop", "echo nettop"), lsof],
                Ok(&[
                    (Tool::BsdNetstat, &["-anl -p tcp"]),
                    (Tool::Nettop, &["nettop"]),
                    (Tool::Lsof, &[FIELDS]),
                ]),
            ),
            (
                "Darwin",
                &[netstat],
                Ok(&[(Tool::BsdNetstat, &["-anl -p tcp"])]),
            ),
            (
                "Darwin",
                &[netstat, broken("lsof")],
                Ok(&[
                    (Tool::BsdNetstat, &["-anl -p tcp"]),
                    (Tool::Lsof, &["half"]),
                ]),
            ),
            ("Darwin", &[broken("netstat"), lsof], Err(failed("no\nno"))),
            ("Darwin", &[lsof], Ok(&[(Tool::Lsof, &[FIELDS])])),
            ("Darwin", &[], Err(Scan::NoTool)),
            ("FreeBSD", &[netstat], Ok(&[(Tool::BsdNetstat, &["-anW"])])),
            ("FreeBSD", &[old], Ok(&[(Tool::BsdNetstat, &["-an"])])),
            ("OpenBSD", &[netstat], Ok(&[(Tool::BsdNetstat, &["-anv"])])),
            // Nobody knows its form.
            ("SunOS", &[netstat], Err(Scan::NoTool)),
        ];
        for (system, tools, expected) in cases {
            let answer = answer_with(system, tools);
            let expected = (expected.as_ref().map_err(Scan::clone)).map(|parts| {
                parts
                    .iter()
                    .map(|(tool, lines)| part(*tool, lines))
                    .collect()
            });
            assert_eq!(answer, expected, "{system} {tools:?}");
        }
    }
}

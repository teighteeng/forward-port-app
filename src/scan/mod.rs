//! Which ports listen, on the server and on this machine.

pub mod local;
mod ss;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::proto::state::{ListeningPort, Scan, WhoCanConnect};
use crate::proto::{ForeignText, Label};
use crate::ssh::master::Master;
use crate::ssh::run::{Output, RunError, run};

/// The login shell can need seconds before it runs anything.
const SCAN_LIMIT: Duration = Duration::from_secs(10);

/// Goes to the shell as input, so that no login shell has to understand its quotes. The marks
/// tell our lines from what the login shell writes, and show that nothing is cut off.
fn script(command: &str) -> String {
    format!(
        "\
echo fwd-scan-begin
PATH=\"$PATH:/usr/sbin:/sbin\"
LC_ALL=C
export PATH LC_ALL
command -v ss >/dev/null 2>&1 || {{ echo fwd-scan-no-tool; exit; }}
{command} && echo fwd-scan-end
"
    )
}

const LISTENING: &str = "ss -ltnp";

/// Through the connection. Can take as long as the time limit.
pub fn server(master: &Master) -> Scan {
    read(on_server(master, LISTENING))
}

fn on_server(master: &Master, command: &str) -> Result<Output, RunError> {
    master.on_server("exec /bin/sh", script(command).as_bytes(), SCAN_LIMIT)
}

/// Whether nothing of a port is left on the server: it does not listen, and no connection to it
/// is open. `None` when that cannot be told. For `ours`, see [`ss::left_of_port`].
pub fn is_port_unused(master: &Master, port: u16, ours: &[Label]) -> Option<bool> {
    // A connection that is just ending can need a moment.
    const TRIES: usize = 4;
    for attempt in 1.. {
        let command = format!("ss -tan 'sport = :{port}'");
        let lines = complete_lines(on_server(master, &command)).ok()?;
        match ss::left_of_port(lines.iter().map(String::as_str), ours) {
            ss::Left::Nothing => return Some(true),
            ss::Left::Ending if attempt < TRIES => thread::sleep(Duration::from_millis(300)),
            _ => return Some(false),
        }
    }
    None
}

/// Whether the login is root. `None` when the server does not say.
pub fn is_root(master: &Master) -> Option<bool> {
    let script = b"echo \"fwd-user $(id -u)\"\n";
    let output = master.on_server("exec /bin/sh", script, SCAN_LIMIT).ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let user = text.lines().find_map(|line| line.strip_prefix("fwd-user "));
    user.and_then(|id| id.parse().ok()).map(|id: u32| id == 0)
}

/// Of this machine.
pub fn this_machine() -> Scan {
    read(run(
        Command::new("/bin/sh"),
        script(LISTENING).as_bytes(),
        SCAN_LIMIT,
    ))
}

fn read(result: Result<Output, RunError>) -> Scan {
    match complete_lines(result) {
        Ok(lines) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let ports = ss::parse(lines.iter().map(String::as_str));
            Scan::done(now.map_or(0, |time| time.as_secs()), ports)
        }
        Err(scan) => scan,
    }
}

/// What the command in the script printed, or why there is nothing.
fn complete_lines(result: Result<Output, RunError>) -> Result<Vec<String>, Scan> {
    let output = match result {
        Ok(output) => output,
        Err(RunError::CannotRun(e)) => return Err(failed(&e.to_string())),
        Err(RunError::TimedOut | RunError::TooMuchOutput) => return Err(failed("")),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut lines = stdout.lines().skip_while(|line| *line != "fwd-scan-begin");
    if lines.next().is_none() {
        // 255 is ssh itself: the connection failed, not the shell.
        return Err(match output.status.code() {
            Some(255) | None => failed(&stderr),
            _ => Scan::NoShell,
        });
    }
    let lines: Vec<&str> = lines.collect();
    match lines.split_last() {
        Some((&"fwd-scan-no-tool", _)) => Err(Scan::NoTool),
        Some((&"fwd-scan-end", lines)) => Ok(lines.iter().map(|line| line.to_string()).collect()),
        _ => Err(failed(&stderr)),
    }
}

fn failed(text: &str) -> Scan {
    Scan::Failed {
        ssh_text: ForeignText::new(text),
    }
}

/// The program that a connection from the machine itself to this port reaches, and the address
/// for it. Two programs can have the same port on different addresses.
pub fn reached_by(scan: &Scan, port: u16) -> Option<(&ListeningPort, IpAddr)> {
    let Scan::Done { ports, .. } = scan else {
        return None;
    };
    (ports.iter().filter(|row| row.port == port))
        .flat_map(|row| row.addresses.iter().map(move |address| (row, address)))
        .filter_map(|(row, address)| Some((row, address.as_str().parse().ok()?)))
        .map(|(row, address): (_, IpAddr)| match address {
            IpAddr::V4(v4) if v4.is_unspecified() => (row, IpAddr::from([127, 0, 0, 1])),
            IpAddr::V6(v6) if v6.is_unspecified() => (row, IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1])),
            _ => (row, address),
        })
        .min_by_key(|(_, address)| match address {
            IpAddr::V4(v4) if v4.octets() == [127, 0, 0, 1] => 0,
            IpAddr::V6(v6) if v6.is_loopback() => 1,
            _ => 2,
        })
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

/// Whether the scan has every row of this port. Rows that did not fit are cut off at the end.
pub fn is_complete_for(scan: &Scan, port: u16) -> bool {
    match scan {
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
    use super::*;

    fn sh(script: &str) -> Scan {
        let limit = Duration::from_secs(10);
        read(run(Command::new("/bin/sh"), script.as_bytes(), limit))
    }

    const ROW: &str = "echo 'LISTEN 0 5 127.0.0.1:80 0.0.0.0:*'";

    #[test]
    fn only_a_complete_scan_counts() {
        let scan = sh(&format!(
            "echo Welcome; echo fwd-scan-begin; {ROW}; echo fwd-scan-end"
        ));
        let Scan::Done { ports, .. } = scan else {
            panic!("{scan:?}");
        };
        assert_eq!(ports.len(), 1);
        for (script, expected) in [
            ("echo fwd-scan-begin; echo fwd-scan-no-tool", Scan::NoTool),
            ("echo This account is not available.; exit 1", Scan::NoShell),
            ("echo closed >&2; exit 255", failed("closed")),
            (
                "echo fwd-scan-begin; echo no memory >&2",
                failed("no memory"),
            ),
        ] {
            assert_eq!(sh(script), expected);
        }
        let cut_off = sh(&format!("echo fwd-scan-begin; {ROW}"));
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
        };
        let scan = Scan::done(
            0,
            vec![
                row(80, "public", &["192.0.2.1"]),
                row(80, "private", &["127.0.0.1"]),
                row(81, "all", &["0.0.0.0", "::"]),
                row(82, "six", &["::"]),
                row(83, "other", &["192.0.2.1"]),
            ],
        );
        for (port, program, address) in [
            (80, "private", "127.0.0.1"),
            (81, "all", "127.0.0.1"),
            (82, "six", "::1"),
            (83, "other", "192.0.2.1"),
        ] {
            let (row, reached) = reached_by(&scan, port).unwrap();
            assert_eq!(row.program, Some(program.into()));
            assert_eq!(reached.to_string(), address);
        }
        assert!(reached_by(&scan, 84).is_none());
        assert!(reached_by(&Scan::NoTool, 80).is_none());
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
            Scan::done(0, ss::parse(lines.iter().map(String::as_str)))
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
}

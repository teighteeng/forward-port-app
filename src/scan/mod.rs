//! Which ports listen, on the server and on this machine.

pub mod local;
mod ss;

use std::net::IpAddr;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::proto::ForeignText;
use crate::proto::state::{ListeningPort, Scan};
use crate::ssh::master::Master;
use crate::ssh::run::{Output, RunError, run};

/// The login shell can need seconds before it runs anything.
const SCAN_LIMIT: Duration = Duration::from_secs(10);

/// Goes to the shell as input, so that no login shell has to understand its quotes. The marks
/// tell our lines from what the login shell writes, and show that nothing is cut off.
const SCRIPT: &str = "\
echo fwd-scan-begin
PATH=\"$PATH:/usr/sbin:/sbin\"
LC_ALL=C
export PATH LC_ALL
command -v ss >/dev/null 2>&1 || { echo fwd-scan-no-tool; exit; }
ss -ltnp && echo fwd-scan-end
";

/// Through the connection. Can take as long as the time limit.
pub fn server(master: &Master) -> Scan {
    read(master.on_server("exec /bin/sh", SCRIPT.as_bytes(), SCAN_LIMIT))
}

/// Of this machine.
pub fn this_machine() -> Scan {
    read(run(Command::new("/bin/sh"), SCRIPT.as_bytes(), SCAN_LIMIT))
}

fn read(result: Result<Output, RunError>) -> Scan {
    let output = match result {
        Ok(output) => output,
        Err(RunError::CannotRun(e)) => return failed(&e.to_string()),
        Err(RunError::TimedOut | RunError::TooMuchOutput) => return failed(""),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut lines = stdout.lines().skip_while(|line| *line != "fwd-scan-begin");
    if lines.next().is_none() {
        // 255 is ssh itself: the connection failed, not the shell.
        return match output.status.code() {
            Some(255) | None => failed(&stderr),
            _ => Scan::NoShell,
        };
    }
    let lines: Vec<&str> = lines.collect();
    match lines.split_last() {
        Some((&"fwd-scan-no-tool", _)) => Scan::NoTool,
        Some((&"fwd-scan-end", lines)) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let ports = ss::parse(lines.iter().copied());
            Scan::done(now.map_or(0, |time| time.as_secs()), ports)
        }
        _ => failed(&stderr),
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
    }
}

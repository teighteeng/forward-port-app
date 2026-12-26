//! Reads what `lsof -FpcftnT` prints: one field per line, named by its first letter. Without
//! root, lsof shows only the programs of the user.

use std::collections::{BTreeMap, BTreeSet};

use super::rows::{ALL_V4, ALL_V6, Phase, Row, address};
use crate::proto::Label;

/// The oldest program first: more than one can have the same socket, and then the one that has
/// started the others gives it its name, in every scan the same.
pub fn rows<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Row> {
    let mut rows: Vec<(u32, Row)> = Vec::new();
    let (mut pid, mut program, mut is_v6) = (0, None, false);
    for line in lines {
        let Some(field) = line.chars().next() else {
            continue;
        };
        let value = &line[field.len_utf8()..];
        match field {
            'p' => {
                pid = value.parse().unwrap_or(u32::MAX);
                program = None;
            }
            // Some versions write a space like this.
            'c' if !value.is_empty() => program = Label::visible(&value.replace("\\x20", " ")),
            'f' => is_v6 = false,
            't' => is_v6 = value == "IPv6",
            'n' => rows.push((pid, row(value, is_v6, program.clone()))),
            _ => {}
        }
    }
    rows.sort_by_key(|(pid, _)| *pid);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// `*:22`, `127.0.0.1:631`, `[::1]:631`
fn row(name: &str, is_v6: bool, program: Option<Label>) -> Row {
    let (host, port) = name.rsplit_once(':').unwrap_or_default();
    Row {
        phase: Phase::Listening,
        port: port.parse().ok(),
        addresses: match host {
            "*" => vec![if is_v6 { ALL_V6 } else { ALL_V4 }],
            _ => address(host).into_iter().collect(),
        },
        program,
    }
}

/// Puts the names into the rows of a tool that has none. A row that stays without one belongs to
/// a program that lsof does not show, for example of another user.
///
/// Also adds what only lsof shows, as a program that has just started: it is asked second.
pub fn name(rows: &mut Vec<Row>, named: Vec<Row>) {
    // None when the address cannot be read: that is never the same as another one.
    let place = |row: &Row| {
        // lsof shows a socket for both as one for IPv6.
        let address = match row.addresses.contains(&ALL_V6) {
            true => ALL_V6,
            false => *row.addresses.first()?,
        };
        Some((row.port, address))
    };
    let mut names = BTreeMap::new();
    for row in &named {
        names.entry(place(row)).or_insert(&row.program);
    }
    names.remove(&None);
    let mut there = BTreeSet::new();
    for row in rows.iter_mut().filter(|row| row.phase == Phase::Listening) {
        let place = place(row);
        row.program = names.get(&place).and_then(|&program| program.clone());
        there.extend(place);
    }
    let mut more = named;
    more.retain(|row| place(row).is_none_or(|place| !there.contains(&place)));
    super::rows::widen(&mut more, rows);
    rows.extend(more);
}

#[cfg(test)]
mod tests {
    use super::super::netstat::bsd_row;
    use super::super::rows::{ports, show, widen};
    use super::*;

    /// From lsof 4.99 on Linux, with names and addresses changed.
    const LINUX: &str = "\
p153160
cnode-MainThread
f21
tIPv4
n127.0.0.1:3000
TST=LISTEN
TQR=0
TQS=0
f22
tIPv6
n[::1]:3000
TST=LISTEN
TQR=0
TQS=0
p3464379
cmy prog
f3
tIPv6
n*:28431
TST=LISTEN
TQR=0
TQS=0
f4
tIPv6
n127.0.0.1:28432
TST=LISTEN
TQR=0
TQS=0
";

    /// Not from a real machine: written after the manual of lsof 4.91, which macOS has.
    const MACOS: &str = "\
p900
cworker
f8
tIPv4
n127.0.0.1:3000
TST=LISTEN
p612
cGoogle\\x20Chrome
f20
tIPv6
n*:8080
TST=LISTEN
f21
tIPv6
n[fe80:1::1]:8021
TST=LISTEN
p700
cnode
f8
tIPv4
n127.0.0.1:3000
TST=LISTEN
";

    fn netstat(lines: &[&str]) -> Vec<Row> {
        let line = |line: &&str| {
            let (protocol, address) = line.split_once(' ').unwrap();
            bsd_row(&format!("{protocol} 0 0 {address} *.* LISTEN")).unwrap()
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn reads_the_fields() {
        let mut rows = rows(LINUX.lines());
        widen(&mut rows, &[]);
        let (ports, is_complete) = ports(&rows);
        let expected = [
            "3000 127.0.0.1,::1 node-MainThread",
            "28431 ::,0.0.0.0 my prog",
            "28432 127.0.0.1 my prog",
        ];
        assert_eq!(show(&ports), expected);
        assert!(is_complete);
        assert_eq!(super::rows("".lines()), []);
    }

    #[test]
    fn a_port_that_only_netstat_shows_has_no_name() {
        let mut all = netstat(&[
            "tcp4 127.0.0.1.3000",
            "tcp6 ::1.3000",
            "tcp46 *.8080",
            "tcp6 fe80::1%lo0.8021",
            "tcp4 *.22",
        ]);
        name(&mut all, rows(MACOS.lines()));
        let expected = [
            "22 0.0.0.0 ?",
            "3000 ::1 ?",
            "3000 127.0.0.1 node",
            "8021 fe80::1 Google Chrome",
            "8080 0.0.0.0,:: Google Chrome",
        ];
        assert_eq!(show(&ports(&all).0), expected);

        // Of another user, next to one with the same port.
        let mut all = netstat(&["tcp4 *.8080", "tcp46 *.8080"]);
        name(&mut all, rows("p1\ncmine\nf1\ntIPv4\nn*:8080".lines()));
        assert_eq!(all[0].program, Some("mine".into()));
        assert_eq!(all[1].program, None);
    }

    /// As many rows as fit in the output of one command.
    #[test]
    fn a_name_that_shows_nothing_is_no_name() {
        let invisible = "\u{3164}\u{202e} ";
        let lsof = format!("p1\nc{invisible}\nf1\ntIPv4\nn127.0.0.1:80");
        assert_eq!(show(&ports(&rows(lsof.lines())).0), ["80 127.0.0.1 ?"]);
        let ss = format!("LISTEN 0 5 127.0.0.1:80 0.0.0.0:* users:((\"{invisible}\",pid=1,fd=6))");
        assert_eq!(super::super::ss::row(&ss).unwrap().program, None);
        let netstat = format!("tcp 0 0 127.0.0.1:80 0.0.0.0:* LISTEN 1/{invisible}");
        let row = super::super::netstat::linux_row(&netstat).unwrap();
        assert_eq!((row.port, row.program), (Some(80), None));
    }

    #[test]
    fn very_many_rows_take_no_time() {
        let started = std::time::Instant::now();
        let lines = |count| (0..count).map(|_| "n127.0.0.1:81");
        let mut all = vec![netstat(&["tcp4 127.0.0.1.80"]).remove(0); 80_000];
        name(&mut all, super::rows(lines(80_000)));
        assert_eq!(all.len(), 160_000);
        assert!(started.elapsed() < std::time::Duration::from_secs(15));
    }

    #[test]
    fn a_port_that_only_lsof_shows_is_there_too() {
        let mine = rows("p1\ncmine\nf1\ntIPv6\nn*:3000".lines());
        let mut all = netstat(&["tcp4 127.0.0.1.22"]);
        name(&mut all, mine);
        assert_eq!(
            show(&ports(&all).0),
            ["22 127.0.0.1 ?", "3000 ::,0.0.0.0 mine"]
        );
    }
}

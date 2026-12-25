//! What every tool shows, in one form: one row per socket.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::proto::Label;
use crate::proto::state::ListeningPort;

pub const ALL_V4: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
pub const ALL_V6: IpAddr = IpAddr::V6(Ipv6Addr::UNSPECIFIED);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Listening,
    /// Also every word that is not known.
    Open,
    /// One side has ended the connection.
    Ending,
    /// Both have.
    Ended,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub phase: Phase,
    /// On this side. Missing when it cannot be read.
    pub port: Option<u16>,
    /// More than one when the socket takes both IPv4 and IPv6. Empty when it cannot be read.
    pub addresses: Vec<IpAddr>,
    /// Missing when the tool does not show it, which never means that there is none.
    pub program: Option<Label>,
}

/// `[::1]`, `127.0.0.53%lo`, `[fe80::1]%eth0`, `fe80::1%lo0`
pub fn address(text: &str) -> Option<IpAddr> {
    let text = text.split('%').next()?;
    let text = text.trim_start_matches('[').trim_end_matches(']');
    // `::ffff:127.0.0.1` is an IPv4 address on an IPv6 socket.
    let address = text.parse::<IpAddr>().ok()?.to_canonical();
    Some(match address {
        // The BSD kernels keep the number of the interface in there: `fe80:1::1`.
        IpAddr::V6(v6) if v6.is_unicast_link_local() => {
            let mut segments = v6.segments();
            segments[1] = 0;
            IpAddr::from(segments)
        }
        _ => address,
    })
}

/// For a tool that shows a socket for IPv6 only and one for both in the same way. It counts as
/// one for both, so that nobody reads "nothing listens on IPv4" there, unless another socket has
/// the port on IPv4: then both cannot be.
pub fn widen(rows: &mut [Row], others: &[Row]) {
    let on_v4 = |row: &&Row| row.addresses.contains(&ALL_V4);
    let all = rows.iter().chain(others);
    let mut with_v4: BTreeSet<_> = all.filter(on_v4).map(|row| row.port).collect();
    for row in rows {
        if row.addresses == [ALL_V6] && with_v4.insert(row.port) {
            row.addresses.push(ALL_V4);
        }
    }
}

/// One entry per port and program, and whether every row could be read.
pub fn ports(rows: &[Row]) -> (Vec<ListeningPort>, bool) {
    let mut found: BTreeMap<(u16, &Option<Label>), Vec<Label>> = BTreeMap::new();
    // A server can send a hundred thousand rows, so no list is searched for each of them.
    let mut known = BTreeSet::new();
    let mut is_complete = true;
    for row in rows.iter().filter(|row| row.phase == Phase::Listening) {
        let (Some(port), false) = (row.port, row.addresses.is_empty()) else {
            is_complete = false;
            continue;
        };
        let addresses = found.entry((port, &row.program)).or_default();
        for address in &row.addresses {
            if known.insert((port, &row.program, address)) {
                addresses.push(Label::new(&address.to_string()));
            }
        }
    }
    let entries = found.into_iter();
    let entries = entries.map(|((port, program), addresses)| ListeningPort {
        port,
        addresses,
        program: program.clone(),
        usually: None,
        system: false,
        not_reached: false,
    });
    (entries.collect(), is_complete)
}

/// What there still is of a port that was closed.
#[derive(Debug, PartialEq)]
pub enum Left {
    Nothing,
    /// Only connections that one side has ended.
    Ending,
    Open,
}

/// `ours` is where the port listened. Another program can have the same port on another address.
/// Empty: nobody knows, so everything counts.
pub fn left_of_port(rows: &[Row], port: u16, ours: &[Label]) -> Left {
    let mut left = Left::Nothing;
    // Also when it cannot be read.
    let can_be_of = |row: &&Row| {
        row.port.is_none_or(|it| it == port)
            && (ours.is_empty() || row.addresses.is_empty() || is_at(row, ours))
    };
    for row in rows.iter().filter(can_be_of) {
        match row.phase {
            Phase::Ended => {}
            Phase::Ending => left = Left::Ending,
            Phase::Listening | Phase::Open => return Left::Open,
        }
    }
    left
}

fn is_at(row: &Row, ours: &[Label]) -> bool {
    let is_ours = |address: IpAddr| ours.iter().any(|our| our.as_str().parse() == Ok(address));
    let all = |address: &IpAddr| match address {
        IpAddr::V4(_) => ALL_V4,
        IpAddr::V6(_) => ALL_V6,
    };
    // A connection has one address, also when the port listens on all of them.
    let is_connection = row.phase != Phase::Listening;
    (row.addresses.iter())
        .any(|address| is_ours(*address) || is_connection && is_ours(all(address)))
}

/// For the tests of the tools: `22 0.0.0.0,:: sshd`, with `?` for a missing name.
#[cfg(test)]
pub fn show(ports: &[ListeningPort]) -> Vec<String> {
    let show = |port: &ListeningPort| {
        let addresses: Vec<_> = port.addresses.iter().map(Label::as_str).collect();
        let program = port.program.as_ref().map_or("?", Label::as_str);
        format!("{} {} {program}", port.port, addresses.join(","))
    };
    ports.iter().map(show).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(phase: Phase, port: u16, addresses: &[&str]) -> Row {
        Row {
            phase,
            port: Some(port),
            addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
            program: None,
        }
    }

    #[test]
    fn a_row_that_cannot_be_read_is_never_nothing() {
        let good = row(Phase::Listening, 80, &["::1"]);
        let mut no_port = row(Phase::Listening, 80, &["127.0.0.1"]);
        no_port.port = None;
        let no_address = row(Phase::Listening, 80, &[]);
        assert!(ports(std::slice::from_ref(&good)).1);
        let ours = ["127.0.0.1".into()];
        assert_eq!(
            left_of_port(std::slice::from_ref(&good), 80, &ours),
            Left::Nothing
        );
        for bad in [no_port, no_address] {
            let (ports, is_complete) = ports(&[good.clone(), bad.clone()]);
            assert_eq!((ports.len(), is_complete), (1, false));
            assert_eq!(left_of_port(&[bad], 80, &ours), Left::Open);
        }
        // It is about another port for certain.
        let other = [row(Phase::Open, 81, &[])];
        assert_eq!(left_of_port(&other, 80, &[]), Left::Nothing);
    }

    #[test]
    fn an_ipv6_socket_can_take_ipv4_too() {
        let listening = |port, address: &str| row(Phase::Listening, port, &[address]);
        let mut rows = [
            listening(80, "::"),
            listening(81, "::"),
            listening(81, "0.0.0.0"),
            listening(82, "::"),
            listening(83, "::1"),
        ];
        widen(&mut rows, &[listening(82, "0.0.0.0")]);
        let numbers: Vec<_> = rows.iter().map(|row| row.addresses.len()).collect();
        assert_eq!(numbers, [2, 1, 1, 1, 1]);
    }

    /// As many rows as fit in the output of one command.
    #[test]
    fn very_many_rows_take_no_time() {
        let started = std::time::Instant::now();
        let at = |number: u32| IpAddr::from(Ipv4Addr::from(0x0100_0000 + number));
        let mut rows: Vec<_> = (0..100_000)
            .map(|number| Row {
                addresses: vec![at(number)],
                ..row(Phase::Listening, 9, &[])
            })
            .collect();
        rows.extend(rows.clone());
        let (ports, is_complete) = ports(&rows);
        assert_eq!((ports.len(), is_complete), (1, true));
        assert_eq!(ports[0].addresses.len(), 100_000);

        let mut rows = vec![row(Phase::Listening, 9, &["::"]); 100_000];
        widen(
            &mut rows,
            &vec![row(Phase::Listening, 8, &["::1"]); 100_000],
        );
        assert_eq!(rows[0].addresses.len(), 2);
        assert_eq!(rows[1].addresses.len(), 1);
        assert!(started.elapsed() < std::time::Duration::from_secs(15));
    }

    #[test]
    fn the_interface_is_no_part_of_an_address() {
        for text in ["fe80::1", "fe80::1%lo0", "[fe80:1::1]", "[fe80::1]%eth0"] {
            assert_eq!(address(text), "fe80::1".parse().ok(), "{text}");
        }
        assert_eq!(address("[::ffff:127.0.0.1]"), "127.0.0.1".parse().ok());
        assert_eq!(address("2001:db8:1:2:3:"), None);
    }
}

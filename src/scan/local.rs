//! Whether a port of this machine can be listened on, tried out instead of looked up: that also
//! works without a scan tool.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpListener};

use super::reached_by;
use crate::proto::state::{PortUser, Refusal};

#[derive(Debug, PartialEq)]
pub enum LocalPort {
    /// Or the problem is something else than the port.
    Free,
    Taken,
    NeedsAdmin,
}

/// On 127.0.0.1, where every forward listens.
pub fn check(port: u16) -> LocalPort {
    match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Err(e) if e.kind() == ErrorKind::AddrInUse => LocalPort::Taken,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => LocalPort::NeedsAdmin,
        _ => LocalPort::Free,
    }
}

/// One to offer instead of `port`, easy to recognize.
pub fn free_port(port: u16) -> Option<u16> {
    let first = match port {
        0..1024 => 8000 + port,
        _ => port.checked_add(10_000).unwrap_or_else(|| port - 10_000),
    };
    (first..=first.saturating_add(100)).find(|&port| check(port) == LocalPort::Free)
}

/// Why nothing can listen on the port, or `None` when something can. ssh does not say it.
pub fn refusal(port: u16) -> Option<Refusal> {
    match check(port) {
        LocalPort::Free => None,
        LocalPort::NeedsAdmin => Some(Refusal::LocalPortNeedsAdmin {
            free_port: free_port(port),
        }),
        LocalPort::Taken => {
            let scan = super::this_machine();
            let program = reached_by(&scan, port).and_then(|(row, _)| row.program.clone());
            Some(Refusal::LocalPortTaken {
                used_by: PortUser::Program { name: program },
                free_port: free_port(port),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_in_use_is_taken_and_another_one_is_offered() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(check(port), LocalPort::Taken);
        let other = free_port(port).unwrap();
        assert_ne!(other, port);
        assert_eq!(check(other), LocalPort::Free);
        let Some(Refusal::LocalPortTaken { free_port, .. }) = refusal(port) else {
            panic!("not taken");
        };
        assert!(free_port.is_some());
        drop(listener);
        assert_eq!(refusal(port), None);
    }

    #[test]
    fn the_offer_is_never_below_1024() {
        for port in [0, 80, 1023, 1024, 55_000, 55_600, u16::MAX] {
            assert!(free_port(port).is_none_or(|port| port >= 1024));
        }
    }
}

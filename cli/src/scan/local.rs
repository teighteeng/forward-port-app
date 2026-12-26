//! Whether a port of this machine can be listened on, tried out instead of looked up: that also
//! works without a scan tool.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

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
    // Closed again before `answers`, which would otherwise reach this listener of our own.
    let bound = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map(drop);
    match bound {
        Err(e) if e.kind() == ErrorKind::AddrInUse => LocalPort::Taken,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => LocalPort::NeedsAdmin,
        // macOS may allow it although a program listens on all addresses. That program would
        // then lose its connections to 127.0.0.1 to our forward. Linux never allows it, and
        // there a connection proves nothing: WSL with mirrored networking goes on accepting for
        // a moment after a port is closed (tested).
        _ if cfg!(target_os = "macos") && answers(port) => LocalPort::Taken,
        _ => LocalPort::Free,
    }
}

/// Whether something listens on exactly 127.0.0.1, as a forward does.
pub fn is_held(port: u16) -> bool {
    let bound = TcpListener::bind((Ipv4Addr::LOCALHOST, port));
    bound.is_err_and(|e| e.kind() == ErrorKind::AddrInUse)
}

fn answers(port: u16) -> bool {
    let address = (Ipv4Addr::LOCALHOST, port).into();
    TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_ok_and(|stream| {
        // Without a listener, the system can pick the port itself for our end, and then the
        // connection leads to itself.
        stream.local_addr().ok() != stream.peer_addr().ok()
    })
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
        // Not one that the system gives out by itself: another test could get it at the moment
        // it is closed below.
        let first = 20_000 + (std::process::id() % 12_000) as u16;
        let mut ports = first..first + 1000;
        let listener = ports.find_map(|port| TcpListener::bind(("127.0.0.1", port)).ok());
        let listener = listener.unwrap();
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
        // A program that another test starts at this moment has a copy of it until it runs.
        let is_free = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            refusal(port).is_none()
        });
        assert!(is_free);
    }

    /// On macOS only `answers` may see this one.
    #[test]
    fn a_listener_on_all_addresses_takes_the_port_too() {
        for address in ["0.0.0.0:0", "[::]:0"] {
            // A machine without IPv6 has no second one.
            let Ok(listener) = TcpListener::bind(address) else {
                continue;
            };
            let port = listener.local_addr().unwrap().port();
            assert!(answers(port), "{address}");
            assert_eq!(check(port), LocalPort::Taken, "{address}");
        }
    }

    #[test]
    fn the_offer_is_never_below_1024() {
        for port in [0, 80, 1023, 1024, 55_000, 55_600, u16::MAX] {
            assert!(free_port(port).is_none_or(|port| port >= 1024));
        }
    }
}

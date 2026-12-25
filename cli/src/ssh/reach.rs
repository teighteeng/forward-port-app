//! Whether something answers on the SSH port of a host: a connection that is closed at once,
//! without a login.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::proto::state::Reach;

/// For the connection. Looking up the name comes before it and has the system's own limit.
const LIMIT: Duration = Duration::from_secs(3);

pub fn check(address: &str, port: u16) -> Reach {
    let Ok(addresses) = (address, port).to_socket_addrs() else {
        return Reach::Unreachable;
    };
    // Like ssh, the next one when the first does not answer, but all in the same time.
    let mut addresses: Vec<_> = addresses.collect();
    addresses.dedup();
    let deadline = Instant::now() + LIMIT;
    let number = addresses.len();
    for (place, address) in addresses.iter().enumerate() {
        let left = deadline.saturating_duration_since(Instant::now());
        let share = left / (number - place) as u32;
        // No time at all is an error, not a limit.
        if !share.is_zero() && TcpStream::connect_timeout(address, share).is_ok() {
            return Reach::Reachable;
        }
    }
    Reach::Unreachable
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_port_that_answers_is_reachable() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(check("127.0.0.1", port), Reach::Reachable);
        // It can be two addresses, and only one of them answers.
        assert_eq!(check("localhost", port), Reach::Reachable);
        assert_eq!(check("127.0.0.1", 1), Reach::Unreachable);
    }
}

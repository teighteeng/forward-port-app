//! Which ports of this machine belong to the operating system, so that a list of what the user can
//! expose does not start with them. They are only hidden: the user can show them, and can expose
//! one like every other port.
//!
//! **The rule**, so narrow that no program the user works on is hidden:
//!
//! - A port below 1024 whose program the scan cannot name. Only root opens those on Linux, and the
//!   scan names every program of the user, so that one belongs to somebody else. A port above that
//!   without a name is shown: it can be a database, or a port of a container.
//! - On macOS also the programs in [`MAC_PROGRAMS`], which run as the user and take a port that
//!   nobody has asked for.
//!
//! The ports of a server are all shown.

use crate::proto::Label;
use crate::proto::state::ListeningPort;

const FIRST_FOR_EVERYONE: u16 = 1024;

/// By their process names. Never one that a user starts on purpose.
const MAC_PROGRAMS: [&str; 8] = [
    // AirPlay, on 5000 and 7000.
    "ControlCenter",
    "AirPlay Receiver",
    "AirPlayXPCHelper",
    "rapportd",
    "sharingd",
    "identityservicesd",
    "remotepairingd",
    "ARDAgent",
];

/// Some versions of `lsof` cut a name after so many characters.
const CUT: usize = 9;

pub fn mark(ports: &mut [ListeningPort], is_mac: bool) {
    for port in ports {
        port.system = match &port.program {
            None => port.port < FIRST_FOR_EVERYONE,
            Some(program) => is_mac && is_mac_program(program),
        };
    }
}

fn is_mac_program(program: &Label) -> bool {
    let program = program.as_str();
    let mut known = MAC_PROGRAMS.iter();
    known.any(|known| *known == program || program.len() == CUT && known.starts_with(program))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_no_user_has_started_is_of_the_system() {
        for (port, program, on_linux, on_mac) in [
            (22, None, true, true),
            (1023, None, true, true),
            // Docker, or a database that runs as another user.
            (1024, None, false, false),
            (5432, None, false, false),
            // A program of the user, with the right to do that.
            (80, Some("caddy"), false, false),
            (5000, Some("ControlCenter"), false, true),
            (5000, Some("ControlCe"), false, true),
            (5000, Some("AirPlay Receiver"), false, true),
            (5000, Some("Control"), false, false),
            (5000, Some("python3"), false, false),
        ] {
            for (is_mac, expected) in [(false, on_linux), (true, on_mac)] {
                let mut ports = [ListeningPort {
                    port,
                    addresses: vec!["127.0.0.1".into()],
                    program: program.map(Label::from),
                    usually: None,
                    system: false,
                    not_reached: false,
                }];
                mark(&mut ports, is_mac);
                assert_eq!(ports[0].system, expected, "{port} {program:?} {is_mac}");
            }
        }
    }
}

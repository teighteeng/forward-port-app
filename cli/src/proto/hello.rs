//! The first message in each direction. A client and a daemon of different ages read these,
//! so **no field here may ever be renamed, removed or get a new meaning**, not even with a new
//! protocol number. A new optional field is fine.

use serde::{Deserialize, Serialize};

use super::ids::ClientId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// [`crate::build_number`]: the later one is newer, 0 never counts as newer.
    pub build: u64,
    pub client: ClientKind,
    /// If this build is newer, the daemon should end so that the client can start its own.
    /// False only for the terminal build on a Mac where the app is installed: there only the
    /// app's copy may be the daemon. Without the app the terminal build says true.
    pub can_take_over: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Tui,
    MenuBar,
    /// `fwd status` and the other commands. Never asked for a login. A kind that this build
    /// does not know counts as one too.
    #[serde(other)]
    Command,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    /// The daemon's own numbers.
    pub protocol: u32,
    pub build: u64,
    /// Who this client is in the state, for example as the holder of a login.
    pub client_id: ClientId,
    pub verdict: Verdict,
}

/// What happens next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The state follows.
    Accepted,
    /// The client is newer and can take over: the daemon ends now and leaves the
    /// connections alone. The client starts its own daemon, which adopts them.
    HandingOver,
    /// The same, but a login is open. Another `welcome` with `handing_over` follows when it
    /// ends; until then nothing else does.
    HandoverWaiting,
    /// The protocols differ and nobody takes over. The older build of the two needs the
    /// update. The daemon closes the connection. Any verdict that this build does not know
    /// counts as this one.
    #[serde(other)]
    UpdateNeeded,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{ClientMessage, DaemonMessage};

    // The exact text on the wire. If one of these fails, change the code, never the text.
    const HELLO: &str = r#"{"type":"hello","protocol":1,"build":1798100000,"client":"menu_bar","can_take_over":true}"#;
    const WELCOME: &str = r#"{"type":"welcome","protocol":1,"build":1798100000,"client_id":"c1","verdict":"accepted"}"#;

    #[test]
    fn the_fields_of_hello_never_change() {
        let hello = ClientMessage::Hello(Hello {
            protocol: 1,
            build: 1_798_100_000,
            client: ClientKind::MenuBar,
            can_take_over: true,
        });
        assert_eq!(serde_json::to_string(&hello).unwrap(), HELLO);
        assert_eq!(serde_json::from_str::<ClientMessage>(HELLO).unwrap(), hello);
        for (kind, text) in [
            (ClientKind::Tui, "tui"),
            (ClientKind::MenuBar, "menu_bar"),
            (ClientKind::Command, "command"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), text);
            assert_eq!(
                serde_json::from_value::<ClientKind>(text.into()).unwrap(),
                kind
            );
        }
    }

    #[test]
    fn the_fields_of_welcome_never_change() {
        let welcome = DaemonMessage::Welcome(Welcome {
            protocol: 1,
            build: 1_798_100_000,
            client_id: "c1".into(),
            verdict: Verdict::Accepted,
        });
        assert_eq!(serde_json::to_string(&welcome).unwrap(), WELCOME);
        assert_eq!(
            serde_json::from_str::<DaemonMessage>(WELCOME).unwrap(),
            welcome
        );
        for (verdict, text) in [
            (Verdict::Accepted, "accepted"),
            (Verdict::HandingOver, "handing_over"),
            (Verdict::HandoverWaiting, "handover_waiting"),
            (Verdict::UpdateNeeded, "update_needed"),
        ] {
            assert_eq!(serde_json::to_value(verdict).unwrap(), text);
            assert_eq!(
                serde_json::from_value::<Verdict>(text.into()).unwrap(),
                verdict
            );
        }
    }

    #[test]
    fn values_from_a_newer_build_are_read_the_careful_way() {
        let kind: ClientKind = serde_json::from_str(r#""browser""#).unwrap();
        assert_eq!(kind, ClientKind::Command);
        let verdict: Verdict = serde_json::from_str(r#""something_new""#).unwrap();
        assert_eq!(verdict, Verdict::UpdateNeeded);
    }
}

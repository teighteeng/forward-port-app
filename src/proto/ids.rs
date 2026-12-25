//! Ids: strings that mean nothing by themselves. Clients only compare them.

use serde::{Deserialize, Serialize};

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl From<&str> for $name {
            fn from(id: &str) -> Self {
                Self(id.to_string())
            }
        }
    )*};
}

ids! {
    /// One connected client, from its `welcome` until it leaves.
    ClientId
    /// Chosen by the client, unique within its connection.
    ActionId
    /// One question of one login.
    PromptId
    /// The same for as long as the host is in the list, also after a restart of the daemon.
    HostId
    /// The same for the whole life of a tunnel: through reconnects, a new port, a saved
    /// tunnel that stops and starts, and a restart of the daemon.
    TunnelId
}

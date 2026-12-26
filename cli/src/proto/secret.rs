//! What the user typed for a login. Its memory is overwritten when it goes, see [`crate::wipe`].

use std::fmt;

use serde::{Deserialize, Deserializer, Serializer};

/// Prints as hidden. It has no `Serialize`, so it cannot become part of the state, a saved
/// file or any other message by accident: a field that may be sent has to name
/// [`Secret::send`].
///
/// ```compile_fail,E0277
/// serde_json::to_string(&app::proto::Secret::new("not-a-real-password".into()));
/// ```
#[derive(Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(typed: String) -> Self {
        Self(typed)
    }

    pub fn push(&mut self, letter: char) {
        self.0.push(letter);
    }

    pub fn pop(&mut self) {
        self.0.pop();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The text itself. Never for a log, a file, an argument or an error message.
    pub fn reveal(&self) -> &str {
        &self.0
    }

    /// For `#[serde(serialize_with = "Secret::send")]`.
    pub(super) fn send<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::askpass::{AskpassReply, AskpassRequest};
    use crate::proto::{Answer, ClientMessage};

    const TYPED: &str = "not-a-real-password";

    #[test]
    fn debug_output_hides_it() {
        let secret = || Secret::new(TYPED.into());
        let messages = [
            format!("{:?}", secret()),
            format!(
                "{:#?}",
                ClientMessage::Answer {
                    prompt_id: "p1".into(),
                    answer: Answer::Text { text: secret() },
                }
            ),
            format!("{:?}", AskpassReply::AskpassAnswer { answer: secret() }),
            format!(
                "{:?}",
                AskpassRequest::Askpass {
                    token: secret(),
                    text: "Password:".into(),
                    kind: String::new(),
                }
            ),
        ];
        for text in messages {
            assert!(text.contains("hidden") && !text.contains(TYPED), "{text}");
        }
    }
}

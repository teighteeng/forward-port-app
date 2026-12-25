//! Between the askpass helper, which ssh starts to ask one question, and the daemon.
//! **Frozen:** the helper can be a newer build than the running daemon, so nothing here may
//! ever change. These messages never go to a client.

use serde::{Deserialize, Serialize};

use super::secret::Secret;

/// The first and only line the helper sends.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AskpassRequest {
    Askpass {
        /// From the helper's environment: made for one login, and names it.
        #[serde(serialize_with = "Secret::send")]
        token: Secret,
        /// ssh's question exactly as it came, control characters included. The daemon sorts
        /// it by its exact text and cleans it before any client sees it.
        text: String,
        /// `SSH_ASKPASS_PROMPT` as ssh set it ("confirm", "none"), or empty.
        kind: String,
    },
}

/// The one line the daemon answers. A closed connection means cancel.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AskpassReply {
    /// The helper prints it and ends with exit code 0.
    AskpassAnswer {
        #[serde(serialize_with = "Secret::send")]
        answer: Secret,
    },
    /// The helper prints nothing and ends with exit code 1.
    AskpassCancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    // The exact text on the wire. If one of these fails, change the code, never the text.
    const ASK: &str =
        r#"{"type":"askpass","token":"made-up-token","text":"Password: ","kind":"confirm"}"#;
    const ANSWER: &str = r#"{"type":"askpass_answer","answer":"not-a-real-password"}"#;
    const CANCEL: &str = r#"{"type":"askpass_cancel"}"#;

    #[test]
    fn askpass_never_changes() {
        let ask = AskpassRequest::Askpass {
            token: Secret::new("made-up-token".into()),
            text: "Password: ".into(),
            kind: "confirm".into(),
        };
        assert_eq!(serde_json::to_string(&ask).unwrap(), ASK);
        assert_eq!(serde_json::from_str::<AskpassRequest>(ASK).unwrap(), ask);

        for (reply, text) in [
            (
                AskpassReply::AskpassAnswer {
                    answer: Secret::new("not-a-real-password".into()),
                },
                ANSWER,
            ),
            (AskpassReply::AskpassCancel, CANCEL),
        ] {
            assert_eq!(serde_json::to_string(&reply).unwrap(), text);
            assert_eq!(serde_json::from_str::<AskpassReply>(text).unwrap(), reply);
        }
    }
}

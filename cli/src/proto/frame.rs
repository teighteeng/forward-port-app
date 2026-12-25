//! One JSON object per line, ended by a newline. JSON escapes a newline inside a text, so a
//! message never holds one.
//!
//! **Above [`MAX_LINE`]:** a sender never sends such a line; [`to_line`] fails instead. A
//! reader stops at the limit without reading on, because the rest of the line cannot be
//! trusted to end, and the connection is over. The daemon says `closing` with the reason in
//! both cases. [`super::state::Scan::done`] keeps a server with very many ports far below it.

use std::fmt;
use std::io::{self, BufRead, Read};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// In bytes, the newline included. The worst case of the design (60 hosts, 200 ports, 12
/// tunnels) stays under a hundredth of it.
pub const MAX_LINE: usize = 4 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

/// The message as one line, with its newline.
pub fn to_line<T: Serialize>(message: &T) -> Result<Vec<u8>, TooLong> {
    let mut line = serde_json::to_vec(message).expect("a message is always valid JSON");
    line.push(b'\n');
    if line.len() > MAX_LINE {
        return Err(TooLong);
    }
    Ok(line)
}

#[derive(Debug)]
pub enum ReadError {
    /// A timeout ends up here too. What was read so far is kept, so reading can go on.
    Io(io::Error),
    TooLong,
    /// Says nothing about the content: serde's own error quotes the value it did not expect,
    /// and that can be a typed answer.
    BadMessage,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read: {e}"),
            Self::TooLong => write!(f, "a line is longer than {MAX_LINE} bytes"),
            Self::BadMessage => write!(f, "a line is not a message of this protocol"),
        }
    }
}

impl std::error::Error for ReadError {}

pub struct LineReader<R> {
    reader: R,
    line: Vec<u8>,
}

impl<R: BufRead> LineReader<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            line: Vec::new(),
        }
    }

    pub fn get_mut(&mut self) -> &mut R {
        &mut self.reader
    }

    /// The next message, or `None` when the other side closed the connection. A last line
    /// without its newline was cut off and does not count.
    pub fn read<T: DeserializeOwned>(&mut self) -> Result<Option<T>, ReadError> {
        while self.line.last() != Some(&b'\n') {
            let room = MAX_LINE - self.line.len();
            if room == 0 {
                return Err(ReadError::TooLong);
            }
            let read = (&mut self.reader)
                .take(room as u64)
                .read_until(b'\n', &mut self.line)
                .map_err(ReadError::Io)?;
            if read == 0 {
                return Ok(None);
            }
        }
        let message = serde_json::from_slice(&self.line).map_err(|_| ReadError::BadMessage);
        self.line.clear();
        message.map(Some)
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use super::*;
    use crate::proto::{ActionId, ClientMessage};

    /// A message whose line has exactly this many bytes.
    fn message(bytes: usize) -> ActionId {
        ActionId("a".repeat(bytes - 3))
    }

    #[test]
    fn the_longest_line_passes_and_one_byte_more_does_not() {
        let line = to_line(&message(MAX_LINE)).unwrap();
        assert_eq!(line.len(), MAX_LINE);
        assert_eq!(to_line(&message(MAX_LINE + 1)), Err(TooLong));

        let mut reader = LineReader::new(&line[..]);
        assert_eq!(reader.read().unwrap(), Some(message(MAX_LINE)));

        let mut longer = line;
        longer.insert(1, b'a');
        let mut reader = LineReader::new(&longer[..]);
        for _ in 0..2 {
            let result = reader.read::<ActionId>();
            assert!(matches!(result, Err(ReadError::TooLong)), "{result:?}");
        }
    }

    #[test]
    fn reads_line_by_line_and_drops_a_cut_off_end() {
        // A small buffer, so that lines arrive in pieces.
        let bytes = &b"\"a1\"\n\"a2\"\n\"a3\""[..];
        let mut reader = LineReader::new(BufReader::with_capacity(3, bytes));
        assert_eq!(reader.read().unwrap(), Some(ActionId::from("a1")));
        assert_eq!(reader.read().unwrap(), Some(ActionId::from("a2")));
        assert_eq!(reader.read::<ActionId>().unwrap(), None);
    }

    #[test]
    fn a_timeout_in_the_middle_of_a_line_loses_nothing() {
        struct Slow(Vec<&'static [u8]>);
        impl io::Read for Slow {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                match self.0.pop() {
                    Some(b"") => Err(io::ErrorKind::WouldBlock.into()),
                    Some(part) => {
                        buf[..part.len()].copy_from_slice(part);
                        Ok(part.len())
                    }
                    None => Ok(0),
                }
            }
        }
        let slow = Slow(vec![b"1\"\n", b"", b"\"a"]);
        let mut reader = LineReader::new(BufReader::new(slow));
        let result = reader.read::<ActionId>();
        assert!(matches!(result, Err(ReadError::Io(_))), "{result:?}");
        assert_eq!(reader.read().unwrap(), Some(ActionId::from("a1")));
    }

    #[test]
    fn an_error_never_quotes_the_line() {
        for line in [
            r#"{"type":"answer","prompt_id":"p1","answer":"not-a-real-password"}"#,
            r#"{"type":"answer","prompt_id":"p1","answer":{"type":"not-a-real-password"}}"#,
            r#"{"type":"answer","not-a-real-password"#,
            "",
        ] {
            let line = format!("{line}\n");
            let error = LineReader::new(line.as_bytes())
                .read::<ClientMessage>()
                .unwrap_err();
            assert!(matches!(error, ReadError::BadMessage));
            assert!(!format!("{error} {error:?}").contains("not-a-real"));
        }
    }

    #[test]
    fn a_text_with_a_newline_stays_on_one_line() {
        let line = to_line(&ActionId("a\nb".into())).unwrap();
        assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1);
    }
}

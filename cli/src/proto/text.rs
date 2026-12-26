//! Text from outside: host and program names, and what ssh or a server wrote. Both types
//! drop what could act on a terminal or hide something, when they are made and when read.

use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

/// One line: a name, an address, a path. Never a sentence.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Label(String);

impl Label {
    pub const MAX_CHARS: usize = 1000;

    pub fn new(raw: &str) -> Self {
        Self(clean(raw).take(Self::MAX_CHARS).collect())
    }

    /// The name of a program, `None` when nobody would see it: then it counts as a program without
    /// a name, and not as one with a name that looks like none.
    pub fn visible(raw: &str) -> Option<Self> {
        let label = Self::new(raw);
        let is_seen = |c: char| !c.is_whitespace() && c.width() != Some(0);
        label.0.chars().any(is_seen).then_some(label)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for Label {
    fn from(raw: String) -> Self {
        Self::new(&raw)
    }
}

impl From<&str> for Label {
    fn from(raw: &str) -> Self {
        Self::new(raw)
    }
}

impl From<Label> for String {
    fn from(label: Label) -> Self {
        label.0
    }
}

/// What ssh or a server wrote, as a list of lines. Clients show it as a quote, apart from
/// their own words. Of a long text only the end is kept, because the question is there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<String>", into = "Vec<String>")]
pub struct ForeignText(Vec<String>);

impl ForeignText {
    pub const MAX_LINES: usize = 40;
    pub const MAX_LINE_CHARS: usize = 300;

    pub fn new(raw: &str) -> Self {
        let mut lines: Vec<String> = raw
            .split(['\n', '\r', '\u{2028}', '\u{2029}'])
            .map(|line| clean(line).take(Self::MAX_LINE_CHARS).collect::<String>())
            .map(|line| line.trim_end().to_string())
            .filter(|line| !line.is_empty())
            .collect();
        lines.drain(..lines.len().saturating_sub(Self::MAX_LINES));
        Self(lines)
    }

    pub fn lines(&self) -> &[String] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<String>> for ForeignText {
    fn from(lines: Vec<String>) -> Self {
        Self::new(&lines.join("\n"))
    }
}

impl From<ForeignText> for Vec<String> {
    fn from(text: ForeignText) -> Self {
        text.0
    }
}

/// On one letter. No language needs more, and a pile of them covers the lines above and below.
const MAX_MARKS: usize = 4;

fn clean(raw: &str) -> impl Iterator<Item = char> + '_ {
    let mut marks = 0;
    raw.chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| !c.is_control() && !is_invisible(*c))
        .filter(move |c| {
            marks = match c.width() {
                Some(0) => marks + 1,
                _ => 0,
            };
            marks <= MAX_MARKS
        })
}

/// Characters that show nothing, or change the order of the text around them.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_one_clean_line() {
        assert_eq!(
            Label::new("no\x1b[31mde\r\n\u{202e}x\u{9b}\u{200b}\x07").as_str(),
            "no[31mdex"
        );
        let long = "é".repeat(Label::MAX_CHARS + 1);
        assert_eq!(Label::new(&long).as_str().chars().count(), Label::MAX_CHARS);
    }

    #[test]
    fn marks_do_not_pile_up() {
        let label = |raw: &str| Label::new(raw).as_str().to_string();
        let pile = "\u{301}".repeat(900);
        let four = "\u{301}".repeat(MAX_MARKS);
        assert_eq!(label(&format!("a{pile}b{pile}")), format!("a{four}b{four}"));
        assert_eq!(ForeignText::new(&pile).lines(), [four.as_str()]);
        // Real ones stay: Thai, Vietnamese and Korean, each in its longest form.
        for name in ["ที่นี่", "e\u{302}\u{323}", "\u{1112}\u{1161}\u{11ab}"] {
            assert_eq!(label(name), name);
        }
    }

    #[test]
    fn a_name_that_shows_nothing_is_none() {
        for name in [
            "",
            "  ",
            "\u{3164}",
            "\u{115f}\u{1160}\u{ffa0}\u{2800}\u{34f}\u{17b4}\u{17b5}",
            "\u{202e}",
            "\u{a0}\u{3000}",
            "\u{301}",
        ] {
            assert_eq!(Label::visible(name), None, "{name:?}");
        }
        assert_eq!(Label::visible("node\u{3164}"), Some("node".into()));
        assert_eq!(Label::visible("ที่"), Some("ที่".into()));
    }

    #[test]
    fn foreign_text_keeps_its_lines_and_its_end() {
        let text = ForeignText::new("Duo login\r\n\r\n 1. Push\x1b\n\tCode: ");
        assert_eq!(text.lines(), ["Duo login", " 1. Push", " Code:"]);

        let long: String = (0..100).map(|i| format!("{i}\n")).collect();
        let text = ForeignText::new(&long);
        assert_eq!(text.lines().len(), ForeignText::MAX_LINES);
        assert_eq!(text.lines().last().unwrap(), "99");
        assert!(ForeignText::new("\r\n").is_empty());
    }

    #[test]
    fn reading_a_message_cleans_too() {
        let label: Label = serde_json::from_str(r#""a\u001bb""#).unwrap();
        assert_eq!(label.as_str(), "ab");
        let text: ForeignText = serde_json::from_str(r#"["a\u001bb\nc"]"#).unwrap();
        assert_eq!(text.lines(), ["ab", "c"]);
    }
}

//! Fitting text into columns. Everything counts terminal cells, not characters: a Chinese
//! letter takes two.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn width(text: &str) -> usize {
    text.width()
}

/// The longest beginning that fits, as a number of bytes.
fn head(text: &str, cells: usize) -> usize {
    let mut used = 0;
    for (at, c) in text.char_indices() {
        used += c.width().unwrap_or(0);
        if used > cells {
            return at;
        }
    }
    text.len()
}

/// The longest end that fits.
fn tail(text: &str, cells: usize) -> &str {
    let mut used = 0;
    let mut start = text.len();
    for (at, c) in text.char_indices().rev() {
        used += c.width().unwrap_or(0);
        if used > cells {
            break;
        }
        // A mark without a width belongs to the letter before it, which may not fit.
        if c.width().unwrap_or(0) > 0 {
            start = at;
        }
    }
    &text[start..]
}

/// Without its end if it is too long, with a `~` in its place.
pub fn cut_end(text: &str, cells: usize) -> String {
    if width(text) <= cells {
        return text.to_string();
    }
    match cells {
        0 => String::new(),
        _ => format!("{}~", &text[..head(text, cells - 1)]),
    }
}

/// Without its start if it is too long, for a text that is being typed.
pub fn cut_start(text: &str, cells: usize) -> String {
    match width(text) <= cells {
        true => text.to_string(),
        false if cells == 0 => String::new(),
        false => format!("~{}", tail(text, cells - 1)),
    }
}

/// Without its middle, for names: the end is what tells two hosts apart.
pub fn cut_middle(text: &str, cells: usize) -> String {
    if width(text) <= cells || cells < 8 {
        return cut_end(text, cells);
    }
    let end = (cells - 1) / 2;
    let start = &text[..head(text, cells - 1 - end)];
    format!("{start}~{}", tail(text, end))
}

/// Into lines, between words where that is possible.
pub fn wrap(text: &str, cells: usize) -> Vec<String> {
    let cells = cells.max(2);
    let mut lines = Vec::new();
    let mut line = String::new();
    for mut word in text.split_whitespace() {
        while width(word) > cells {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let (start, rest) = word.split_at(head(word, cells));
            lines.push(start.to_string());
            word = rest;
        }
        if !line.is_empty() && width(&line) + 1 + width(word) > cells {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() && !word.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_like_the_design() {
        assert_eq!(
            cut_middle("[2001:db8:85a3::8a2e:370:7334]", 11),
            "[2001~7334]"
        );
        assert_eq!(cut_middle("atlas-staging", 13), "atlas-staging");
        assert_eq!(cut_middle("atlas-staging", 7), "atlas-~");
        assert_eq!(cut_end("redis-server", 9), "redis-se~");
        assert_eq!(cut_end("redis-server", 0), "");
    }

    #[test]
    fn wide_letters_never_go_over_the_width() {
        let name = "東京-production-データベース-01";
        for cells in 0..40 {
            for cut in [cut_end(name, cells), cut_middle(name, cells)] {
                assert!(width(&cut) <= cells, "{cells}: {cut}");
            }
        }
        assert_eq!(cut_middle(name, 12), "東京-p~ス-01");
        // The accent stays with its letter.
        assert_eq!(cut_middle("abcdefghijke\u{301}fg", 8), "abcd~e\u{301}fg");
    }

    #[test]
    fn wraps_between_words_and_splits_only_long_ones() {
        assert_eq!(wrap("one two  three", 7), ["one two", "three"]);
        assert_eq!(
            wrap("a northwind-production b", 9),
            ["a", "northwind", "-producti", "on b"]
        );
        assert_eq!(wrap("データベース", 5), ["デー", "タベ", "ース"]);
        assert!(wrap("", 5).is_empty());
    }
}

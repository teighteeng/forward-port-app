//! What a question of ssh is about, told apart by its text alone: ssh does not say it. A text
//! counts as ssh's own only when it is the whole text that ssh would write for this login.
//! Everything else may come from a server.
//!
//! The wording is from the source of OpenSSH 8.4 to 10.2.

use super::way::{Leg, Way, short_path};
use crate::proto::prompt::Question;
use crate::proto::{ForeignText, Label};

/// ssh cuts the path of a key here, in bytes.
const PATH_IN_QUESTION: usize = 100;

/// And the name of a host in the question about its key.
const HOST_IN_QUESTION: usize = 200;

/// The question of the ssh that logs in to `leg`, or of one that is not known.
pub fn sort(text: &str, leg: Option<&Leg>, way: &Way) -> Question {
    let Some(leg) = leg else {
        return server_says(text);
    };
    if way.marks_server_text
        && let Some(question) = key_passphrase(text, leg)
    {
        return question;
    }
    let (user, host) = (&leg.settings.user, leg.settings.login_name());
    if text == format!("{user}@{host}'s password: ") {
        return Question::Password;
    }
    if let Some(question) = new_host_key(text, leg) {
        return question;
    }
    // Without the part that ssh puts in front: the client says itself who asks.
    server_says((text.strip_prefix(&format!("({user}@{host}) "))).unwrap_or(text))
}

fn server_says(text: &str) -> Question {
    Question::ServerSays {
        server_text: ForeignText::new(text),
    }
}

fn cut(text: &str, bytes: usize) -> String {
    let end = text.len().min(bytes);
    String::from_utf8_lossy(&text.as_bytes()[..end]).into_owned()
}

fn key_passphrase(text: &str, leg: &Leg) -> Option<Question> {
    let named = text.strip_prefix("Enter passphrase for key '")?;
    let named = named.strip_suffix("': ")?;
    let mut files = leg.key_files();
    files.retain(|file| cut(file, PATH_IN_QUESTION) == named);
    files.dedup();
    let key_file = match &files[..] {
        [] => return None,
        [file] => short_path(file),
        // Nobody can tell which one, so only what they have in common.
        _ => short_path(named),
    };
    Some(Question::KeyPassphrase { key_file })
}

fn new_host_key(text: &str, leg: &Leg) -> Option<Question> {
    let host = cut(&leg.settings.key_name(), HOST_IN_QUESTION);
    let rest = text.strip_prefix(&format!("The authenticity of host '{host} ("))?;
    rest.strip_suffix("Are you sure you want to continue connecting (yes/no/[fingerprint])? ")?;
    let line = rest
        .lines()
        .find(|line| line.contains(" key fingerprint is"))?;
    let (key_type, fingerprint) = line.split_once(" key fingerprint is")?;
    // Newer versions have a colon in front, older ones a full stop at the end.
    let fingerprint = fingerprint.trim_start_matches(':').trim();
    let fingerprint = fingerprint.strip_suffix('.').unwrap_or(fingerprint);
    let is_word = |word: &str| !word.is_empty() && !word.contains(char::is_whitespace);
    if !is_word(key_type) || !is_word(fingerprint) {
        return None;
    }
    let files = leg.known_hosts();
    Some(Question::NewHostKey {
        address: Label::new(&host),
        key_type: Label::new(key_type),
        fingerprint: Label::new(fingerprint),
        known_hosts_file: short_path(files.first().map_or("", String::as_str)),
    })
}

/// The key that ssh wants to have touched. Only for a notice, never for a question.
pub fn key_to_touch(text: &str) -> Label {
    let key = text.strip_prefix("Confirm user presence for key ");
    Label::new(key.unwrap_or(text))
}

#[cfg(test)]
mod tests {
    use super::super::way::tests::leg;
    use super::*;

    fn way(legs: Vec<Leg>) -> Way {
        Way {
            legs,
            marks_server_text: true,
        }
    }

    fn sorted(text: &str, leg: &Leg) -> Question {
        sort(text, Some(leg), &way(vec![leg.clone()]))
    }

    fn passphrase(file: &str) -> Question {
        let key_file = file.into();
        Question::KeyPassphrase { key_file }
    }

    #[test]
    fn a_passphrase_question_has_to_name_a_key_of_this_login() {
        let mut leg = leg("box", "me", "192.0.2.1", 22);
        leg.settings.identity_files = vec!["/keys/one".into(), "/keys/100%%".into()];
        let ask = |file: &str| format!("Enter passphrase for key '{file}': ");
        assert_eq!(sorted(&ask("/keys/one"), &leg), passphrase("/keys/one"));
        assert_eq!(sorted(&ask("/keys/100%"), &leg), passphrase("/keys/100%"));
        for text in [
            ask("/keys/other"),
            ask("/keys/one").trim_end().to_string(),
            format!("(me@192.0.2.1) {}", ask("/keys/one")),
            format!("{}\n", ask("/keys/one")),
            format!("\n{}", ask("/keys/one")),
            ask("/keys/one").replace("Enter", "enter"),
        ] {
            let question = sorted(&text, &leg);
            assert!(matches!(question, Question::ServerSays { .. }), "{text}");
        }
        // Another ssh asks, or one that lets a server write the whole text.
        let text = ask("/keys/one");
        let unmarked = Way::default();
        for question in [
            sort(&text, None, &way(vec![leg.clone()])),
            sort(&text, Some(&leg), &unmarked),
        ] {
            assert_eq!(question, server_says(&text));
        }
    }

    #[test]
    fn a_long_path_is_cut_as_ssh_does() {
        let long = |end: &str| format!("/{}/{end}", "k".repeat(110));
        let mut leg = leg("box", "me", "192.0.2.1", 22);
        leg.settings.identity_files = vec![long("one")];
        let text = format!("Enter passphrase for key '{}': ", &long("")[..100]);
        assert_eq!(sorted(&text, &leg), passphrase(&long("one")));
        leg.settings.identity_files.push(long("two"));
        assert_eq!(sorted(&text, &leg), passphrase(&long("")[..100]));
        let whole = format!("Enter passphrase for key '{}': ", long("one"));
        assert_eq!(sorted(&whole, &leg), server_says(&whole));
        // In the middle of a character.
        leg.settings.identity_files = vec![format!("/{}é", "k".repeat(98))];
        let text = format!("Enter passphrase for key '/{}\u{fffd}': ", "k".repeat(98));
        assert!(matches!(
            sorted(&text, &leg),
            Question::KeyPassphrase { .. }
        ));
    }

    #[test]
    fn a_password_question_is_only_for_the_user_and_host_of_the_one_that_asks() {
        // Longer than the limits that older versions had.
        let host = format!("{}.example.net", "h".repeat(140));
        let user = "u".repeat(40);
        let mut leg = leg("box", &user, &host, 2222);
        let text = format!("{user}@{host}'s password: ");
        assert_eq!(sorted(&text, &leg), Question::Password);
        let other = "root@192.0.2.9's password: ";
        assert_eq!(sorted(other, &leg), server_says(other));
        leg.settings.host_key_alias = Some("alias".into());
        assert_eq!(sorted(&text, &leg), server_says(&text));
        let text = format!("{user}@alias's password: ");
        assert_eq!(sorted(&text, &leg), Question::Password);
    }

    #[test]
    fn what_a_server_wrote_comes_without_the_part_in_front() {
        let leg = leg("box", "me", "Box.Example.net", 22);
        for (text, shown) in [
            ("(me@box.example.net) Password: ", "Password: "),
            (
                "(me@box.example.net) me@box.example.net's password: ",
                "me@box.example.net's password: ",
            ),
            ("(you@elsewhere) Password: ", "(you@elsewhere) Password: "),
            ("Password: ", "Password: "),
        ] {
            assert_eq!(sorted(text, &leg), server_says(shown));
        }
    }

    #[test]
    fn a_new_host_key_shows_type_and_fingerprint() {
        let port = leg("box", "me", "192.0.2.1", 2222);
        let ask = |line: &str| {
            format!(
                "The authenticity of host '[192.0.2.1]:2222 ([192.0.2.1]:2222)' can't be \
                 established.\n{line}\nThis key is not known by any other names.\n\
                 Are you sure you want to continue connecting (yes/no/[fingerprint])? "
            )
        };
        let expected = Question::NewHostKey {
            address: "[192.0.2.1]:2222".into(),
            key_type: "ED25519".into(),
            fingerprint: "SHA256:abc+/".into(),
            known_hosts_file: "/made/up/known_hosts".into(),
        };
        let new = ask("ED25519 key fingerprint is: SHA256:abc+/");
        assert_eq!(sorted(&new, &port), expected);
        let old = ask("ED25519 key fingerprint is SHA256:abc+/.");
        assert_eq!(sorted(&old, &port), expected);
        let other = leg("box", "me", "192.0.2.2", 2222);
        for (text, leg) in [
            (new.as_str(), &other),
            (&ask("no key here"), &port),
            (&format!("(me@192.0.2.1) {new}"), &port),
            (&format!("{new}\nPassword: "), &port),
        ] {
            let question = sorted(text, leg);
            assert!(matches!(question, Question::ServerSays { .. }), "{text}");
        }
    }
}

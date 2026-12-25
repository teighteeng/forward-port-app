//! The host names in the SSH config. Only what `Host` lines of the main file name in full, for
//! now: no `Include` and no patterns (plan, task 6).

use std::fs;
use std::path::PathBuf;

use crate::paths::Paths;

/// In the order of the file. None when there is no file. ssh itself reads the config through the
/// file that [`super::command`] writes; `ssh -G` (task 6) has to go that way too.
pub fn names(paths: &Paths) -> Vec<String> {
    let user_config = || {
        let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
        Some(PathBuf::from(home).join(".ssh/config"))
    };
    let Some(config) = paths.ssh_config.clone().or_else(user_config) else {
        return vec![];
    };
    let text = fs::read(config).unwrap_or_default();
    parse(&String::from_utf8_lossy(&text))
}

fn parse(config: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        let end = line
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(line.len());
        let (keyword, rest) = line.split_at(end);
        if !keyword.eq_ignore_ascii_case("host") {
            continue;
        }
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('=').unwrap_or(rest);
        for name in words(rest) {
            // One that starts with "-" would be an option for ssh.
            let plain = !name.starts_with('-') && !name.contains(['*', '?', '!']);
            if plain && !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Separated by spaces, unless in double quotes. A `#` starts a comment.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() && !rest.starts_with('#') {
        let (word, after) = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())),
        };
        words.push(word.to_string());
        rest = after.trim_start();
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_names_of_host_lines() {
        let config = "
# Host commented
Host atlas birch   # both
  HostName 192.0.2.1
  HostKeyAlias not-a-host
host=cedar
\tHOST = \"two words\" elm
Host *
Host web-? !web-1 fir
Host -oProxyCommand=evil oak
Host atlas
Match host maple
";
        let expected = ["atlas", "birch", "cedar", "two words", "elm", "fir", "oak"];
        assert_eq!(parse(config), expected);
        assert!(parse("Host").is_empty());
        assert_eq!(parse("Host \"open end"), ["open end"]);
    }
}

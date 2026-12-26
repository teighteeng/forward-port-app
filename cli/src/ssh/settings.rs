//! The settings ssh ends up with for a host, from `ssh -G`. It makes no connection, but it runs
//! the commands of every `Match exec` in the config.

use std::process::Command;
use std::time::Duration;

use super::run::{RunError, run};
use crate::proto::Label;
use crate::proto::state::Target;

/// Usually a few milliseconds. `CanonicalizeHostname` can ask a name server.
const LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub user: String,
    pub address: String,
    pub port: u16,
    /// As in `ProxyJump`: can be several, and with user and port.
    pub jump_host: Option<String>,
    pub has_proxy_command: bool,
    /// A `%` in them is doubled.
    pub identity_files: Vec<String>,
    pub identities_only: bool,
    /// The name of the host's key in the known hosts, in place of its address.
    pub host_key_alias: Option<String>,
    /// Several files with a space in between, as ssh prints them.
    pub user_known_hosts: String,
    pub global_known_hosts: String,
    /// As in `ConnectTimeout`.
    pub connect_timeout: String,
    /// Its ssh can go through one that the user has started.
    pub shares_connection: bool,
}

/// One host of `ProxyJump`. What is left out there comes from the host's own settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jump<'a> {
    pub name: &'a str,
    pub user: Option<&'a str>,
    pub port: Option<u16>,
}

/// `command` is from [`super::command`]. The error is what ssh wrote.
pub fn read(mut command: Command, host: &str) -> Result<Settings, String> {
    command.args(["-T", "-G", "--", host]);
    match run(command, b"", LIMIT) {
        Ok(output) if output.status.success() => {
            parse(&String::from_utf8_lossy(&output.stdout)).ok_or_else(String::new)
        }
        Ok(output) => Err(String::from_utf8_lossy(&output.stderr).into_owned()),
        Err(RunError::CannotRun(e)) => Err(e.to_string()),
        Err(RunError::TimedOut | RunError::TooMuchOutput) => Err(String::new()),
    }
}

fn parse(text: &str) -> Option<Settings> {
    let all = |wanted: &'static str| {
        (text.lines()).filter_map(move |line| {
            let (name, value) = line.split_once(' ')?;
            (name == wanted).then(|| value.to_string())
        })
    };
    let one = |wanted| all(wanted).next();
    Some(Settings {
        user: one("user")?,
        address: one("hostname")?,
        port: one("port")?.parse().ok()?,
        jump_host: one("proxyjump"),
        has_proxy_command: one("proxycommand").is_some(),
        identity_files: all("identityfile").collect(),
        identities_only: one("identitiesonly").is_some_and(|value| value == "yes"),
        host_key_alias: one("hostkeyalias"),
        user_known_hosts: one("userknownhostsfile").unwrap_or_default(),
        global_known_hosts: one("globalknownhostsfile").unwrap_or_default(),
        connect_timeout: one("connecttimeout").unwrap_or_else(|| "none".into()),
        shares_connection: one("controlpath").is_some_and(|path| path != "none"),
    })
}

/// The hosts in a value of `ProxyJump`.
pub fn jumps(hosts: &str) -> impl DoubleEndedIterator<Item = Jump<'_>> {
    hosts.split(',').map(|jump| {
        let jump = jump.strip_prefix("ssh://").unwrap_or(jump);
        let (user, host) = match jump.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, jump),
        };
        let (name, port) = match host.strip_prefix('[') {
            Some(address) => address.split_once(']').unwrap_or((address, "")),
            None => host.split_at(host.find(':').unwrap_or(host.len())),
        };
        let port = port.strip_prefix(':').and_then(|port| port.parse().ok());
        Jump { name, user, port }
    })
}

impl Settings {
    /// Whether a connection goes straight to the address.
    pub fn is_direct(&self) -> bool {
        self.jump_host.is_none() && !self.has_proxy_command
    }

    /// The hosts of `ProxyJump`, without user and port.
    pub fn jump_names(&self) -> impl Iterator<Item = &str> {
        self.jumps().map(|jump| jump.name)
    }

    /// The hosts of `ProxyJump` in the order of the way.
    pub fn jumps(&self) -> impl DoubleEndedIterator<Item = Jump<'_>> {
        self.jump_host.iter().flat_map(|hosts| jumps(hosts))
    }

    /// The hosts of `ProxyJump` before the one at this place, as ssh takes them for `-J`.
    pub fn jumps_before(&self, place: usize) -> Option<String> {
        let hosts: Vec<_> = self.jump_host.as_ref()?.split(',').take(place).collect();
        (!hosts.is_empty()).then(|| hosts.join(","))
    }

    /// The name of the host's key in the known hosts, and in ssh's questions and errors.
    pub fn key_name(&self) -> String {
        match (&self.host_key_alias, self.port) {
            (Some(alias), _) => alias.clone(),
            (None, 22) => self.address.to_lowercase(),
            (None, port) => format!("[{}]:{port}", self.address.to_lowercase()),
        }
    }

    /// The host in ssh's questions about the user.
    pub fn login_name(&self) -> String {
        let alias = self.host_key_alias.clone();
        alias.unwrap_or_else(|| self.address.to_lowercase())
    }

    pub fn target(&self) -> Target {
        Target {
            user: Label::new(&self.user),
            address: Label::new(&self.address),
            port: self.port,
            jump_host: self.jump_host.as_deref().map(Label::new),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_of_ssh_becomes_settings() {
        let text = "host web\nuser me\nhostname 192.0.2.1\nport 2222\nidentityfile /a b\n\
                    identityfile /c\nidentitiesonly yes\nproxyusefdpass no\n";
        let settings = parse(text).unwrap();
        assert_eq!(settings.identity_files, ["/a b", "/c"]);
        assert!(settings.is_direct() && settings.identities_only);
        assert_eq!((settings.port, settings.user.as_str()), (2222, "me"));

        let through = parse(&format!("{text}proxyjump me@a:22,ssh://b,[::1]:22,c")).unwrap();
        assert!(!through.is_direct());
        let names: Vec<_> = through.jump_names().collect();
        assert_eq!(names, ["a", "b", "::1", "c"]);
        let ways: Vec<_> = through.jumps().map(|jump| (jump.user, jump.port)).collect();
        let expected = [(Some("me"), Some(22)), (None, None), (None, Some(22))];
        assert_eq!(ways, [&expected[..], &[(None, None)]].concat());
        assert_eq!(through.jumps_before(0), None);
        assert_eq!(through.jumps_before(2), Some("me@a:22,ssh://b".into()));
        assert_eq!(settings.key_name(), "[192.0.2.1]:2222");
        assert_eq!(settings.login_name(), "192.0.2.1");
        let alias = parse(&format!("{text}hostkeyalias box")).unwrap();
        assert_eq!(
            (alias.key_name(), alias.login_name()),
            ("box".into(), "box".into())
        );
        assert!(
            !parse(&format!("{text}proxycommand nc"))
                .unwrap()
                .is_direct()
        );
        assert_eq!(parse("user me"), None);
    }
}

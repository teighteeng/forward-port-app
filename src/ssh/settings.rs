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
    })
}

impl Settings {
    /// Whether a connection goes straight to the address.
    pub fn is_direct(&self) -> bool {
        self.jump_host.is_none() && !self.has_proxy_command
    }

    /// The hosts of `ProxyJump`, without user and port.
    pub fn jump_names(&self) -> impl Iterator<Item = &str> {
        let jumps = self.jump_host.iter().flat_map(|hosts| hosts.split(','));
        jumps.map(|jump| {
            let jump = jump.strip_prefix("ssh://").unwrap_or(jump);
            let host = jump.rsplit_once('@').map_or(jump, |(_, host)| host);
            match host.strip_prefix('[') {
                Some(address) => address.split(']').next().unwrap_or(address),
                None => host.split(':').next().unwrap_or(host),
            }
        })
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
        assert!(
            !parse(&format!("{text}proxycommand nc"))
                .unwrap()
                .is_direct()
        );
        assert_eq!(parse("user me"), None);
    }
}

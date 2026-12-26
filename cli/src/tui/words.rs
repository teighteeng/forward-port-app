//! The sentences, from the design (`docs/design-src/`) and the same as in the menu bar app.
//! Names inside them are cut, so that one long name cannot fill the screen.

pub mod ask;
pub mod help;
pub mod settings;
pub mod tunnels;

use super::lists;
use super::text::{cut_middle, width};
use crate::NAME;
use crate::client::Update;
use crate::proto::action::OpenTo;
use crate::proto::reply::{Error, is_closed_until_a_crash, own_words};
use crate::proto::state::{
    Answering, CannotTell, ClosedReason, ConnectFailure, Connection, Direction, DropCause,
    FileProblem, Host, ListeningPort, LoginShellProblem, PortUser, Reach, Refusal, Scan, Tunnel,
    TunnelStatus, Warning, WhoCanConnect,
};
use crate::proto::{Action, ClientId, ClientKind, ForeignText, HostId, Label, State};

/// How something is, for its colour. The words say it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Warning,
    Bad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub tone: Tone,
}

fn status(text: impl Into<String>, tone: Tone) -> Status {
    let text = text.into();
    Status { text, tone }
}

/// Takes the place of a list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub text: String,
    /// What ssh or a server wrote: a quote, apart from our own words.
    pub ssh_text: ForeignText,
}

fn message(title: impl Into<String>, text: impl Into<String>) -> Message {
    Message {
        title: title.into(),
        text: text.into(),
        ssh_text: ForeignText::default(),
    }
}

/// What the last key did, mostly what went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    /// It has the sign of a warning.
    pub is_warning: bool,
    pub ssh_text: ForeignText,
}

impl Notice {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_warning: true,
            ssh_text: ForeignText::default(),
        }
    }

    /// Nothing is wrong.
    pub fn good(text: impl Into<String>) -> Self {
        Self {
            is_warning: false,
            ..Self::new(text)
        }
    }
}

/// Why there is no state to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Down {
    Starting,
    /// This build is newer than the daemon, and a login is open in that one.
    WaitingToTakeOver,
    /// A newer build takes over.
    Handover,
    /// It ended without a word. A new one is being started.
    Lost,
    /// It ended because it was told to.
    Ended,
    KeepsEnding,
    UpdateNeeded(Update),
    /// One of the two cannot read what the other one sends.
    Unreadable,
    StateTooLong,
    Failed(String),
}

impl Down {
    /// Whether nothing more happens until the user asks for it.
    pub fn is_final(&self) -> bool {
        !matches!(
            self,
            Self::Starting | Self::WaitingToTakeOver | Self::Handover | Self::Lost
        )
    }

    pub fn message(&self) -> Message {
        let open = "Your tunnels cannot be shown. They may still be open.";
        match self {
            Self::Starting => message(
                "Starting",
                "Forward Port is starting its background program.",
            ),
            Self::WaitingToTakeOver => message(
                "Waiting for a login to end",
                "An older version is still running, and a login is open in it. This one takes \
                 over when that login is done.",
            ),
            Self::Handover => message(
                "Changing to a newer version",
                "Your list shows again in a few seconds.",
            ),
            Self::Lost => message(
                "Connection lost",
                "Forward Port lost its background program and is trying again. Until then it \
                 cannot tell what your tunnels do.",
            ),
            Self::Ended => message(
                "The background program has ended",
                "Something told it to stop, and its tunnels with it. Press r to start it again.",
            ),
            Self::KeepsEnding => message(
                "The background program keeps ending",
                format!(
                    "It was started several times and ended soon after each time. Its log is in \
                     the state folder, usually ~/.local/state/{NAME}/log."
                ),
            ),
            Self::UpdateNeeded(update) => message(
                "Update needed",
                match update {
                    Update::UseTheNewerOne => format!(
                        "A newer version of Forward Port is running, and this {NAME} is too old \
                         to talk to it. Use the newer {NAME}. {open}"
                    ),
                    Update::InstallApp => format!(
                        "The background program is older than this {NAME}. Run \
                         macos/{NAME}-install-app to update the menu bar app. {open}"
                    ),
                    Update::BuildWithScript => format!(
                        "The background program is older than this {NAME}. Only a build made by \
                         cli/{NAME} can replace it. {open}"
                    ),
                },
            ),
            Self::Unreadable => message(
                "Update needed",
                format!(
                    "This {NAME} and its background program do not understand each other. {open}"
                ),
            ),
            Self::StateTooLong => message(
                "Too much to show",
                "The list of hosts, ports and tunnels is too long to send. Your tunnels may \
                 still be open. Fewer connected hosts make it shorter.",
            ),
            Self::Failed(reason) => Message {
                ssh_text: ForeignText::new(reason),
                ..message("No connection to the background program", open)
            },
        }
    }
}

pub fn too_small(width: u16, height: u16, least: (u16, u16)) -> Message {
    let stays = "Your tunnels keep running.";
    match width < least.0 {
        true => message(
            "Terminal too narrow",
            format!(
                "This one is {} wide. Make it {} or wider. {stays}",
                count(width.into(), "column"),
                least.0
            ),
        ),
        false => message(
            "Terminal too short",
            format!(
                "This one is {} tall. Make it {} or taller. {stays}",
                count(height.into(), "row"),
                least.1
            ),
        ),
    }
}

/// In place of lines that have no room. What it stands for must never be missing without a word.
pub const MORE_TEXT: &str = "(more: make the terminal higher)";

/// While a dialog is open that has no room.
pub fn too_small_to_ask(width: u16, height: u16) -> Message {
    message(
        "Terminal too small",
        format!(
            "This one is {width} columns by {height} rows. Make it larger to see the question. \
             ctrl-c quits."
        ),
    )
}

pub fn count(number: usize, what: &str) -> String {
    match number {
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    }
}

/// Rows of a list that are out of sight. The sign stands for one that needs a look.
pub fn hidden_hosts(number: usize, what: &str, marked: bool) -> Status {
    match marked {
        true => status(format!("! {number} {what}"), Tone::Warning),
        false => status(format!("{number} {what}"), Tone::Plain),
    }
}

/// Long enough for the names people use, short enough for a sentence.
fn short(name: &str) -> String {
    cut_middle(name, 60)
}

fn label(label: &Label) -> String {
    short(label.as_str())
}

pub fn name(name: &Label) -> String {
    label(name)
}

fn host_name(state: &State, id: &HostId) -> String {
    lists::host(state, id).map_or_else(|| "the server".into(), |host| label(&host.name))
}

// Hosts

pub fn group(group: lists::Group) -> &'static str {
    match group {
        lists::Group::NeedsLogin => "Needs login",
        lists::Group::Disconnected => "Disconnected",
        lists::Group::Reconnecting => "Reconnecting",
        lists::Group::Connected => "Connected",
        lists::Group::Other => "Other hosts",
    }
}

/// In the host list, where there is little room.
pub fn host_short(state: &State, host: &Host, client: Option<&ClientId>) -> Status {
    let active = lists::tunnels(state, &host.id).len();
    let tunnels = || {
        let tone = if active > 0 { Tone::Good } else { Tone::Plain };
        status(count(active, "tunnel"), tone)
    };
    let stopped = |tone| match active {
        0 => tunnels(),
        _ => status(format!("{active} stopped"), tone),
    };
    match &host.connection {
        _ if host.touch_key.is_some() => status("! touch key", Tone::Warning),
        Connection::NotConnected => match host.reach {
            Reach::NotChecked => status("not checked", Tone::Plain),
            Reach::Reachable => status("reachable", Tone::Plain),
            Reach::Unreachable => status("unreachable", Tone::Bad),
        },
        Connection::Connecting => status("connecting", Tone::Plain),
        Connection::LoggingIn { client_id, .. } if Some(client_id) == client => {
            status("! waiting", Tone::Warning)
        }
        Connection::LoggingIn { .. } => status("waiting", Tone::Plain),
        Connection::Connected { .. } => tunnels(),
        Connection::Reconnecting { .. } => status("retrying", Tone::Plain),
        Connection::NeedsLogin => stopped(Tone::Warning),
        Connection::Dropped => stopped(Tone::Bad),
        Connection::Failed { reason, .. } => match reason {
            ConnectFailure::Unreachable => status("unreachable", Tone::Bad),
            ConnectFailure::HostKeyChanged => status("! blocked", Tone::Bad),
            _ => status("! failed", Tone::Bad),
        },
        Connection::HostKeyChanged { .. } => status("! blocked", Tone::Bad),
    }
}

/// At the top of the host's own pane.
pub fn host_long(host: &Host, client: Option<&ClientId>, is_tiny: bool) -> Status {
    match &host.connection {
        _ if host.touch_key.is_some() => status("! touch your key", Tone::Warning),
        Connection::NotConnected => status("not connected", Tone::Plain),
        Connection::Connecting => status("connecting", Tone::Plain),
        Connection::LoggingIn { client_id, .. } if Some(client_id) == client => {
            status("! waiting for login", Tone::Warning)
        }
        Connection::LoggingIn { .. } => status("logging in", Tone::Plain),
        Connection::Connected { response_ms } if is_tiny => {
            status(format!("{response_ms} ms"), Tone::Good)
        }
        Connection::Connected { response_ms } => {
            status(format!("connected, {response_ms} ms"), Tone::Good)
        }
        Connection::Reconnecting { attempt, .. } => {
            status(format!("reconnecting, try {attempt}"), Tone::Plain)
        }
        Connection::NeedsLogin => status("! needs login", Tone::Warning),
        Connection::Dropped => status("! disconnected", Tone::Bad),
        Connection::Failed { reason, .. } => match reason {
            ConnectFailure::Unreachable => status("! unreachable", Tone::Bad),
            ConnectFailure::HostKeyChanged => status("! blocked", Tone::Bad),
            _ => status("! cannot connect", Tone::Bad),
        },
        Connection::HostKeyChanged { .. } => status("! blocked", Tone::Bad),
    }
}

/// "deploy@192.0.2.17", with the port if it is not the usual one.
pub fn login(host: &Host) -> String {
    let Some(target) = &host.target else {
        return "settings not read".into();
    };
    let (user, address) = (target.user.as_str(), target.address.as_str());
    match target.port {
        22 => format!("{user}@{address}"),
        port if address.contains(':') => format!("{user}@[{address}]:{port}"),
        port => format!("{user}@{address}:{port}"),
    }
}

pub fn no_hosts() -> Message {
    message(
        "No hosts yet",
        "Forward Port reads your hosts from ~/.ssh/config and found none there.",
    )
}

pub fn all_hidden() -> Message {
    message(
        "All hosts are hidden",
        "To show one again, press , for the settings and pick Hidden hosts.",
    )
}

pub fn no_host_matches(filter: &str) -> Message {
    message(
        format!("No host matches \"{}\"", short(filter)),
        "The filter looks at host names, users and addresses.",
    )
}

/// About the host itself, whatever it does.
pub fn same_name(host: &Host) -> Option<String> {
    let name = label(&host.name);
    host.also_in_ssh_config
        .then(|| format!("Your SSH config also has a host {name}. This one is used here."))
}

/// One sentence for all hosts that dropped for the same reason.
pub fn reconnecting(state: &State) -> Vec<String> {
    let causes = [
        (DropCause::NetworkChanged, "The network changed."),
        (DropCause::WokeUp, "This machine woke up."),
    ];
    let sentence = |(wanted, what): (DropCause, &str)| {
        let hosts: Vec<_> = (state.hosts.iter())
            .filter(|host| {
                matches!(host.connection, Connection::Reconnecting { cause, .. } if cause == wanted)
            })
            .collect();
        let tunnels: usize = (hosts.iter())
            .map(|host| lists::tunnels(state, &host.id).len())
            .sum();
        let number = match tunnels {
            0 => count(hosts.len(), "host"),
            _ => count(tunnels, "tunnel"),
        };
        (!hosts.is_empty()).then(|| format!("{what} Reconnecting {number}."))
    };
    causes.into_iter().filter_map(sentence).collect()
}

/// What a warning is about, to tell a new one from one that only counts differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    LocalNetwork,
    LoginShell,
    HostsFile,
    SavedFile,
    SettingsFile,
}

/// About all hosts, in the order they show.
pub fn warnings(state: &State) -> Vec<(Kind, String)> {
    let of = |it: &Warning| {
        let kind = match it {
            Warning::LocalNetwork { .. } => Kind::LocalNetwork,
            Warning::LoginShell { .. } => Kind::LoginShell,
            Warning::SavedTunnelsNeedNewerBuild => Kind::SavedFile,
        };
        (kind, warning(it))
    };
    let mut all: Vec<_> = state.warnings.iter().map(of).collect();
    let hosts = state.hosts_file_problem.map(hosts_file);
    all.extend(hosts.map(|text| (Kind::HostsFile, text)));
    let saved = state.saved_file_problem.map(|_| saved_file());
    all.extend(saved.map(|text| (Kind::SavedFile, text)));
    let settings = state.settings_file_problem.map(settings_file);
    all.extend(settings.map(|text| (Kind::SettingsFile, text)));
    all
}

pub fn more_warnings(number: usize) -> String {
    format!(
        "{} not shown. Make the terminal higher.",
        count(number, "more warning")
    )
}

fn warning(warning: &Warning) -> String {
    match warning {
        Warning::LocalNetwork { host_ids } => format!(
            "macOS may be blocking the local network for Forward Port. {} could not be checked. \
             Allow it in System Settings, Privacy & Security, Local Network.",
            count(host_ids.len(), "host")
        ),
        Warning::LoginShell { problem } => {
            let what = match problem {
                LoginShellProblem::TimedOut => "did not answer within 10 seconds",
                LoginShellProblem::Failed => "could not be read",
            };
            format!(
                "Your login shell {what}. Tools and keys that your shell profile sets up may be \
                 missing."
            )
        }
        Warning::SavedTunnelsNeedNewerBuild => format!(
            "Your saved tunnels are from a newer version of Forward Port, so they are not \
             listed. They are safe. Use the newer {NAME} to see them."
        ),
    }
}

/// At the same place as the warnings.
pub fn hosts_file(problem: FileProblem) -> String {
    let what = "so the hosts you added are not listed and hidden hosts show again.";
    match problem {
        FileProblem::NeedsNewerBuild => format!(
            "Your list of added hosts is from a newer version of Forward Port, {what} It is safe. \
             Use the newer {NAME} to see them."
        ),
        FileProblem::Damaged => format!(
            "The file hosts.json in the state folder of Forward Port cannot be read, {what} It is \
             left as it is."
        ),
    }
}

/// Only damaged ones: one from a newer build is a warning.
pub fn saved_file() -> String {
    "The file saved.json in the state folder of Forward Port could not be read, so the tunnels \
     saved in it are not listed. A copy of it is kept when you save one."
        .into()
}

pub fn settings_file(problem: FileProblem) -> String {
    let what = "so Forward Port uses its default settings.";
    match problem {
        FileProblem::NeedsNewerBuild => format!(
            "Your settings are from a newer version of Forward Port, {what} They are safe. Use \
             the newer {NAME} to change them."
        ),
        FileProblem::Damaged => format!(
            "The file settings.json in the state folder of Forward Port could not be read, {what} \
             A copy of it is kept when you change one."
        ),
    }
}

// One host

/// In place of the ports, while the host has none to show. `stopped` are its stopped tunnels,
/// `is_asked` is whether a question of its login waits for the user here.
pub fn connection(
    host: &Host,
    stopped: &[&Tunnel],
    client: Option<&ClientId>,
    is_asked: bool,
) -> Option<Message> {
    let about = about_connection(host, stopped.len(), client, is_asked)?;
    let connecting = match &host.connection {
        _ if host.touch_key.is_some() => return Some(about),
        Connection::NotConnected => "Connecting",
        Connection::NeedsLogin => "Logging in",
        Connection::Dropped => "Reconnecting",
        Connection::Failed { .. } | Connection::HostKeyChanged { .. } => "Trying again",
        _ => return Some(about),
    };
    // They were agreed to when they were made, and connecting does not ask again.
    let ports = stopped.iter().filter(|it| lists::asks_for_anyone(it));
    let ports: Vec<_> = ports.map(|tunnel| tunnel.server_port).collect();
    let ports = match ports[..] {
        [] => return Some(about),
        [port] => format!("port {port}"),
        _ => format!("{} ports", ports.len()),
    };
    let name = label(&host.name);
    Some(Message {
        text: format!(
            "{} {connecting} opens {ports} on {name} to anyone.",
            about.text
        ),
        ..about
    })
}

fn about_connection(
    host: &Host,
    stopped: usize,
    client: Option<&ClientId>,
    is_asked: bool,
) -> Option<Message> {
    let name = label(&host.name);
    if let Some(key) = &host.touch_key {
        return Some(message(ask::TOUCH, ask::waits_for_key(key)));
    }
    // They open again with the connection.
    let until_then = match stopped {
        0 => "",
        1 => " The tunnel is stopped until then.",
        _ => " The tunnels are stopped until then.",
    };
    Some(match &host.connection {
        Connection::Connected { .. } => return None,
        Connection::NotConnected => message(
            "Not connected",
            format!("Connect to see which ports are listening on {name}."),
        ),
        Connection::Connecting => message(
            format!("Connecting to {name}"),
            "The ports show when the connection is ready.",
        ),
        Connection::LoggingIn { client_id, .. } if Some(client_id) == client => match is_asked {
            true => message(
                format!("{name} is waiting for you"),
                "It asks something for its login.",
            ),
            false => message(
                format!("Logging in to {name}"),
                "Your answer is on its way. The ports show when the connection is ready.",
            ),
        },
        Connection::LoggingIn { client, .. } => {
            let (place, closing) = match client {
                ClientKind::Tui => ("the terminal", "the terminal version"),
                ClientKind::MenuBar => ("the menu bar", "the menu bar app"),
                ClientKind::Command => ("a command", "the command"),
            };
            message(
                format!("Logging in from {place}"),
                format!("Finish the login there. If {closing} closes, the login is cancelled."),
            )
        }
        Connection::Reconnecting { .. } => message(
            "Waiting for the connection",
            format!("The ports show again when {name} is back."),
        ),
        Connection::NeedsLogin => {
            // The daemon says the same after a first try and after a drop. Only a stopped tunnel
            // proves that there was a connection.
            let start = match stopped {
                0 => "Connecting needs",
                _ => "The connection dropped, and reconnecting needs",
            };
            message(
                format!("{name} needs you to log in"),
                format!("{start} your passphrase, password or a code.{until_then}"),
            )
        }
        // Not sent as long as nobody can turn it off (plan, task 12).
        Connection::Dropped => message(
            "The connection dropped",
            "Automatic reconnect is off for these tunnels.",
        ),
        Connection::Failed { reason, ssh_text } => Message {
            // The design has none here, and the sentence says it all.
            ssh_text: match reason {
                ConnectFailure::Unreachable => ForeignText::default(),
                _ => ssh_text.clone(),
            },
            ..failed(host, *reason)
        },
        Connection::HostKeyChanged { jump_host, .. } => {
            let whose = label(jump_host.as_ref().unwrap_or(&host.name));
            message(
                format!("The host key of {whose} changed"),
                "Forward Port did not connect. See what changed before you go on.",
            )
        }
    })
}

/// Only for a change that has no details.
fn key_changed(host: &Label) -> Message {
    message(
        format!("The host key of {} changed", label(host)),
        "Forward Port did not connect. The server may have been reinstalled, or someone may be \
         intercepting the connection. Ask the person who runs the server.",
    )
}

fn failed(host: &Host, reason: ConnectFailure) -> Message {
    let name = label(&host.name);
    let target = host.target.as_ref();
    let address = target.map_or_else(|| name.clone(), |target| label(&target.address));
    let port = target.map_or_else(
        || "its SSH port".into(),
        |target| format!("port {}", target.port),
    );
    match reason {
        ConnectFailure::Unreachable => message(
            format!("Cannot reach {name}"),
            format!(
                "{address} did not answer on {port}. Check that the server is on, and that you \
                 are on the right network or VPN."
            ),
        ),
        ConnectFailure::PortClosed => message(
            format!("Cannot connect to {name}"),
            format!(
                "{address} answers, but not on {port}. Check the port, and that the server \
                 accepts SSH."
            ),
        ),
        ConnectFailure::NameNotFound => message(
            format!("Cannot find {name}"),
            format!(
                "There is no address for {address}. Check the name, and that you are on the \
                 right network or VPN."
            ),
        ),
        ConnectFailure::LoginRefused => message(
            format!("{name} refused the login"),
            format!(
                "It accepted none of the keys or answers for {}.",
                target.map_or_else(|| "this user".into(), |target| label(&target.user))
            ),
        ),
        ConnectFailure::HostKeyChanged => key_changed(&host.name),
        ConnectFailure::Other => message(
            format!("Cannot connect to {name}"),
            "ssh ended before the login was done.",
        ),
    }
}

/// Of a connected host, why there is no list of ports.
pub fn scan(host: &Host, scan_every_seconds: u32) -> Option<Message> {
    let name = label(&host.name);
    let by_number = "You can still forward a port if you know its number.";
    Some(match &host.scan {
        Scan::Done {
            ports,
            may_miss_ports: true,
            ..
        } if ports.is_empty() => message(
            "No ports found",
            format!("The scan of {name} may not see every port. {by_number}"),
        ),
        Scan::Done { ports, .. } if ports.is_empty() => message(
            "No ports found",
            format!(
                "The scan found nothing listening on {name}. It looks again every {}.",
                count(scan_every_seconds as usize, "second")
            ),
        ),
        Scan::Done { .. } => return None,
        Scan::NotScanned | Scan::Scanning => message(
            "Scanning ports",
            format!("Reading what is listening on {name}."),
        ),
        Scan::NoShell => message(
            format!("{name} has no shell"),
            "The login works, but the server runs no commands, so its ports cannot be scanned. \
             Git hosts usually work this way.",
        ),
        Scan::NoTool => message(
            format!("Cannot scan {name}"),
            format!(
                "The server has none of the tools the scan needs (ss, netstat or lsof). {by_number}"
            ),
        ),
        Scan::Failed { ssh_text } => Message {
            ssh_text: ssh_text.clone(),
            ..message(format!("The scan of {name} failed"), by_number)
        },
    })
}

pub fn no_port_matches(filter: &str) -> Message {
    message(
        format!("No match for \"{}\"", short(filter)),
        "The filter looks at port numbers and program names.",
    )
}

// Ports

/// An IPv6 address needs brackets before a port.
fn bracketed(address: &str) -> String {
    match address.contains(':') {
        true => format!("[{address}]"),
        false => address.to_string(),
    }
}

/// "0.0.0.0", with how many more there are.
pub fn addresses(port: &ListeningPort) -> (String, String) {
    let first = port.addresses.first().map_or("", Label::as_str);
    let more = match port.addresses.len() {
        0 | 1 => String::new(),
        number => format!("+{}", number - 1),
    };
    (bracketed(first), more)
}

pub fn program(name: Option<&Label>) -> &str {
    name.map_or("unknown", Label::as_str)
}

/// The line under the port list. `reached` is the program that has the port in its place. A
/// tunnel from before that can still lead here.
pub fn port(port: &ListeningPort, reached: Option<&ListeningPort>, has_tunnel: bool) -> String {
    let number = port.port;
    if port.not_reached && !has_tunnel {
        let program = program(reached.and_then(|reached| reached.program.as_ref()));
        return format!("ssh reaches {program} on port {number}, not this one");
    }
    let addresses: Vec<_> = (port.addresses.iter())
        .map(|address| bracketed(address.as_str()))
        .collect();
    let addresses = addresses.join(", ");
    match (&port.program, &port.usually) {
        (Some(program), _) => format!("{} on {addresses}:{number}", program.as_str()),
        (None, Some(usually)) => {
            format!("unknown program, {number} is usually {}", usually.as_str())
        }
        (None, None) => format!("unknown program on {addresses}"),
    }
}

/// "1-10 of 14".
pub fn range(
    first: usize,
    last: usize,
    all: usize,
    left_out: usize,
    may_miss: bool,
    cells: usize,
) -> String {
    let range = format!("{first}-{last} of {all}");
    let [long, short] = match (left_out, may_miss) {
        (0, false) => return range,
        (0, true) => [", there may be more".into(), ", maybe more".into()],
        _ => [
            format!(", {left_out} more not listed"),
            format!(", {left_out} not listed"),
        ],
    };
    match width(&range) + width(&long) <= cells {
        true => range + &long,
        false => range + &short,
    }
}

/// In the row of the server's port that this forward leads to.
pub fn port_tunnel(forward: &Tunnel) -> Status {
    match forward.status {
        TunnelStatus::Open => status(format!("localhost:{}", forward.local_port), Tone::Good),
        _ => tunnel(forward),
    }
}

// Tunnels

/// For tunnels that are open to anyone and out of sight.
pub fn hidden_open(number: usize) -> Status {
    status(format!("! {number} open to anyone"), Tone::Warning)
}

/// Beside the ports there is room for three.
pub fn hidden_tunnels(number: usize) -> Option<Status> {
    (number > 0).then(|| status(format!("{number} more, press t"), Tone::Plain))
}

pub fn hidden(above: usize, below: usize) -> Vec<Status> {
    let part = |number: usize, text: &str| {
        (number > 0).then(|| status(format!("{number} {text}"), Tone::Plain))
    };
    let parts = [part(above, "above"), part(below, "more below")];
    parts.into_iter().flatten().collect()
}

/// Of the tunnels of all hosts, when there is no room for both numbers.
pub fn hidden_in_all(number: usize) -> Vec<Status> {
    (number > 0)
        .then(|| status(format!("{number} more"), Tone::Plain))
        .into_iter()
        .collect()
}

/// Who can connect, if that can be anyone, else what the tunnel does. For one narrow column.
pub fn tunnel_state(it: &Tunnel) -> Status {
    match who(it) {
        Some(who) if lists::maybe_anyone(it) => who,
        _ if it.status == TunnelStatus::Reconnecting => status("retrying", Tone::Plain),
        _ => match tunnel(it) {
            Status { text, tone } if text == "not open yet" => status("not open", tone),
            state => state,
        },
    }
}

/// What the tunnel does. Who can connect is [`who`].
pub fn tunnel(tunnel: &Tunnel) -> Status {
    match &tunnel.status {
        TunnelStatus::Opening => status("opening", Tone::Plain),
        TunnelStatus::Checking if lists::who(tunnel) == Some(WhoCanConnect::Nobody) => {
            status("not open yet", Tone::Plain)
        }
        TunnelStatus::Checking => status("checking", Tone::Plain),
        TunnelStatus::Open if lists::who(tunnel) == Some(WhoCanConnect::Nobody) => {
            status("not open yet", Tone::Plain)
        }
        TunnelStatus::Open if tunnel.answering == Answering::No => {
            status("no answer", Tone::Warning)
        }
        TunnelStatus::Open => status("listening", Tone::Good),
        TunnelStatus::Reconnecting => status("reconnecting", Tone::Plain),
        TunnelStatus::Closed { .. } => status("! closed", Tone::Warning),
        TunnelStatus::Refused { .. } => status("! refused", Tone::Bad),
        TunnelStatus::Stopped => status("! stopped", Tone::Bad),
        TunnelStatus::NotRunning => status("not running", Tone::Plain),
    }
}

/// Who can connect to an exposed port. A port that is open to anyone says so whatever else the
/// tunnel does.
pub fn who(tunnel: &Tunnel) -> Option<Status> {
    match lists::who(tunnel)? {
        WhoCanConnect::Anyone => Some(status("! anyone", Tone::Warning)),
        WhoCanConnect::NotConfirmed if lists::maybe_anyone(tunnel) => {
            Some(status("? unknown", Tone::Warning))
        }
        WhoCanConnect::ServerOnly if tunnel.status == TunnelStatus::Open => {
            Some(status("server only", Tone::Good))
        }
        _ => None,
    }
}

/// What stopping means for this tunnel.
pub fn stop(tunnel: &Tunnel) -> &'static str {
    match tunnel.status {
        TunnelStatus::Opening | TunnelStatus::Checking => "cancel",
        TunnelStatus::Closed { .. } => "keep closed",
        TunnelStatus::Refused { .. } | TunnelStatus::Stopped if !tunnel.saved => "remove",
        _ => "stop",
    }
}

/// The line under the lists for a selected tunnel.
pub fn tunnel_flags(tunnel: &Tunnel) -> String {
    let program = tunnel.program.as_ref();
    let program = program.map_or("unknown program", Label::as_str);
    match (tunnel.saved, tunnel.auto_reconnect) {
        (false, _) => format!("{program}, not saved"),
        (true, false) => format!("{program}, saved"),
        (true, true) => format!("{program}, saved, reconnects"),
    }
}

/// Whole sentences below a tunnel.
pub fn tunnel_notice(state: &State, tunnel: &Tunnel) -> Option<String> {
    let host = host_name(state, &tunnel.host_id);
    let port = format!("port {} on {host}", tunnel.server_port);
    let about = match &tunnel.status {
        TunnelStatus::Checking if lists::who(tunnel) == Some(WhoCanConnect::Nobody) => Some(
            format!("Checking who could connect to {port}. Nothing is open yet."),
        ),
        TunnelStatus::Checking => Some("The port is open. Checking who can connect.".into()),
        TunnelStatus::Closed { reason } => Some(closed(reason, tunnel, &host)),
        TunnelStatus::Refused { reason, ssh_text } => {
            let (local, server) = (tunnel.local_port, tunnel.server_port);
            let refusal = match own_words(reason, ssh_text) {
                Some(text) => text.to_string(),
                None => refusal(reason, local, server, &tunnel.host_id, state),
            };
            Some(match opens_to_anyone("Trying again", tunnel, &host) {
                None => refusal,
                Some(again) => format!("{refusal} {again}"),
            })
        }
        TunnelStatus::Open => return open(tunnel, &host),
        TunnelStatus::Stopped => {
            let start = opens_to_anyone("Starting it", tunnel, &host);
            match !tunnel.auto_reconnect && is_connected(state, tunnel) {
                false => start,
                true => {
                    let lost = "Its connection was lost, and it does not reconnect by itself.";
                    Some(start.map_or(lost.into(), |start| format!("{lost} {start}")))
                }
            }
        }
        TunnelStatus::NotRunning => opens_to_anyone("Starting it", tunnel, &host),
        TunnelStatus::Reconnecting if tunnel.waits_for_a_scan() => Some(format!(
            "This machine's ports cannot be scanned, so Forward Port cannot tell which program \
             has port {}. The port is closed until it can.",
            tunnel.local_port
        )),
        TunnelStatus::Opening | TunnelStatus::Reconnecting => None,
    };
    // Whatever the tunnel does, an open port is never left out.
    if !lists::maybe_anyone(tunnel) {
        return about;
    }
    let mut port = port;
    port.replace_range(..1, "P");
    let open = format!("{port} may still be open to anyone.");
    Some(about.map_or(open.clone(), |about| format!("{about} {open}")))
}

fn is_connected(state: &State, tunnel: &Tunnel) -> bool {
    let host = lists::host(state, &tunnel.host_id);
    host.is_some_and(|host| matches!(host.connection, Connection::Connected { .. }))
}

/// It was agreed to when the tunnel was made, and starting it does not ask again.
fn opens_to_anyone(start: &str, tunnel: &Tunnel, host: &str) -> Option<String> {
    let port = tunnel.server_port;
    lists::asks_for_anyone(tunnel)
        .then(|| format!("{start} opens port {port} on {host} to anyone."))
}

fn closed(reason: &ClosedReason, tunnel: &Tunnel, host: &str) -> String {
    let port = tunnel.server_port;
    let stays = "The tunnel stays closed until you choose.";
    match reason {
        ClosedReason::WouldOpenToAnyone => {
            format!("{host} would now open port {port} to anyone. {stays}")
        }
        ClosedReason::CannotTell {
            cause: CannotTell::UnclearScan,
        } => format!("The scan cannot tell who could connect to port {port} on {host}. {stays}"),
        ClosedReason::CannotTell {
            cause: CannotTell::NoScan,
        } => format!(
            "{host} cannot be scanned, so Forward Port cannot check who could connect to port \
             {port} there. {stays}"
        ),
        ClosedReason::OpenedToAnyone => format!(
            "You asked for server only, but {host} opened port {port} to anyone for a moment. \
             Forward Port closed it at once."
        ),
        ClosedReason::ProgramChanged if tunnel.has_no_names() => format!(
            "Forward Port does not know which program port {} on this machine is meant for. Port \
             {port} on {host} would be open to anyone, so it stays closed until you choose.",
            tunnel.local_port
        ),
        ClosedReason::ProgramChanged => {
            let program = tunnel.program.as_ref();
            let program = program.map_or_else(|| "Another program".into(), label);
            let before = tunnel.program_before.as_ref();
            let before = before.map_or_else(String::new, |before| {
                format!(", in place of {}", label(before))
            });
            format!(
                "{program} now uses port {} on this machine{before}. Port {port} was open to \
                 anyone, so Forward Port closed it until you choose.",
                tunnel.local_port
            )
        }
    }
}

fn open(tunnel: &Tunnel, host: &str) -> Option<String> {
    let (local, port) = (tunnel.local_port, tunnel.server_port);
    let name = tunnel.program.as_ref();
    let name = name.map_or_else(|| "The program".into(), label);
    let changed = |place: String, when| {
        let before = label(tunnel.program_before.as_ref()?);
        let program = tunnel.program.as_ref();
        let program = program.map_or_else(|| "Another program".into(), label);
        Some(format!(
            "{program} now answers on {place}. It was {before} when you {when} it."
        ))
    };
    let Direction::Expose {
        asked_for,
        who_can_connect,
    } = tunnel.direction
    else {
        if tunnel.answering == Answering::No {
            return Some(format!(
                "Nothing answers on port {port} of the server. {name} may have stopped. The \
                 tunnel is still open."
            ));
        }
        return changed(format!("port {port} of {host}"), "forwarded");
    };
    let unsure = "Treat it as open to anyone.";
    let stopped = format!("{name} has stopped on this machine");
    let answers = tunnel.answering != Answering::No;
    match (who_can_connect, answers) {
        (WhoCanConnect::Anyone, false) => Some(format!(
            "{stopped}, but port {port} on {host} is still open to anyone."
        )),
        (WhoCanConnect::NotConfirmed, false) => Some(format!(
            "{stopped}, but port {port} on {host} is still open. {unsure}"
        )),
        (_, false) => Some(format!(
            "{stopped}. The tunnel is still open, but nothing answers on port {local}."
        )),
        (WhoCanConnect::NotConfirmed, true) if asked_for == OpenTo::Anyone => Some(format!(
            "You opened port {port} although the scan cannot tell who can connect. {unsure}"
        )),
        (WhoCanConnect::NotConfirmed, true) => Some(format!(
            "The scan cannot tell who can connect to port {port} on {host}. {unsure}"
        )),
        (WhoCanConnect::Anyone, true) if asked_for == OpenTo::ServerOnly => Some(format!(
            "You asked for server only, but port {port} on {host} is open to anyone."
        )),
        (WhoCanConnect::ServerOnly, true) if asked_for == OpenTo::Anyone => Some(format!(
            "You asked for anyone, but {host} keeps port {port} to programs on the server \
             itself. Its GatewayPorts setting decides this. The tunnel works."
        )),
        _ => changed(format!("port {local} of this machine"), "exposed"),
    }
}

/// Why a tunnel with these ports could not open.
pub fn refusal(reason: &Refusal, local: u16, server: u16, host: &HostId, state: &State) -> String {
    let name = host_name(state, host);
    let free =
        |port: &Option<u16>| port.map_or_else(String::new, |port| format!(" {port} is free."));
    match reason {
        Refusal::LocalPortTaken { used_by, free_port } => format!(
            "Port {local} on this machine is used by {}.{}",
            port_user(used_by, state),
            free(free_port)
        ),
        Refusal::LocalPortNeedsAdmin { free_port } => format!(
            "Ports below 1024 need an administrator on this machine.{}",
            free(free_port)
        ),
        Refusal::ServerPortTaken { used_by } => format!(
            "Port {server} on {name} is already used by {}.",
            port_user(used_by, state)
        ),
        Refusal::ServerPortNeedsRoot => {
            let target = lists::host(state, host).and_then(|host| host.target.as_ref());
            let login = target.map_or_else(String::new, |target| {
                format!(" You are logged in as {}.", label(&target.user))
            });
            format!("Ports below 1024 on {name} need a root login.{login}")
        }
        Refusal::ServerSaidNo => format!(
            "{name} refused port {server} and gave no reason. Reverse tunnels are probably \
             turned off there."
        ),
        Refusal::Other => "The tunnel could not open.".into(),
    }
}

fn port_user(user: &PortUser, state: &State) -> String {
    match user {
        PortUser::Program { name: Some(name) } => label(name),
        PortUser::Program { name: None } => "another program".into(),
        PortUser::Tunnel { tunnel_id } => {
            let tunnel = state.tunnels.iter().find(|tunnel| tunnel.id == *tunnel_id);
            tunnel.map_or_else(
                || "another tunnel".into(),
                |tunnel| format!("the tunnel to {}", host_name(state, &tunnel.host_id)),
            )
        }
    }
}

// Dialogs

/// Title and text for picking another local port after this refusal, with a free one.
pub fn other_port(
    reason: &Refusal,
    local: u16,
    server: u16,
    host: &HostId,
    state: &State,
) -> Option<(String, String, u16)> {
    let (title, free) = match reason {
        Refusal::LocalPortTaken { free_port, .. } => {
            (format!("! Port {local} is taken"), free_port)
        }
        Refusal::LocalPortNeedsAdmin { free_port } => {
            (format!("! Port {local} needs an administrator"), free_port)
        }
        _ => return None,
    };
    let text = refusal(reason, local, server, host, state);
    Some((title, text, free.unwrap_or(local)))
}

pub fn pick_port(program: Option<&Label>, server: u16) -> (String, String) {
    let program = program.map_or_else(|| format!("port {server}"), label);
    (
        format!("Forward {program}"),
        "Choose the port it gets on this machine.".into(),
    )
}

pub fn by_number(host: &Host) -> (String, String) {
    (
        "Forward a port by number".into(),
        format!(
            "{} cannot be scanned, so type the number of the port you want.",
            label(&host.name)
        ),
    )
}

pub const WRONG_PORT: &str = "! Type a port number from 1 to 65535.";

pub fn disconnect(host: &Host, tunnels: usize) -> (String, String) {
    let text = match tunnels {
        0 => "It has no tunnels now.".into(),
        1 => "Its 1 tunnel stops.".into(),
        _ => format!("Its {tunnels} tunnels stop."),
    };
    // Cut here, so that the question mark stays.
    let name = cut_middle(host.name.as_str(), 28);
    (format!("! Disconnect {name}?"), text)
}

// Notices

pub const DIALOG_CLOSED: &str = "The connection to the background program ended, so the question \
                                 was closed. Nothing was done.";

pub fn host_gone(name: Option<&Label>) -> String {
    let name = name.map_or_else(|| "The host".into(), label);
    format!("{name} is no longer in the list of hosts.")
}

pub fn not_connected_any_more(name: Option<&Label>) -> String {
    let name = name.map_or_else(|| "The host".into(), label);
    format!("{name} is not connected any more.")
}

/// After the connection to the daemon ended while a key was still being carried out.
pub const NOT_DONE: &str = "The connection to the background program ended before this was done.";

pub const STARTED_AGAIN: &str =
    "The background program ended and was started again. Look at your tunnels: some may be closed.";

/// `None` when the state shows the problem itself.
pub fn failure(
    action: &Action,
    error: &Error,
    ssh_text: &ForeignText,
    state: &State,
) -> Option<Notice> {
    if let Error::Refused {
        reason,
        tunnel_id: None,
    } = error
        && let Some(text) = own_words(reason, ssh_text)
    {
        return Some(Notice::new(text));
    }
    if is_closed_until_a_crash(error, ssh_text) {
        return Some(Notice::new(ssh_text.lines().join(" ")));
    }
    let text = match error {
        Error::Refused { reason, tunnel_id } => match (action, tunnel_id) {
            (
                Action::Forward {
                    host_id,
                    server_port,
                    local_port,
                },
                _,
            )
            | (
                Action::Expose {
                    host_id,
                    server_port,
                    local_port,
                    ..
                },
                _,
            ) => refusal(reason, *local_port, *server_port, host_id, state),
            (_, Some(id)) => {
                let tunnel = state.tunnels.iter().find(|tunnel| tunnel.id == *id)?;
                if matches!(tunnel.status, TunnelStatus::Refused { .. }) {
                    return None;
                }
                let (local, server) = (tunnel.local_port, tunnel.server_port);
                refusal(reason, local, server, &tunnel.host_id, state)
            }
            _ => "The tunnel could not open.".into(),
        },
        Error::Closed { tunnel_id, reason } => match (tunnel_id, action) {
            // The daemon found it before it opened anything, so the tunnel does not say it.
            (Some(id), Action::AllowAnyone { .. }) => {
                let tunnel = state.tunnels.iter().find(|tunnel| tunnel.id == *id)?;
                let reason = reason.clone();
                if reason != ClosedReason::ProgramChanged
                    || tunnel.status == (TunnelStatus::Closed { reason })
                {
                    return None;
                }
                tunnels::not_for_another(tunnel.local_port)
            }
            (Some(_), _) => return None,
            (None, Action::Expose { local_port, .. })
                if *reason == ClosedReason::ProgramChanged =>
            {
                tunnels::not_for_another(*local_port)
            }
            (
                None,
                Action::Expose {
                    host_id,
                    server_port,
                    ..
                },
            ) => tunnels::not_exposed(state, host_id, *server_port, reason),
            (None, _) => "The server would open the port to anyone. Nothing is open.".into(),
        },
        Error::NeedsLogin => {
            let host = match action {
                Action::Connect { host_id }
                | Action::Forward { host_id, .. }
                | Action::Expose { host_id, .. } => host_name(state, host_id),
                Action::Start { tunnel_id }
                | Action::ChangePort { tunnel_id, .. }
                | Action::AllowAnyone { tunnel_id, .. } => {
                    let mut tunnels = state.tunnels.iter();
                    let tunnel = tunnels.find(|tunnel| tunnel.id == *tunnel_id);
                    tunnel.map_or_else(
                        || "The host".into(),
                        |tunnel| host_name(state, &tunnel.host_id),
                    )
                }
                _ => "The host".into(),
            };
            format!("{host} needs you to log in. Open it and press enter.")
        }
        Error::LoginCancelled {
            timed_out: Some(true),
        } => "The login took almost 2 minutes, and then a server ends it. Try again.".into(),
        Error::NotConnected { .. } | Error::LoginCancelled { .. } => return None,
        Error::LoginElsewhere { client, .. } => format!(
            "A login to this host is already open in {}.",
            match client {
                ClientKind::Tui => "the terminal",
                ClientKind::MenuBar => "the menu bar",
                ClientKind::Command => "a command",
            }
        ),
        Error::NotFound => "That is no longer in the list.".into(),
        Error::NotPossible if matches!(action, Action::RemoveHost { .. }) => {
            ask::NEEDED_BY_ANOTHER.into()
        }
        Error::NotPossible => "That is not possible right now.".into(),
        Error::CannotSave => cannot_save(action, state),
        _ if *action == Action::StopAll => tunnels::NOT_ALL_STOPPED.into(),
        Error::InvalidValue { field, problem } => ask::wrong_field(*field, *problem),
        Error::Other => "That did not work.".into(),
    };
    Some(Notice {
        ssh_text: ssh_text.clone(),
        ..Notice::new(text)
    })
}

/// Why the daemon did not write this, in the words of the warning about the same file.
fn cannot_save(action: &Action, state: &State) -> String {
    let newer = Some(FileProblem::NeedsNewerBuild);
    let is_newer = state
        .warnings
        .contains(&Warning::SavedTunnelsNeedNewerBuild);
    match action {
        Action::AddHost { .. } | Action::RemoveHost { .. } | Action::HideHost { .. }
            if state.hosts_file_problem.is_some() =>
        {
            let problem = state.hosts_file_problem;
            format!(
                "Nothing was done. {}",
                problem.map_or_else(String::new, hosts_file)
            )
        }
        Action::ChangeSettings { .. } if state.settings_file_problem == newer => {
            settings_file(FileProblem::NeedsNewerBuild)
        }
        Action::ChangeTunnel { .. } | Action::ChangePort { .. } | Action::Stop { .. }
            if is_newer =>
        {
            format!(
                "Nothing was saved. {}",
                warning(&Warning::SavedTunnelsNeedNewerBuild)
            )
        }
        Action::ChangeTunnel { .. } | Action::ChangePort { .. }
            if state.saved_file_problem.is_some() =>
        {
            "Nothing was saved. The file saved.json in the state folder of Forward Port could not \
             be read, and no copy of it could be made."
                .into()
        }
        _ => "Nothing was done, because Forward Port cannot write to its state folder.".into(),
    }
}

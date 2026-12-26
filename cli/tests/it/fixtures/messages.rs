//! Single messages that are not a state.

use app::proto::action::{Action, CheckCause, OpenTo, ShownProgram};
use app::proto::prompt::Question;
use app::proto::reply::{Error, Field, Outcome, ValueProblem};
use app::proto::state::{CannotTell, ClosedReason, ConnectFailure, PortUser, Refusal};
use app::proto::{
    ClientKind, ClientMessage, ClosingReason, DaemonMessage, ForeignText, Prompt, Verdict, Welcome,
};

use super::flows::flow;
use super::world::*;
use super::{Body, Fixture, Party};

/// Made-up build numbers.
pub const BUILD: u64 = 1_798_100_000;
pub const NEWER_BUILD: u64 = 1_798_190_000;

pub fn prompt(id: &str, action: &str, question: Question) -> Prompt {
    Prompt {
        id: id.into(),
        action_id: action.into(),
        host_id: ATLAS.into(),
        login_host: "atlas-staging".into(),
        login_user: "deploy".into(),
        from_proxy_command: None,
        wrong_answer: false,
        question,
    }
}

pub fn server_says(text: &str) -> Question {
    Question::ServerSays {
        server_text: ForeignText::new(text),
    }
}

pub fn passphrase() -> Question {
    Question::KeyPassphrase {
        key_file: "~/.ssh/id_ed25519".into(),
    }
}

pub fn failed(id: &str, error: Error, ssh_text: &str) -> DaemonMessage {
    DaemonMessage::Reply {
        id: id.into(),
        outcome: Outcome::Failed {
            error,
            ssh_text: ForeignText::new(ssh_text),
        },
    }
}

pub fn done(id: &str, tunnel_id: Option<&str>) -> DaemonMessage {
    DaemonMessage::Reply {
        id: id.into(),
        outcome: Outcome::Done {
            tunnel_id: tunnel_id.map(Into::into),
            host_id: None,
        },
    }
}

pub fn action(id: &str, action: Action) -> ClientMessage {
    ClientMessage::Action {
        id: id.into(),
        action,
    }
}

fn from_daemon(
    name: &'static str,
    tui: &'static [&'static str],
    message: DaemonMessage,
) -> Fixture {
    Fixture {
        name,
        tui,
        popover: &[],
        not_drawn: "",
        body: Body::Daemon(message),
    }
}

pub fn all() -> Vec<Fixture> {
    let mut all = prompts();
    all.extend(replies());
    all.push(Fixture {
        not_drawn: "\"Update needed\"",
        ..from_daemon(
            "welcome-update-needed",
            &[],
            DaemonMessage::Welcome(Welcome {
                protocol: 2,
                build: NEWER_BUILD,
                client_id: "c1".into(),
                verdict: Verdict::UpdateNeeded,
            }),
        )
    });
    all.push(Fixture {
        name: "list-actions",
        tui: &["80x24, add host"],
        popover: &["Add Host"],
        not_drawn: "",
        body: list_actions(),
    });
    all.push(Fixture {
        name: "list-errors",
        tui: &[],
        popover: &[],
        not_drawn: "errors that need no window of their own, and why the daemon closes a connection",
        body: list_errors(),
    });
    all
}

fn prompts() -> Vec<Fixture> {
    let ask = |name, tui, question| {
        from_daemon(
            name,
            tui,
            DaemonMessage::Prompt(prompt("p1", "a1", question)),
        )
    };
    let mut again = prompt("p2", "a1", server_says("Password:"));
    again.wrong_answer = true;
    let mut jump = prompt("p1", "a1", Question::Password);
    jump.host_id = "h7".into();
    jump.login_host = "edge-gate".into();
    jump.login_user = "jump".into();
    let mut proxy = prompt("p1", "a1", server_says("jump@edge-gate's password:"));
    proxy.from_proxy_command = Some(true);
    vec![
        ask(
            "prompt-key-passphrase",
            &["Key passphrase, only for ssh's own question"],
            passphrase(),
        ),
        from_daemon(
            "prompt-password-again",
            &["Password, after a wrong try"],
            DaemonMessage::Prompt(again),
        ),
        ask(
            "prompt-code",
            &["2FA code"],
            server_says("Verification code:"),
        ),
        ask(
            "prompt-server-imitates",
            &["A server that imitates the passphrase question"],
            server_says("Enter passphrase for key '/home/deploy/.ssh/id_ed25519':"),
        ),
        ask(
            "prompt-new-host-key",
            &["First connection, confirm host key"],
            Question::NewHostKey {
                address: "192.0.2.17".into(),
                key_type: "ED25519".into(),
                fingerprint: "SHA256:q7VxN2mPzR4tYb8KcLw0HsJd5fGa1eUo9iXn3vTyMkE".into(),
                known_hosts_file: "~/.ssh/known_hosts".into(),
            },
        ),
        Fixture {
            not_drawn: "ssh's own password question, asked for the jump host of maple-db",
            ..from_daemon(
                "prompt-jump-host-password",
                &[],
                DaemonMessage::Prompt(jump),
            )
        },
        Fixture {
            not_drawn: "an ssh in the ProxyCommand of the host asks, for a server that nobody knows",
            ..from_daemon("prompt-proxy-command", &[], DaemonMessage::Prompt(proxy))
        },
    ]
}

/// The ones that open a dialog.
fn replies() -> Vec<Fixture> {
    let closed = |reason| Error::Closed {
        reason,
        tunnel_id: None,
    };
    let refused = |reason| Error::Refused {
        reason,
        tunnel_id: None,
    };
    let reply = |name, tui, error| from_daemon(name, tui, failed("a1", error, ""));
    vec![
        reply(
            "reply-would-open-to-anyone",
            &["Asked for server only, the server would open it to anyone"],
            closed(ClosedReason::WouldOpenToAnyone),
        ),
        reply(
            "reply-cannot-tell",
            &["The scan cannot tell who could connect"],
            closed(ClosedReason::CannotTell {
                cause: CannotTell::UnclearScan,
            }),
        ),
        reply(
            "reply-cannot-tell-no-scan",
            &["No scan tool: exposing always asks first"],
            closed(ClosedReason::CannotTell {
                cause: CannotTell::NoScan,
            }),
        ),
        reply(
            "reply-local-port-taken-by-tunnel",
            &["Local port used by another tunnel"],
            refused(Refusal::LocalPortTaken {
                used_by: PortUser::Tunnel {
                    tunnel_id: "t1".into(),
                },
                free_port: Some(15432),
            }),
        ),
        reply(
            "reply-local-port-taken",
            &["Local port used by a program"],
            refused(Refusal::LocalPortTaken {
                used_by: PortUser::Program {
                    name: Some("java".into()),
                },
                free_port: Some(18080),
            }),
        ),
        reply(
            "reply-local-port-needs-admin",
            &["Local port below 1024"],
            refused(Refusal::LocalPortNeedsAdmin {
                free_port: Some(8081),
            }),
        ),
    ]
}

/// Every action once, over the data of `state-main`.
fn list_actions() -> Body {
    let (host_id, tunnel_id) = (|| ATLAS.into(), |id: &str| id.into());
    let actions = [
        Action::ShowHost {
            host_id: Some(host_id()),
            shows_list: None,
        },
        Action::ShowHost {
            host_id: None,
            shows_list: None,
        },
        Action::Connect { host_id: host_id() },
        Action::Disconnect { host_id: host_id() },
        Action::Scan {
            host_id: Some(host_id()),
        },
        Action::Scan { host_id: None },
        Action::Forward {
            host_id: host_id(),
            server_port: 3100,
            local_port: 3100,
        },
        Action::Expose {
            host_id: host_id(),
            local_port: 4000,
            server_port: 4000,
            open_to: OpenTo::ServerOnly,
            program: None,
        },
        // "Open to Anyone", for the program that the client showed then.
        Action::Expose {
            host_id: host_id(),
            local_port: 4000,
            server_port: 4000,
            open_to: OpenTo::Anyone,
            program: Some(ShownProgram {
                name: Some("python3".into()),
            }),
        },
        // It showed a program without a name.
        Action::Expose {
            host_id: host_id(),
            local_port: 4000,
            server_port: 4000,
            open_to: OpenTo::Anyone,
            program: Some(ShownProgram { name: None }),
        },
        Action::Start {
            tunnel_id: tunnel_id("t5"),
        },
        Action::Stop {
            tunnel_id: tunnel_id("t2"),
        },
        Action::AllowAnyone {
            tunnel_id: tunnel_id("t3"),
            program: None,
        },
        Action::AllowAnyone {
            tunnel_id: tunnel_id("t3"),
            program: Some(ShownProgram {
                name: Some("node".into()),
            }),
        },
        Action::ChangePort {
            tunnel_id: tunnel_id("t3"),
            port: 3001,
        },
        Action::ChangeTunnel {
            tunnel_id: tunnel_id("t2"),
            saved: Some(true),
            auto_reconnect: None,
            start_at_login: None,
        },
        Action::ChangeTunnel {
            tunnel_id: tunnel_id("t1"),
            saved: None,
            auto_reconnect: Some(false),
            start_at_login: Some(false),
        },
        Action::AddHost {
            name: "spruce-api".into(),
            address: "203.0.113.24".into(),
            port: 22,
            user: "deploy".into(),
            key_file: None,
            jump_host: None,
        },
        Action::AddHost {
            name: "maple-db".into(),
            address: "maple-db".into(),
            port: 22,
            user: "admin".into(),
            key_file: Some("~/.ssh/id_ed25519".into()),
            jump_host: Some("edge-gate".into()),
        },
        Action::RemoveHost {
            host_id: "h12".into(),
        },
        Action::HideHost {
            host_id: CODE_FORGE.into(),
            hidden: false,
        },
        Action::ChangeSettings {
            scan_every_seconds: Some(30),
            auto_reconnect: None,
        },
        Action::ChangeSettings {
            scan_every_seconds: None,
            auto_reconnect: Some(false),
        },
        Action::StopAll,
        Action::CheckConnections {
            cause: CheckCause::NetworkChanged,
        },
        Action::CheckConnections {
            cause: CheckCause::WokeUp,
        },
        Action::ReportEnvironment {
            path: Some("/usr/local/bin:/usr/bin:/bin".into()),
            ssh_auth_sock: Some("/tmp/made-up-agent.sock".into()),
        },
    ];
    let messages = (1..).zip(actions).map(|(n, a)| {
        let message = action(&format!("a{n}"), a);
        (Party::MenuBar, Party::Daemon, Body::Client(message))
    });
    flow(messages.collect())
}

/// Errors, and reasons to close, that no other file shows.
fn list_errors() -> Body {
    let not_connected = |reason, ssh_text| (Error::NotConnected { reason }, ssh_text);
    let invalid = |field, problem| (Error::InvalidValue { field, problem }, "");
    let errors = [
        not_connected(
            ConnectFailure::Unreachable,
            "ssh: connect to host 198.51.100.80 port 22: Connection timed out",
        ),
        not_connected(
            ConnectFailure::PortClosed,
            "ssh: connect to host 198.51.100.80 port 22: Connection refused",
        ),
        not_connected(
            ConnectFailure::NameNotFound,
            "ssh: Could not resolve hostname build.example.net: Name or service not known",
        ),
        not_connected(
            ConnectFailure::LoginRefused,
            "deploy@192.0.2.17: Permission denied (publickey,password).",
        ),
        not_connected(ConnectFailure::HostKeyChanged, ""),
        not_connected(
            ConnectFailure::Other,
            "kex_exchange_identification: Connection closed by remote host",
        ),
        (Error::LoginCancelled { timed_out: None }, ""),
        (
            Error::LoginElsewhere {
                client_id: "c2".into(),
                client: ClientKind::Command,
            },
            "",
        ),
        (Error::NeedsLogin, ""),
        (Error::NotFound, ""),
        (Error::NotPossible, ""),
        (
            Error::Refused {
                reason: Refusal::ServerSaidNo,
                tunnel_id: Some("t3".into()),
            },
            "Error: remote port forwarding failed for listen port 3000",
        ),
        (
            Error::Closed {
                reason: ClosedReason::OpenedToAnyone,
                tunnel_id: Some("t3".into()),
            },
            "",
        ),
        (
            Error::Refused {
                reason: Refusal::Other,
                tunnel_id: Some("t2".into()),
            },
            "mux_client_request_session: read from master failed: Broken pipe",
        ),
        (Error::CannotSave, ""),
        (
            Error::Other,
            "Control socket connect(/run/made-up): Connection refused",
        ),
        invalid(Field::Name, ValueProblem::Taken),
        invalid(Field::Address, ValueProblem::Empty),
        invalid(Field::Port, ValueProblem::NotAllowed),
        invalid(Field::User, ValueProblem::NotAllowed),
        invalid(Field::KeyFile, ValueProblem::NotFound),
        invalid(Field::JumpHost, ValueProblem::NotFound),
        invalid(Field::ScanEverySeconds, ValueProblem::NotAllowed),
        (
            Error::LoginCancelled {
                timed_out: Some(true),
            },
            "",
        ),
    ];
    let mut messages: Vec<_> = (1..)
        .zip(errors)
        .map(|(n, (error, ssh_text))| failed(&format!("a{n}"), error, ssh_text))
        .collect();
    messages.push(DaemonMessage::Reply {
        id: "a30".into(),
        outcome: Outcome::Done {
            tunnel_id: None,
            host_id: Some("h12".into()),
        },
    });
    messages.extend(
        [
            ClosingReason::Stopping,
            ClosingReason::BadMessage,
            ClosingReason::LineTooLong,
            ClosingReason::StateTooLong,
        ]
        .map(|reason| DaemonMessage::Closing { reason }),
    );
    flow(
        messages
            .into_iter()
            .map(|message| (Party::Daemon, Party::MenuBar, Body::Daemon(message)))
            .collect(),
    )
}

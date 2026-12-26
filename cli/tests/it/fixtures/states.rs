//! One `state` per design screen.

use app::proto::action::OpenTo;
use app::proto::state::*;
use app::proto::{ClientKind, DaemonMessage, State};

use super::world::*;
use super::{Body, Fixture};

const FINGERPRINT: &str = "SHA256:q7VxN2mPzR4tYb8KcLw0HsJd5fGa1eUo9iXn3vTyMkE";
const OTHER_FINGERPRINT: &str = "SHA256:Zt3GkW8rBn6QpDe1YhCu4sLx7oVaMj2iTf9wKbR5NcA";

fn screen(
    name: &'static str,
    tui: &'static [&'static str],
    popover: &'static [&'static str],
    mut state: State,
) -> Fixture {
    state.tunnels.iter_mut().for_each(Tunnel::update_needs_look);
    Fixture {
        name,
        tui,
        popover,
        not_drawn: "",
        body: Body::Daemon(DaemonMessage::State(state)),
    }
}

fn not_drawn(name: &'static str, what: &'static str, state: State) -> Fixture {
    Fixture {
        not_drawn: what,
        ..screen(name, &[], &[], state)
    }
}

pub fn all() -> Vec<Fixture> {
    let mut all = Vec::new();
    all.extend(hosts());
    all.extend(one_host());
    all.extend(exposes());
    all.extend(worst_case());
    all.push(newer_daemon());
    all
}

fn changed(change: impl FnOnce(&mut State)) -> State {
    let mut state = demo();
    change(&mut state);
    state
}

fn with_warning(warning: Warning) -> State {
    changed(|state| state.warnings.push(warning))
}

fn logging_in(client_id: &str, client: ClientKind) -> State {
    let mut state = atlas_with(vec![]);
    let connection = Connection::LoggingIn {
        client_id: client_id.into(),
        client,
    };
    state.drop_host(ATLAS, connection, TunnelStatus::Stopped);
    state
}

fn hosts() -> Vec<Fixture> {
    let empty = Scan::done(NOW - 8, vec![]);
    let mut lan: Vec<Host> = ["studio-nas", "lab-pi", "print-box"]
        .iter()
        .zip(["h21", "h22", "h23"])
        .map(|(name, id)| host(id, name, "home", &format!("{name}.local")))
        .collect();
    lan.iter_mut().for_each(|h| h.reach = Reach::NotChecked);
    let blocked_ids = lan.iter().map(|host| host.id.clone()).collect();
    lan.extend(demo_hosts().drain(2..6));

    vec![
        screen(
            "state-main",
            &[
                "80x24, server ports",
                "80x24, this machine’s ports",
                "80x24, warning before opening to anyone",
                "80x24, a forwarded port selected",
                "80x24, tunnels pane focused, saved tunnel",
                "80x24, hosts pane focused",
                "80x24, choosing the local port",
                "80x24, choosing the server port",
                "80x24, all tunnels",
                "80x24, settings",
                "80x24, stop all and quit",
                "80x24 with NO_COLOR",
                "80x24, light terminal",
                "60x24, hosts",
                "60x24, one host",
                "60x24, this machine’s ports",
                "60x24, warning before opening to anyone",
                "60x24, all tunnels",
                "40x24, hosts",
                "40x24, one host",
                "40x24, this machine’s ports",
                "40x24, warning before opening to anyone",
                "Host filter with no match",
                "Port filter with no match",
            ],
            &["Quit with tunnels running"],
            demo(),
        ),
        screen(
            "state-open-to-anyone",
            &[
                "Hosts with a tunnel that needs a look",
                "80x12, the lowest height",
            ],
            &["Quit with a port open to anyone"],
            changed(|state| {
                *state.tunnel("t3") =
                    expose("t3", ATLAS, 3000, 3000, "node", WhoCanConnect::Anyone);
                *state.tunnel("t4") = no_answer(state.tunnel("t4").clone());
            }),
        ),
        screen(
            "state-problems",
            &[
                "All tunnels, problems first",
                "All tunnels, problems first, NO_COLOR",
                "40x24, all tunnels, one open to anyone",
            ],
            &[],
            changed(|state| {
                state.tunnels = vec![
                    saved(closed(
                        expose("t3", ATLAS, 3000, 3000, "node", WhoCanConnect::ServerOnly),
                        ClosedReason::WouldOpenToAnyone,
                    )),
                    no_answer(forward("t2", ATLAS, 6379, 6379, "redis-server")),
                    no_answer(expose(
                        "t7",
                        ATLAS,
                        4000,
                        4000,
                        "python3",
                        WhoCanConnect::Anyone,
                    )),
                    at_login(forward("t1", ATLAS, 5432, 5432, "postgres")),
                    forward("t8", PINE, 15432, 5432, "postgres"),
                    saved(shut(
                        forward("t4", PINE, 9090, 9090, "prometheus"),
                        TunnelStatus::Reconnecting,
                    )),
                    state.tunnel("t5").clone(),
                ]
            }),
        ),
        screen(
            "state-no-tunnels",
            &["All tunnels, none yet"],
            &[],
            changed(|state| state.tunnels.clear()),
        ),
        screen("state-no-hosts", &["No hosts"], &[], state(vec![], vec![])),
        screen(
            "state-network-changed",
            &["After sleep or a network change"],
            &[],
            changed(|state| {
                for id in [ATLAS, PINE] {
                    let connection = Connection::Reconnecting {
                        attempt: 3,
                        cause: DropCause::NetworkChanged,
                    };
                    state.drop_host(id, connection, TunnelStatus::Reconnecting);
                }
            }),
        ),
        screen(
            "state-reconnecting",
            &[],
            &["Tunnels reconnecting"],
            changed(|state| {
                let connection = Connection::Reconnecting {
                    attempt: 1,
                    cause: DropCause::ConnectionLost,
                };
                state.drop_host(ATLAS, connection, TunnelStatus::Reconnecting);
            }),
        ),
        screen(
            "state-hosts-dropped",
            &[],
            &["Hosts that dropped: needs login, disconnected"],
            changed(|state| {
                state.drop_host(ATLAS, Connection::NeedsLogin, TunnelStatus::Stopped);
                state.drop_host(PINE, Connection::Dropped, TunnelStatus::Stopped);
                let birch = connected(
                    state.host(BIRCH).clone(),
                    24,
                    vec![port(443, "nginx", "0.0.0.0")],
                );
                *state.host(BIRCH) = birch;
                *state.tunnel("t5") = at_login(forward("t5", BIRCH, 8443, 443, "nginx"));
            }),
        ),
        screen(
            "state-local-network",
            &["macOS blocks the local network"],
            &[],
            {
                let mut state = state(lan, vec![]);
                state.warnings.push(Warning::LocalNetwork {
                    host_ids: blocked_ids,
                });
                state
            },
        ),
        not_drawn(
            "state-login-shell-failed",
            "the login shell cannot be read",
            with_warning(Warning::LoginShell {
                problem: LoginShellProblem::TimedOut,
            }),
        ),
        not_drawn(
            "state-saved-tunnels-need-newer-build",
            "saved tunnels need a newer build",
            {
                let mut state = with_warning(Warning::SavedTunnelsNeedNewerBuild);
                state.warnings.push(Warning::LoginShell {
                    problem: LoginShellProblem::Failed,
                });
                state.tunnels.clear();
                state
            },
        ),
        not_drawn(
            "state-added-hosts-need-newer-build",
            "the list of added and hidden hosts needs a newer build",
            changed(|state| {
                state.hosts_file_problem = Some(FileProblem::NeedsNewerBuild);
                state.hosts.iter_mut().for_each(|host| host.hidden = false);
            }),
        ),
        not_drawn(
            "state-saved-and-settings-damaged",
            "the saved tunnels and the settings could not be read",
            changed(|state| {
                state.saved_file_problem = Some(FileProblem::Damaged);
                state.settings_file_problem = Some(FileProblem::Damaged);
                state.tunnels.clear();
            }),
        ),
        screen(
            "state-no-local-ports",
            &["No ports on this machine"],
            &[],
            changed(|state| {
                let cedar = connected(state.host(CEDAR).clone(), 42, vec![]);
                *state.host(CEDAR) = cedar;
                state.local_scan = empty;
            }),
        ),
    ]
}

fn one_host() -> Vec<Fixture> {
    vec![
        not_drawn(
            "state-connecting",
            "starting a saved tunnel connects its host",
            changed(|state| {
                state.host(CEDAR).connection = Connection::Connecting;
                *state.tunnel("t6") = saved(shut(
                    expose("t6", CEDAR, 8025, 8025, "mailpit", WhoCanConnect::Nobody),
                    TunnelStatus::Opening,
                ));
            }),
        ),
        screen(
            "state-login-in-menu-bar",
            &["Login open in the menu bar app"],
            &["Waiting for a login window"],
            logging_in("c1", ClientKind::MenuBar),
        ),
        screen(
            "state-login-in-terminal",
            &[
                "Key passphrase, only for ssh's own question",
                "Password, after a wrong try",
                "2FA code",
                "A server that imitates the passphrase question",
                "First connection, confirm host key",
            ],
            &["Login open in the terminal version"],
            logging_in("c2", ClientKind::Tui),
        ),
        screen(
            "state-needs-login",
            &["Needs login after a failed reconnect"],
            &[],
            changed(|state| {
                state.drop_host(ATLAS, Connection::NeedsLogin, TunnelStatus::Stopped);
            }),
        ),
        screen(
            "state-dropped",
            &["Dropped, automatic reconnect off"],
            &[],
            changed(|state| {
                state.settings.auto_reconnect = false;
                state.drop_host(ATLAS, Connection::Dropped, TunnelStatus::Stopped);
                for tunnel in &mut state.tunnels[..3] {
                    tunnel.auto_reconnect = false;
                }
            }),
        ),
        screen(
            "state-unreachable",
            &["Host unreachable"],
            &[],
            changed(|state| {
                state.host(OLD_WIKI).connection = Connection::Failed {
                    reason: ConnectFailure::Unreachable,
                    ssh_text: app::proto::ForeignText::new(
                        "ssh: connect to host 198.51.100.80 port 22: Connection timed out",
                    ),
                };
            }),
        ),
        screen(
            "state-host-key-changed",
            &["Host key changed, blocked", "40x24, host key changed"],
            &["Host key changed, not connected"],
            {
                let mut state = atlas_with(vec![]);
                let changed = Connection::HostKeyChanged {
                    key_type: "ED25519".into(),
                    saved_fingerprint: Some(FINGERPRINT.into()),
                    fingerprint: OTHER_FINGERPRINT.into(),
                    remove_command: "ssh-keygen -R 192.0.2.17".into(),
                    jump_host: None,
                };
                state.drop_host(ATLAS, changed, TunnelStatus::Stopped);
                state
            },
        ),
        screen(
            "state-host-key-changed-port",
            &["Host key changed, host on port 2222"],
            &[],
            changed(|state| {
                let host = state.host(EDGE);
                host.target.as_mut().unwrap().port = 2222;
                host.connection = Connection::HostKeyChanged {
                    key_type: "ED25519".into(),
                    saved_fingerprint: Some(OTHER_FINGERPRINT.into()),
                    fingerprint: FINGERPRINT.into(),
                    remove_command: r#"ssh-keygen -R "[203.0.113.5]:2222""#.into(),
                    jump_host: None,
                };
            }),
        ),
        not_drawn(
            "state-host-key-changed-jump",
            "the host key of a jump host changed, so the host behind it is blocked",
            changed(|state| {
                state.host(MAPLE).connection = Connection::HostKeyChanged {
                    key_type: "ED25519".into(),
                    saved_fingerprint: Some(OTHER_FINGERPRINT.into()),
                    fingerprint: FINGERPRINT.into(),
                    remove_command: "ssh-keygen -f /home/deploy/.ssh/known_hosts2 -R 203.0.113.5"
                        .into(),
                    jump_host: Some("edge-gate".into()),
                };
            }),
        ),
        not_drawn(
            "state-touch-key",
            "ssh waits until somebody touches a security key",
            changed(|state| {
                let host = state.host(MAPLE);
                host.connection = Connection::Connecting;
                host.touch_key = Some(format!("ED25519-SK {FINGERPRINT}").as_str().into());
            }),
        ),
        screen("state-scanning", &["Scanning"], &[], {
            let mut state = atlas_with(vec![]);
            state.host(ATLAS).scan = Scan::Scanning;
            state
        }),
        not_drawn(
            "state-scan-failed",
            "the scan tool is there but fails",
            changed(|state| {
                state.host(PINE).scan = Scan::Failed {
                    ssh_text: app::proto::ForeignText::new("bash: fork: Cannot allocate memory"),
                };
            }),
        ),
        not_drawn(
            "state-same-port-twice",
            "two programs have the same port on different addresses, and ssh reaches only one",
            changed(|state| {
                let ports = vec![
                    not_reached(port(8080, "node", "192.0.2.40")),
                    port(8080, "java", "127.0.0.1"),
                    port(22, "sshd", "0.0.0.0"),
                ];
                state.host(PINE).scan = Scan::done(NOW - 8, ports);
                state.local_scan = Scan::done(
                    NOW - 8,
                    vec![
                        not_reached(port(5173, "node", "::1")),
                        port(5173, "vite", "127.0.0.1"),
                    ],
                );
            }),
        ),
        not_drawn(
            "state-forward-refused",
            "ssh failed for a reason that only its own text tells",
            atlas_with(vec![refused(
                forward("t2", ATLAS, 6379, 6379, "redis-server"),
                Refusal::Other,
                "mux_client_request_session: read from master failed: Broken pipe",
            )]),
        ),
        screen(
            "state-no-server-ports",
            &["No ports on the server"],
            &[],
            changed(|state| {
                let cedar = connected(state.host(CEDAR).clone(), 42, vec![]);
                *state.host(CEDAR) = cedar;
            }),
        ),
        screen(
            "state-unknown-programs",
            &["Programs the login cannot see"],
            &[],
            {
                let mut state = atlas_with(vec![]);
                let mut ports = atlas_ports();
                for port in &mut ports {
                    if ![4317, 8080].contains(&port.port) {
                        port.program = None;
                    }
                    port.usually = match port.port {
                        5432 => Some("postgres".into()),
                        6379 => Some("redis".into()),
                        9200 => Some("elasticsearch".into()),
                        _ => None,
                    };
                }
                state.host(ATLAS).scan = Scan::done(NOW - 8, ports);
                state
            },
        ),
        screen(
            "state-no-shell",
            &["Host with no shell"],
            &[],
            changed(|state| {
                let forge = state.host(CODE_FORGE);
                forge.hidden = false;
                forge.connection = Connection::Connected { response_ms: 38 };
                forge.scan = Scan::NoShell;
            }),
        ),
        screen(
            "state-no-scan-tool",
            &[
                "Host with no scan tool",
                "No scan tool: forward a port by number",
                "No scan tool: exposing always asks first",
            ],
            &[],
            changed(|state| {
                let cedar = state.host(CEDAR);
                cedar.connection = Connection::Connected { response_ms: 42 };
                cedar.scan = Scan::NoTool;
            }),
        ),
        not_drawn(
            "state-scan-may-miss-ports",
            "the server has only `lsof`, which shows only the programs of the user",
            {
                let mut state = atlas_with(vec![]);
                let mut ports = atlas_ports();
                ports.retain(|port| port.program.is_some());
                let mut scan = Scan::done(NOW - 8, ports);
                if let Scan::Done { may_miss_ports, .. } = &mut scan {
                    *may_miss_ports = true;
                }
                state.host(ATLAS).scan = scan;
                state
            },
        ),
        not_drawn(
            "state-host-added",
            "a host added by hand, which can be removed",
            {
                let mut state = demo();
                let mut spruce = host("h12", "spruce-api", "deploy", "203.0.113.24");
                spruce.source = HostSource::Added;
                state.hosts.push(spruce);
                state
            },
        ),
        not_drawn(
            "state-host-added-same-name",
            "a host added by hand, and the SSH config has another one with its name",
            {
                let mut state = demo();
                let mut spruce = host("h12", "spruce-api", "deploy", "203.0.113.24");
                spruce.source = HostSource::Added;
                spruce.also_in_ssh_config = true;
                state.hosts.push(spruce);
                state
            },
        ),
    ]
}

fn exposes() -> Vec<Fixture> {
    let node = |who| expose("t3", ATLAS, 3000, 3000, "node", who);
    let python = |who| expose("t7", ATLAS, 4000, 4000, "python3", who);
    let nobody = WhoCanConnect::Nobody;
    let checking = shut(node(nobody), TunnelStatus::Checking);

    vec![
        screen(
            "state-expose-checking",
            &["Expose: checking first, nothing open yet"],
            &[],
            atlas_with(vec![checking.clone()]),
        ),
        // The port is open and its first scan is running.
        not_drawn(
            "state-expose-confirming",
            "the port is open and its first scan runs, so \"Nothing is open yet\" is wrong",
            {
                let mut tunnel = checking;
                tunnel.direction = Direction::Expose {
                    asked_for: OpenTo::ServerOnly,
                    who_can_connect: WhoCanConnect::NotConfirmed,
                };
                atlas_with(vec![tunnel])
            },
        ),
        screen(
            "state-expose-closed",
            &["After a reconnect: stays closed until the user chooses"],
            &[],
            atlas_with(vec![
                saved(closed(node(nobody), ClosedReason::WouldOpenToAnyone)),
                saved(closed(
                    python(nobody),
                    ClosedReason::CannotTell {
                        cause: CannotTell::UnclearScan,
                    },
                )),
            ]),
        ),
        screen(
            "state-expose-opened-to-anyone",
            &["Rare: opened to anyone after all, closed at once"],
            &[],
            atlas_with(vec![closed(node(nobody), ClosedReason::OpenedToAnyone)]),
        ),
        screen(
            "state-expose-kept-server-only",
            &["Asked for anyone, server kept it server only"],
            &[],
            {
                let mut tunnel = node(nobody);
                tunnel.direction = Direction::Expose {
                    asked_for: OpenTo::Anyone,
                    who_can_connect: WhoCanConnect::ServerOnly,
                };
                atlas_with(vec![tunnel])
            },
        ),
        screen(
            "state-expose-not-confirmed",
            &["Opened anyway, not confirmed who can connect"],
            &[],
            atlas_with(vec![python(WhoCanConnect::NotConfirmed)]),
        ),
        screen(
            "state-expose-refused",
            &["Reverse forward refused: port in use, below 1024"],
            &[],
            {
                let taken = |name: Option<&str>| Refusal::ServerPortTaken {
                    used_by: PortUser::Program {
                        name: name.map(Into::into),
                    },
                };
                atlas_with(vec![
                    refused(
                        expose("t3", ATLAS, 3000, 3100, "node", nobody),
                        taken(Some("grafana")),
                        "",
                    ),
                    refused(
                        expose("t7", ATLAS, 4000, 4001, "python3", nobody),
                        taken(None),
                        "",
                    ),
                    refused(
                        expose("t8", ATLAS, 8025, 25, "mailpit", nobody),
                        Refusal::ServerPortNeedsRoot,
                        "",
                    ),
                ])
            },
        ),
        screen(
            "state-expose-server-said-no",
            &["Reverse forward refused: turned off on the server"],
            &[],
            atlas_with(vec![refused(
                node(nobody),
                Refusal::ServerSaidNo,
                "Error: remote port forwarding failed for listen port 3000",
            )]),
        ),
        screen(
            "state-program-changed",
            &["Another program now uses the exposed port"],
            &[],
            {
                let mut ruby = closed(python(WhoCanConnect::Anyone), ClosedReason::ProgramChanged);
                ruby.program = Some("ruby".into());
                ruby.program_before = Some("python3".into());
                let mut deno = node(WhoCanConnect::ServerOnly);
                deno.program = Some("deno".into());
                deno.program_before = Some("node".into());
                let mut state = atlas_with(vec![ruby, deno]);
                let mut ports = local_ports();
                ports[0].program = Some("deno".into());
                ports[1].program = Some("ruby".into());
                state.local_scan = Scan::done(NOW - 8, ports);
                state
            },
        ),
        screen(
            "state-program-stopped",
            &["The program behind a tunnel stopped"],
            &[],
            {
                let mut state = atlas_with(vec![
                    no_answer(python(WhoCanConnect::Anyone)),
                    no_answer(forward("t2", ATLAS, 6379, 6379, "redis-server")),
                    no_answer(node(WhoCanConnect::ServerOnly)),
                ]);
                let mut ports = atlas_ports();
                ports.retain(|port| port.port != 6379);
                state.host(ATLAS).scan = Scan::done(NOW - 8, ports);
                let mut ports = local_ports();
                ports.retain(|port| ![3000, 4000].contains(&port.port));
                state.local_scan = Scan::done(NOW - 8, ports);
                state
            },
        ),
    ]
}

fn worst_case() -> Vec<Fixture> {
    let mut long_alias = worst();
    long_alias.tunnels.truncate(1);
    long_alias.tunnels[0] = closed(
        long_alias.tunnels[0].clone(),
        ClosedReason::WouldOpenToAnyone,
    );
    let mut empty = worst();
    empty.hosts.drain(..2);
    empty.tunnels.clear();
    empty.local_scan = Scan::done(NOW - 8, vec![]);
    vec![
        screen(
            "state-worst",
            &[
                "80x24, 60 hosts and 200 ports",
                "60x24, 200 ports, scrolled",
                "80x24, a port open to anyone",
                "80x24, 14 tunnels",
                "40x24, 200 ports",
                "80x24, tunnels of one host",
            ],
            &[],
            worst(),
        ),
        screen(
            "state-worst-closed",
            &["80x24, long alias in a warning"],
            &[],
            long_alias,
        ),
        screen(
            "state-worst-empty",
            &["80x24, no tunnels, no local ports"],
            &[],
            empty,
        ),
    ]
}

/// See rule 3 in `src/proto/mod.rs`: unknown fields do nothing, and an unknown "who can
/// connect" is open to anyone.
fn newer_daemon() -> Fixture {
    let mut state = state(
        demo_hosts().drain(..1).collect(),
        vec![expose(
            "t1",
            ATLAS,
            4000,
            4000,
            "python3",
            WhoCanConnect::Anyone,
        )],
    );
    state.tunnels[0].update_needs_look();
    let mut value = serde_json::to_value(DaemonMessage::State(state)).unwrap();
    value["from_the_future"] = "ignore me".into();
    value["hosts"][0]["from_the_future"] = 1.into();
    value["hosts"][0]["connection"]["from_the_future"] = true.into();
    let tunnel = &mut value["tunnels"][0];
    tunnel["from_the_future"] = serde_json::json!({ "type": "something_new" });
    tunnel["direction"]["who_can_connect"] = "friends_only".into();
    Fixture {
        name: "state-from-newer-daemon",
        tui: &[],
        popover: &[],
        not_drawn: "a client must not break on what it does not know",
        body: Body::Newer(value),
    }
}

//! The design's made-up data (`docs/design-src/data.mjs`), as protocol types.

use app::proto::action::OpenTo;
use app::proto::state::*;
use app::proto::{HostId, TunnelId};

/// A fixed time, never the clock.
pub const NOW: u64 = 1_798_200_000;

pub const ATLAS: &str = "h1";
pub const PINE: &str = "h2";
pub const BIRCH: &str = "h3";
pub const CEDAR: &str = "h5";
pub const EDGE: &str = "h6";
pub const MAPLE: &str = "h7";
pub const OLD_WIKI: &str = "h9";
pub const CODE_FORGE: &str = "h10";

pub fn host(id: &str, name: &str, user: &str, address: &str) -> Host {
    Host {
        id: id.into(),
        name: name.into(),
        source: HostSource::SshConfig,
        also_in_ssh_config: false,
        hidden: false,
        target: Some(Target {
            user: user.into(),
            address: address.into(),
            port: 22,
            jump_host: None,
        }),
        reach: Reach::Reachable,
        connection: Connection::NotConnected,
        touch_key: None,
        scan: Scan::NotScanned,
    }
}

/// Behind a jump host, so nobody checks whether it can be reached.
pub fn behind(mut host: Host, jump_host: &str) -> Host {
    host.target.as_mut().unwrap().jump_host = Some(jump_host.into());
    host.reach = Reach::NotChecked;
    host
}

pub fn connected(mut host: Host, response_ms: u32, ports: Vec<ListeningPort>) -> Host {
    host.connection = Connection::Connected { response_ms };
    host.scan = Scan::done(NOW - 8, ports);
    host
}

pub fn port(port: u16, program: &str, address: &str) -> ListeningPort {
    ListeningPort {
        port,
        addresses: vec![address.into()],
        program: Some(program.into()),
        usually: None,
        system: false,
        not_reached: false,
    }
}

fn system(mut port: ListeningPort) -> ListeningPort {
    port.system = true;
    port
}

/// Another program has the port where ssh looks first.
pub fn not_reached(mut port: ListeningPort) -> ListeningPort {
    port.not_reached = true;
    port
}

fn tunnel(id: &str, host: &str, direction: Direction, local: u16, server: u16) -> Tunnel {
    Tunnel {
        id: id.into(),
        host_id: host.into(),
        direction,
        local_port: local,
        server_port: server,
        status: TunnelStatus::Open,
        answering: Answering::Yes,
        program: None,
        program_before: None,
        saved: false,
        auto_reconnect: true,
        start_at_login: false,
        needs_look: false,
    }
}

pub fn forward(id: &str, host: &str, local: u16, server: u16, program: &str) -> Tunnel {
    Tunnel {
        program: Some(program.into()),
        ..tunnel(id, host, Direction::Forward, local, server)
    }
}

pub fn expose(
    id: &str,
    host: &str,
    local: u16,
    server: u16,
    program: &str,
    who_can_connect: WhoCanConnect,
) -> Tunnel {
    let asked_for = if who_can_connect.maybe_anyone() {
        OpenTo::Anyone
    } else {
        OpenTo::ServerOnly
    };
    let direction = Direction::Expose {
        asked_for,
        who_can_connect,
    };
    Tunnel {
        program: Some(program.into()),
        ..tunnel(id, host, direction, local, server)
    }
}

pub fn saved(tunnel: Tunnel) -> Tunnel {
    Tunnel {
        saved: true,
        ..tunnel
    }
}

pub fn at_login(tunnel: Tunnel) -> Tunnel {
    Tunnel {
        start_at_login: true,
        ..saved(tunnel)
    }
}

pub fn no_answer(tunnel: Tunnel) -> Tunnel {
    Tunnel {
        answering: Answering::No,
        ..tunnel
    }
}

/// A tunnel that is not open: nobody can connect, and nothing is checked behind it.
pub fn shut(mut tunnel: Tunnel, status: TunnelStatus) -> Tunnel {
    if let Direction::Expose {
        who_can_connect, ..
    } = &mut tunnel.direction
    {
        *who_can_connect = WhoCanConnect::Nobody;
    }
    Tunnel {
        status,
        answering: Answering::NotChecked,
        ..tunnel
    }
}

pub fn closed(tunnel: Tunnel, reason: ClosedReason) -> Tunnel {
    shut(tunnel, TunnelStatus::Closed { reason })
}

pub fn refused(tunnel: Tunnel, reason: Refusal, ssh_text: &str) -> Tunnel {
    let ssh_text = app::proto::ForeignText::new(ssh_text);
    shut(tunnel, TunnelStatus::Refused { reason, ssh_text })
}

pub fn atlas_ports() -> Vec<ListeningPort> {
    let (any, own) = ("0.0.0.0", "127.0.0.1");
    vec![
        port(22, "sshd", any),
        port(80, "nginx", any),
        port(443, "nginx", any),
        port(3100, "grafana", own),
        port(4317, "otelcol", own),
        port(5432, "postgres", own),
        port(5672, "beam.smp", any),
        port(6379, "redis-server", own),
        port(8080, "java", any),
        port(8443, "caddy", any),
        port(9090, "prometheus", own),
        port(9100, "node_exporter", any),
        port(9200, "java", own),
        port(15672, "beam.smp", any),
    ]
}

pub fn pine_ports() -> Vec<ListeningPort> {
    vec![
        port(22, "sshd", "0.0.0.0"),
        port(5432, "postgres", "127.0.0.1"),
        port(9090, "prometheus", "127.0.0.1"),
        port(9093, "alertmanager", "127.0.0.1"),
    ]
}

pub fn local_ports() -> Vec<ListeningPort> {
    vec![
        port(3000, "node", "127.0.0.1"),
        port(4000, "python3", "127.0.0.1"),
        system(port(7000, "ControlCenter", "0.0.0.0")),
        port(8025, "mailpit", "127.0.0.1"),
        port(8080, "java", "0.0.0.0"),
        system(port(49152, "rapportd", "0.0.0.0")),
    ]
}

pub fn state(hosts: Vec<Host>, tunnels: Vec<Tunnel>) -> State {
    State {
        hosts,
        tunnels,
        local_scan: Scan::done(NOW - 8, local_ports()),
        settings: Settings {
            scan_every_seconds: 10,
            auto_reconnect: true,
        },
        warnings: vec![],
        hosts_file_problem: None,
        saved_file_problem: None,
        settings_file_problem: None,
    }
}

/// Nine hosts and two hidden ones, none of them connected.
pub fn demo_hosts() -> Vec<Host> {
    let mut hosts = vec![
        host(ATLAS, "atlas-staging", "deploy", "192.0.2.17"),
        host(PINE, "pine-metrics", "ops", "192.0.2.40"),
        host(BIRCH, "birch-web-1", "deploy", "198.51.100.11"),
        host("h4", "birch-web-2", "deploy", "198.51.100.12"),
        host(CEDAR, "cedar-build", "ci", "build.example.net"),
        host(EDGE, "edge-gate", "jump", "203.0.113.5"),
        behind(host("h7", "maple-db", "admin", "maple-db"), "edge-gate"),
        behind(
            host("h8", "maple-cache", "admin", "maple-cache"),
            "edge-gate",
        ),
        host(OLD_WIKI, "old-wiki", "root", "198.51.100.80"),
        host(CODE_FORGE, "code-forge", "git", "git.example.net"),
        // Its settings are not read.
        host("h11", "old-forge", "", ""),
    ];
    hosts[8].reach = Reach::Unreachable;
    hosts[9].hidden = true;
    hosts[10].hidden = true;
    hosts[10].target = None;
    hosts[10].reach = Reach::NotChecked;
    hosts
}

/// The main screen.
pub fn demo() -> State {
    let mut hosts = demo_hosts();
    hosts[0] = connected(hosts[0].clone(), 24, atlas_ports());
    hosts[1] = connected(hosts[1].clone(), 31, pine_ports());
    let mail = expose("t6", CEDAR, 8025, 8025, "mailpit", WhoCanConnect::Nobody);
    let mut state = state(
        hosts,
        vec![
            at_login(forward("t1", ATLAS, 5432, 5432, "postgres")),
            forward("t2", ATLAS, 6379, 6379, "redis-server"),
            expose("t3", ATLAS, 3000, 3000, "node", WhoCanConnect::ServerOnly),
            saved(forward("t4", PINE, 9090, 9090, "prometheus")),
            at_login(shut(
                forward("t5", BIRCH, 8443, 443, "nginx"),
                TunnelStatus::NotRunning,
            )),
            saved(shut(mail, TunnelStatus::NotRunning)),
        ],
    );
    state.tunnels[5].auto_reconnect = false;
    state
}

/// The main screen, but with these tunnels instead of the ones of atlas-staging.
pub fn atlas_with(tunnels: Vec<Tunnel>) -> State {
    let mut state = demo();
    state.tunnels.splice(..3, tunnels);
    state
}

pub trait StateExt {
    fn host(&mut self, id: &str) -> &mut Host;
    fn tunnel(&mut self, id: &str) -> &mut Tunnel;
    /// The connection is gone, and with it the port list and the open tunnels.
    fn drop_host(&mut self, id: &str, connection: Connection, status: TunnelStatus);
}

impl StateExt for State {
    fn host(&mut self, id: &str) -> &mut Host {
        let id = HostId::from(id);
        self.hosts.iter_mut().find(|host| host.id == id).unwrap()
    }

    fn tunnel(&mut self, id: &str) -> &mut Tunnel {
        let id = TunnelId::from(id);
        self.tunnels.iter_mut().find(|t| t.id == id).unwrap()
    }

    fn drop_host(&mut self, id: &str, connection: Connection, status: TunnelStatus) {
        let host = self.host(id);
        host.connection = connection;
        host.scan = Scan::NotScanned;
        for tunnel in &mut self.tunnels {
            if tunnel.host_id == id.into() && tunnel.status == TunnelStatus::Open {
                *tunnel = shut(tunnel.clone(), status.clone());
            }
        }
    }
}

/// 60 hosts, 200 ports on the first, its 12 tunnels and two more.
pub fn worst() -> State {
    const LONG: &str = "northwind-production-eu-central-1";
    const LONG_USER: &str = "svc-forwarding-readonly";
    const CHROME: &str = "Google Chrome Helper (Renderer)";
    const PAYMENTS: &str = "com.northwind.payments.reconciliation.Main";
    const V6: &str = "2001:db8:85a3::8a2e:370:7334";
    let programs = [
        "java",
        "node",
        "beam.smp",
        "nginx",
        "python3.12",
        "envoy",
        "kubelet",
        "containerd",
        "gunicorn: worker [payments-reconciliation]",
        "postgres",
    ];
    let replica = |id: &str, n: u8| {
        host(
            id,
            &format!("{LONG}-postgres-replica-0{n}"),
            LONG_USER,
            &format!("replica-0{n}.db.eu-central-1.northwind.example.com"),
        )
    };

    let server_ports = (0..200u16).map(|k| {
        let number = match k {
            0 => 22,
            1 => 80,
            2 => 443,
            3 => 5432,
            _ => 8000 + k * 211,
        };
        let program = match k {
            0 => "sshd",
            1 | 2 => "nginx",
            3 => "postgres",
            4 => PAYMENTS,
            _ => programs[usize::from(k) % 10],
        };
        let address = match k {
            _ if k % 7 == 5 => V6,
            _ if k % 2 == 1 => "127.0.0.1",
            _ => "0.0.0.0",
        };
        port(number, program, address)
    });
    let mut hosts = vec![
        connected(replica("h1", 2), 1204, server_ports.collect()),
        connected(
            host("h2", "atlas-staging", "deploy", "192.0.2.17"),
            24,
            atlas_ports(),
        ),
        connected(
            host("h3", "pine-metrics", "ops", "192.0.2.40"),
            31,
            pine_ports(),
        ),
        replica("h4", 3),
        behind(replica("h5", 4), &format!("{LONG}-bastion")),
        host("h6", "x", "a", "203.0.113.9"),
        host("h7", "nas", "home", "nas.example.net"),
    ];
    hosts[6].reach = Reach::Unreachable;
    let trees = ["fir", "oak", "elm", "ash", "yew", "larch", "rowan", "alder"];
    let roles = ["web", "api", "db", "cache", "queue", "cron", "logs"];
    let names = trees
        .iter()
        .flat_map(|tree| roles.iter().map(move |role| format!("{tree}-{role}")));
    for (i, name) in (1..).zip(names.take(60 - hosts.len())) {
        let id = format!("h{}", hosts.len() + 1);
        let mut host = host(&id, &name, "deploy", &format!("198.51.100.{}", i + 20));
        if i % 9 == 0 {
            host.reach = Reach::Unreachable;
        } else if i % 4 == 0 {
            host = behind(host, "edge-gate");
        }
        hosts.push(host);
    }

    let mut tunnels = vec![
        expose("t1", "h1", 49152, 49152, CHROME, WhoCanConnect::Anyone),
        forward("t2", "h1", 15432, 5432, "postgres"),
        forward("t3", "h1", 8844, 8844, PAYMENTS),
    ];
    for k in 5..14u16 {
        let (id, number) = (format!("t{}", k - 1), 8000 + k * 211);
        let tunnel = forward(&id, "h1", number, number, programs[usize::from(k) % 10]);
        tunnels.push(if k % 2 == 1 { saved(tunnel) } else { tunnel });
    }
    tunnels.push(forward("t13", "h2", 5432, 5432, "postgres"));
    let off = expose("t14", "h4", 8080, 8080, PAYMENTS, WhoCanConnect::Nobody);
    tunnels.push(at_login(shut(off, TunnelStatus::NotRunning)));

    let mut state = state(hosts, tunnels);
    state.local_scan = Scan::done(
        NOW - 8,
        vec![
            port(631, "cupsd", "127.0.0.1"),
            port(8080, PAYMENTS, V6),
            port(49152, CHROME, "127.0.0.1"),
        ],
    );
    state
}

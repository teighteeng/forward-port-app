//! Conversations: messages in the order they are sent.

use app::proto::action::{Action, OpenTo, ShownProgram};
use app::proto::askpass::{AskpassReply, AskpassRequest};
use app::proto::reply::Error;
use app::proto::state::*;
use app::proto::{
    Answer, ClientKind, ClientMessage, ClosingReason, DaemonMessage, Hello, PROTOCOL, Secret,
    State, Verdict, Welcome,
};

use super::Party::{Askpass, Daemon, MenuBar, Tui};
use super::messages::{BUILD, NEWER_BUILD, action, done, failed, passphrase, prompt, server_says};
use super::world::*;
use super::{Body, FAKE_ANSWERS, Fixture, Flow, Party, Step};

pub fn flow(messages: Vec<(Party, Party, Body)>) -> Body {
    let steps = messages
        .into_iter()
        .map(|(from, to, message)| Step::Message {
            from,
            to,
            message: Box::new(message),
        });
    Body::Flow(Flow::Flow {
        steps: steps.collect(),
    })
}

/// Writes a conversation down step by step.
#[derive(Default)]
struct Talk(Vec<Step>);

impl Talk {
    fn add(&mut self, from: Party, to: Party, message: Body) {
        let message = Box::new(message);
        self.0.push(Step::Message { from, to, message });
    }

    fn client(&mut self, from: Party, message: ClientMessage) {
        self.add(from, Daemon, Body::Client(message));
    }

    fn daemon(&mut self, to: Party, message: DaemonMessage) {
        self.add(Daemon, to, Body::Daemon(message));
    }

    fn state(&mut self, to: &[Party], state: &State) {
        for party in to {
            let mut state = state.clone();
            state.tunnels.iter_mut().for_each(Tunnel::update_needs_look);
            self.daemon(*party, DaemonMessage::State(state));
        }
    }

    fn disconnect(&mut self, from: Party, to: Party) {
        self.0.push(Step::Disconnect { from, to });
    }

    /// What every accepted client starts with. The state can also come before its action.
    fn join(&mut self, party: Party, client_id: &str, state: &State) {
        self.greet(party, BUILD, client_id, Verdict::Accepted);
        let environment = Action::ReportEnvironment {
            path: Some("/usr/local/bin:/usr/bin:/bin".into()),
            ssh_auth_sock: Some("/tmp/made-up-agent.sock".into()),
        };
        self.client(party, action("a0", environment));
        self.state(&[party], state);
        self.daemon(party, done("a0", None));
    }

    /// `hello` and its `welcome`.
    fn greet(&mut self, party: Party, build: u64, client_id: &str, verdict: Verdict) {
        let client = match party {
            MenuBar => ClientKind::MenuBar,
            _ => ClientKind::Tui,
        };
        self.client(
            party,
            ClientMessage::Hello(Hello {
                protocol: PROTOCOL,
                build,
                client,
                can_take_over: true,
            }),
        );
        self.welcome(party, client_id, verdict);
    }

    fn welcome(&mut self, party: Party, client_id: &str, verdict: Verdict) {
        // A daemon that nobody can replace and that speaks another protocol is a newer one.
        let (protocol, build) = match verdict {
            Verdict::UpdateNeeded => (PROTOCOL + 1, NEWER_BUILD),
            _ => (PROTOCOL, BUILD),
        };
        self.daemon(
            party,
            DaemonMessage::Welcome(Welcome {
                protocol,
                build,
                client_id: client_id.into(),
                verdict,
            }),
        );
    }

    /// ssh asks through the helper, and the daemon passes it on.
    fn ask(&mut self, text: &str) {
        self.add(
            Askpass,
            Daemon,
            Body::AskpassRequest(AskpassRequest::Askpass {
                token: Secret::new("made-up-token".into()),
                text: text.into(),
                kind: String::new(),
            }),
        );
    }

    fn answer(&mut self, party: Party, prompt_id: &str, typed: &str) {
        self.client(
            party,
            ClientMessage::Answer {
                prompt_id: prompt_id.into(),
                answer: Answer::Text {
                    text: Secret::new(typed.into()),
                },
            },
        );
        self.helper(AskpassReply::AskpassAnswer {
            answer: Secret::new(typed.into()),
        });
    }

    fn helper(&mut self, reply: AskpassReply) {
        self.add(Daemon, Askpass, Body::AskpassReply(reply));
    }

    fn fixture(
        self,
        name: &'static str,
        tui: &'static [&'static str],
        not_drawn: &'static str,
    ) -> Fixture {
        Fixture {
            name,
            tui,
            popover: &[],
            not_drawn,
            body: Body::Flow(Flow::Flow { steps: self.0 }),
        }
    }
}

/// Only atlas-staging, to keep the files short.
fn small() -> State {
    let mut state = state(demo_hosts().drain(..1).collect(), vec![]);
    state.local_scan = Scan::done(NOW - 8, vec![port(4000, "python3", "127.0.0.1")]);
    state
}

fn small_connected() -> State {
    let mut state = small();
    let ports = vec![port(5432, "postgres", "127.0.0.1")];
    let host = connected(state.host(ATLAS).clone(), 24, ports);
    *state.host(ATLAS) = host;
    state
}

fn small_with(connection: Connection) -> State {
    let mut state = small();
    state.host(ATLAS).connection = connection;
    state
}

fn connect(id: &str) -> ClientMessage {
    action(
        id,
        Action::Connect {
            host_id: ATLAS.into(),
        },
    )
}

pub fn all() -> Vec<Fixture> {
    vec![
        expose_asks_first(),
        wrong_password(),
        new_host_key_cancelled(),
        login_elsewhere(),
        update_needed(),
        handover(),
    ]
}

fn expose_asks_first() -> Fixture {
    let mut talk = Talk::default();
    let expose_to = |open_to, program| Action::Expose {
        host_id: ATLAS.into(),
        local_port: 4000,
        server_port: 4000,
        open_to,
        program,
    };
    let python = |id, who| expose(id, ATLAS, 4000, 4000, "python3", who);
    let show = |talk: &mut Talk, tunnels| {
        let mut state = small_connected();
        state.tunnels = tunnels;
        talk.state(&[Tui], &state);
    };

    talk.join(Tui, "c1", &small_connected());
    talk.client(Tui, action("a1", expose_to(OpenTo::ServerOnly, None)));
    let checking = shut(python("t1", WhoCanConnect::Nobody), TunnelStatus::Checking);
    show(&mut talk, vec![checking]);
    show(&mut talk, vec![]);
    talk.daemon(
        Tui,
        failed(
            "a1",
            Error::Closed {
                reason: ClosedReason::WouldOpenToAnyone,
                tunnel_id: None,
            },
            "",
        ),
    );
    // The user agrees, for the program in the question.
    let program = Some(ShownProgram {
        name: Some("python3".into()),
    });
    talk.client(Tui, action("a2", expose_to(OpenTo::Anyone, program)));
    let open = python("t2", WhoCanConnect::Anyone);
    show(&mut talk, vec![shut(open.clone(), TunnelStatus::Checking)]);
    show(&mut talk, vec![open]);
    talk.daemon(Tui, done("a2", Some("t2")));
    talk.fixture(
        "flow-expose-asks-first",
        &[
            "Expose: checking first, nothing open yet",
            "Asked for server only, the server would open it to anyone",
        ],
        "",
    )
}

fn wrong_password() -> Fixture {
    let mut talk = Talk::default();
    let question = "(deploy@192.0.2.17) Password: ";
    let logging_in = small_with(Connection::LoggingIn {
        client_id: "c1".into(),
        client: ClientKind::Tui,
    });

    talk.join(Tui, "c1", &small());
    talk.client(Tui, connect("a1"));
    talk.state(&[Tui], &small_with(Connection::Connecting));
    talk.ask(question);
    talk.state(&[Tui], &logging_in);
    let mut first = prompt("p1", "a1", server_says("Password:"));
    talk.daemon(Tui, DaemonMessage::Prompt(first.clone()));
    talk.answer(Tui, "p1", FAKE_ANSWERS[0]);
    talk.ask(question);
    first.id = "p2".into();
    first.wrong_answer = true;
    talk.daemon(Tui, DaemonMessage::Prompt(first));
    talk.answer(Tui, "p2", FAKE_ANSWERS[1]);
    let mut scanning = small_connected();
    scanning.host(ATLAS).scan = Scan::Scanning;
    talk.state(&[Tui], &scanning);
    talk.daemon(Tui, done("a1", None));
    talk.state(&[Tui], &small_connected());
    talk.fixture(
        "flow-login-wrong-password",
        &["Password, after a wrong try"],
        "",
    )
}

fn new_host_key_cancelled() -> Fixture {
    let mut talk = Talk::default();
    let fingerprint = "SHA256:q7VxN2mPzR4tYb8KcLw0HsJd5fGa1eUo9iXn3vTyMkE";
    let ask = |talk: &mut Talk, prompt_id, action_id| {
        talk.client(Tui, connect(action_id));
        talk.state(&[Tui], &small_with(Connection::Connecting));
        talk.ask(&format!(
            "The authenticity of host '192.0.2.17 (192.0.2.17)' can't be established.\n\
             ED25519 key fingerprint is {fingerprint}.\n\
             This key is not known by any other names.\n\
             Are you sure you want to continue connecting (yes/no/[fingerprint])? "
        ));
        let holder = Connection::LoggingIn {
            client_id: "c1".into(),
            client: ClientKind::Tui,
        };
        talk.state(&[Tui], &small_with(holder));
        let question = app::proto::prompt::Question::NewHostKey {
            address: "192.0.2.17".into(),
            key_type: "ED25519".into(),
            fingerprint: fingerprint.into(),
            known_hosts_file: "~/.ssh/known_hosts".into(),
        };
        let prompt = prompt(prompt_id, action_id, question);
        talk.daemon(Tui, DaemonMessage::Prompt(prompt));
    };
    let answer = |talk: &mut Talk, prompt_id: &str, answer| {
        let prompt_id = prompt_id.into();
        talk.client(Tui, ClientMessage::Answer { prompt_id, answer });
    };

    talk.join(Tui, "c1", &small());
    ask(&mut talk, "p1", "a1");
    answer(&mut talk, "p1", Answer::Cancel);
    talk.helper(AskpassReply::AskpassCancel);
    talk.state(&[Tui], &small());
    talk.daemon(
        Tui,
        failed("a1", Error::LoginCancelled { timed_out: None }, ""),
    );
    // The second time the user trusts it.
    ask(&mut talk, "p2", "a2");
    answer(&mut talk, "p2", Answer::TrustHostKey);
    talk.helper(AskpassReply::AskpassAnswer {
        answer: Secret::new("yes".into()),
    });
    talk.state(&[Tui], &small_connected());
    talk.daemon(Tui, done("a2", None));
    talk.fixture(
        "flow-login-new-host-key",
        &["First connection, confirm host key"],
        "",
    )
}

fn login_elsewhere() -> Fixture {
    let mut talk = Talk::default();
    let both = [MenuBar, Tui];

    talk.join(MenuBar, "c1", &small());
    talk.join(Tui, "c2", &small());
    talk.client(MenuBar, connect("a1"));
    talk.state(&both, &small_with(Connection::Connecting));
    talk.ask("Enter passphrase for key '/home/deploy/.ssh/id_ed25519': ");
    // Both get the same state. The id says whose login it is.
    let holder = Connection::LoggingIn {
        client_id: "c1".into(),
        client: ClientKind::MenuBar,
    };
    talk.state(&both, &small_with(holder));
    talk.daemon(
        MenuBar,
        DaemonMessage::Prompt(prompt("p1", "a1", passphrase())),
    );
    // The action ids of two clients have nothing to do with each other.
    talk.client(Tui, connect("a1"));
    talk.daemon(
        Tui,
        failed(
            "a1",
            Error::LoginElsewhere {
                client_id: "c1".into(),
                client: ClientKind::MenuBar,
            },
            "",
        ),
    );
    // The menu bar app quits with the question open, which cancels the login.
    talk.disconnect(MenuBar, Daemon);
    talk.helper(AskpassReply::AskpassCancel);
    talk.state(&[Tui], &small());
    talk.fixture(
        "flow-login-elsewhere",
        &["Login open in the menu bar app"],
        "",
    )
}

fn update_needed() -> Fixture {
    let mut talk = Talk::default();
    talk.greet(MenuBar, BUILD, "c1", Verdict::UpdateNeeded);
    talk.disconnect(Daemon, MenuBar);
    talk.fixture(
        "flow-update-needed",
        &[],
        "an older client and a newer daemon with another protocol",
    )
}

/// A newer terminal build arrives while the menu bar app has a login open.
fn handover() -> Fixture {
    let mut talk = Talk::default();
    talk.join(MenuBar, "c1", &small());
    talk.client(MenuBar, connect("a1"));
    talk.state(&[MenuBar], &small_with(Connection::Connecting));
    talk.ask("Enter passphrase for key '/home/deploy/.ssh/id_ed25519': ");
    let holder = Connection::LoggingIn {
        client_id: "c1".into(),
        client: ClientKind::MenuBar,
    };
    talk.state(&[MenuBar], &small_with(holder));
    talk.daemon(
        MenuBar,
        DaemonMessage::Prompt(prompt("p1", "a1", passphrase())),
    );
    talk.greet(Tui, NEWER_BUILD, "c2", Verdict::HandoverWaiting);
    talk.answer(MenuBar, "p1", FAKE_ANSWERS[0]);
    talk.state(&[MenuBar], &small_connected());
    talk.daemon(MenuBar, done("a1", None));
    talk.welcome(Tui, "c2", Verdict::HandingOver);
    let reason = ClosingReason::Handover;
    talk.daemon(MenuBar, DaemonMessage::Closing { reason });
    talk.disconnect(Daemon, MenuBar);
    talk.disconnect(Daemon, Tui);
    talk.fixture(
        "flow-handover",
        &[],
        "a newer build takes over once an open login has ended",
    )
}

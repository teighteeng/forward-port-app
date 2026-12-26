//! Random keys, questions, replies and sizes, thousands of them: no answer may go out that the
//! user did not mean. `cargo test --test it ra_random -- --ignored`, about 30 seconds.

use std::collections::BTreeMap;
use std::time::Duration;

use app::proto::prompt::Question;
use app::proto::reply::Error;
use app::proto::*;
use app::tui::app::{Command, Dialog, Effect};
use app::tui::keyboard;
use app::tui::view::{self, DialogLine, View};
use app::tui::words::Down;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{Screen, message};

fn prompt(name: &str) -> Prompt {
    match message(name) {
        DaemonMessage::Prompt(p) => p,
        o => panic!("{o:?}"),
    }
}

struct Dice(u64);
impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn roll(&mut self, n: u64) -> u64 {
        (self.next() >> 11) % n
    }
}

struct Typed {
    letter: char,
    on: Option<String>,
    since: Duration,
    at: u32,
}

/// Like `Program` in tui/mod.rs.
struct Sim {
    s: Screen,
    shown: View,
    /// The question on the screen, since when, and whether its fingerprint was ever in sight.
    visible: Option<(String, std::time::Instant, bool)>,
    typed: Vec<Typed>,
    /// Where the user took letters back.
    erased: Option<String>,
    pending: Vec<ActionId>,
    actions: u32,
    prompts: u32,
    keys: u32,
    counts: BTreeMap<&'static str, u32>,
    log: Vec<String>,
}

impl Sim {
    fn draw(&mut self) {
        self.shown = view::build(&self.s.app, self.s.size);
        let now = self.s.now;
        self.s.app.drawn(&self.shown, now);
        let dialog = self.shown.dialog.as_ref();
        self.visible = match (&self.s.app.dialog, dialog) {
            (Some(Dialog::Login(form)), Some(seen)) if !form.is_sent => {
                let id = form.prompt.id.0.clone();
                let finger = seen
                    .lines
                    .iter()
                    .any(|l| matches!(l, DialogLine::Strong(t) if t.starts_with("SHA256")));
                match self.visible.take() {
                    Some((old, since, f)) if old == id => Some((id, since, f || finger)),
                    _ => Some((id, now, finger)),
                }
            }
            _ => None,
        };
    }
    fn effects(&mut self, effects: Vec<Effect>, key: Option<KeyCode>) {
        let is_login = self.visible.is_some() && key.is_some();
        for e in effects {
            match e {
                Effect::Answer(id, answer) => {
                    let (seen, since, finger) = self
                        .visible
                        .clone()
                        .unwrap_or_else(|| panic!("an answer without a question {}", self.tail()));
                    assert_eq!(seen, id.0, "{}", self.tail());
                    let old = self.s.now - since;
                    match answer {
                        Answer::TrustHostKey => {
                            assert_eq!(key, Some(KeyCode::Char('y')));
                            assert!(old >= Duration::from_secs(1), "{old:?} {}", self.tail());
                            *self.counts.entry("trust").or_default() += 1;
                            assert!(
                                finger,
                                "trust without seeing the fingerprint {}",
                                self.tail()
                            );
                        }
                        Answer::Cancel => {
                            assert_eq!(key, Some(KeyCode::Esc));
                            *self.counts.entry("cancel").or_default() += 1;
                        }
                        Answer::Text { text } => {
                            assert_eq!(key, Some(KeyCode::Enter));
                            let mut last = 0;
                            for c in text.reveal().chars().filter(|c| *c >= '\u{4e00}') {
                                let t = self.typed.iter().find(|t| t.letter == c).unwrap();
                                assert_eq!(
                                    t.on.as_deref(),
                                    Some(id.0.as_str()),
                                    "{c} was for another {}",
                                    self.tail()
                                );
                                assert!(
                                    t.since >= Duration::from_millis(500),
                                    "too early {:?}",
                                    t.since
                                );
                                assert!(t.at > last);
                                last = t.at;
                            }
                            *self.counts.entry("text").or_default() += 1;
                            let all = self
                                .typed
                                .iter()
                                .filter(|t| t.on.as_deref() == Some(id.0.as_str()))
                                .count();
                            let sent = text.reveal().chars().filter(|c| *c >= '\u{4e00}').count();
                            if sent < all && sent > 0 && self.erased.as_ref() != Some(&id.0) {
                                let told = format!("{:?}", self.shown.dialog).contains('!');
                                assert!(told, "a part is missing, not told {}", self.tail());
                                *self.counts.entry("a part missing, told").or_default() += 1;
                            }
                        }
                    }
                }
                Effect::Send(action) => {
                    assert!(
                        !is_login,
                        "{action:?} from a key for a question {}",
                        self.tail()
                    );
                    if matches!(action, Action::Connect { .. }) {
                        self.actions += 1;
                        let id = ActionId(format!("a{}", self.actions));
                        self.s.app.sent(id.clone(), action);
                        self.pending.push(id);
                        *self.counts.entry("connect").or_default() += 1;
                    } else {
                        *self.counts.entry("other action").or_default() += 1;
                    }
                }
                Effect::Quit | Effect::Suspend | Effect::Connect | Effect::Copy(_) => {
                    assert!(!is_login, "{}", self.tail())
                }
            }
        }
    }
    fn tail(&self) -> String {
        self.log[self.log.len().saturating_sub(25)..].join("\n")
    }
    fn key(&mut self, code: KeyCode) {
        self.keys += 1;
        if code == KeyCode::Backspace {
            self.erased = self.visible.as_ref().map(|(id, ..)| id.clone());
        }
        if let KeyCode::Char(c) = code
            && c >= '\u{4e00}'
        {
            let (on, since) = match &self.visible {
                Some((id, since, _)) => (Some(id.clone()), self.s.now - *since),
                None => (None, Duration::ZERO),
            };
            self.typed.push(Typed {
                letter: c,
                on,
                since,
                at: self.keys,
            });
        }
        if let Some(command) =
            keyboard::command(&self.shown, KeyEvent::new(code, KeyModifiers::NONE))
        {
            if matches!(command, Command::Quit) {
                return;
            }
            let now = self.s.now;
            let effects = self.s.app.perform(command, now);
            self.effects(effects, Some(code));
            self.draw();
        }
        // Never somewhere else.
        let text = format!(
            "{:?}{:?}{:?}",
            self.s.app.dialog, self.s.app.host_filter, self.s.app.port_filter
        );
        for t in self.typed.iter().rev().take(5) {
            assert!(
                t.on.is_none() || !text.contains(t.letter),
                "{text} {}",
                self.tail()
            );
        }
    }
}

fn random(seed: u64) -> BTreeMap<&'static str, u32> {
    let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut s = Screen::of("state-login-in-terminal");
    s.app.client_id = Some(ClientId::from("c2"));
    let shown = s.view();
    let mut sim = Sim {
        s,
        shown,
        visible: None,
        typed: vec![],
        erased: None,
        pending: vec![],
        actions: 0,
        prompts: 0,
        keys: 0,
        counts: BTreeMap::new(),
        log: vec![format!("seed {seed}")],
    };
    let names = [
        "prompt-key-passphrase",
        "prompt-password",
        "prompt-code",
        "prompt-new-host-key",
        "prompt-proxy-command",
    ];
    let names: Vec<_> = names
        .into_iter()
        .filter(|n| crate::fixtures::dir().join(format!("{n}.json")).exists())
        .collect();
    for _ in 0..600 {
        // A batch: everything before the next drawing.
        for _ in 0..1 + d.roll(3) {
            let what = d.roll(100);
            sim.log.push(format!(
                "{what} visible {:?} at {:?}",
                sim.visible.as_ref().map(|v| &v.0),
                sim.keys
            ));
            match what {
                0..=9 => {
                    if sim.pending.is_empty() || (d.roll(3) == 0 && sim.pending.len() < 3) {
                        sim.actions += 1;
                        let id = ActionId(format!("a{}", sim.actions));
                        let host_id = HostId::from(format!("h{}", 1 + d.roll(3)).as_str());
                        sim.s.app.sent(id.clone(), Action::Connect { host_id });
                        sim.pending.push(id);
                    }
                    let action = sim.pending[d.roll(sim.pending.len() as u64) as usize].clone();
                    sim.prompts += 1;
                    let p = Prompt {
                        id: PromptId(format!("p{}", sim.prompts)),
                        action_id: action,
                        wrong_answer: d.roll(2) == 0,
                        ..prompt(names[d.roll(names.len() as u64) as usize])
                    };
                    sim.log.push(format!(
                        "  prompt {:?} of {:?} new key {}",
                        p.id,
                        p.action_id,
                        matches!(p.question, Question::NewHostKey { .. })
                    ));
                    sim.s.app.prompt(p);
                }
                10..=13 if !sim.pending.is_empty() => {
                    let at = d.roll(sim.pending.len() as u64) as usize;
                    let id = sim.pending.remove(at);
                    let outcome = match d.roll(3) {
                        0 => Outcome::Done {
                            host_id: None,
                            tunnel_id: None,
                        },
                        1 => Outcome::Failed {
                            error: Error::LoginCancelled {
                                timed_out: Some(true),
                            },
                            ssh_text: ForeignText::default(),
                        },
                        _ => Outcome::Failed {
                            error: Error::NotPossible,
                            ssh_text: ForeignText::default(),
                        },
                    };
                    let now = sim.s.now;
                    sim.s.app.reply(&id, outcome, now);
                }
                14 => {
                    sim.s.app.went_down(Down::Lost);
                    sim.pending.clear();
                }
                15..=16 => {
                    sim.s.app.connected(ClientId::from("c2"));
                    let e = sim
                        .s
                        .app
                        .new_state(super::fixture("state-login-in-terminal"));
                    sim.effects(e, None);
                }
                17..=18 => {
                    sim.s.app.stopped();
                    sim.visible = None;
                }
                19..=22 => {
                    sim.s.size =
                        [(80, 24), (40, 8), (60, 12), (30, 6), (120, 40)][d.roll(5) as usize]
                }
                23..=24 => {
                    let letters: String = (0..5)
                        .map(|i| char::from_u32(0x4e00 + sim.typed.len() as u32 + i).unwrap())
                        .collect();
                    let is = sim.shown.typing;
                    for c in letters.chars() {
                        sim.keys += 1;
                        let (on, since) = match &sim.visible {
                            Some((id, since, _)) => (Some(id.clone()), sim.s.now - *since),
                            None => (None, Duration::ZERO),
                        };
                        let at = sim.keys;
                        sim.typed.push(Typed {
                            letter: c,
                            on,
                            since,
                            at,
                        });
                    }
                    if is {
                        let now = sim.s.now;
                        sim.s.app.paste(&Secret::new(letters), now);
                        sim.draw();
                    }
                }
                _ => {
                    let code = match d.roll(24) {
                        0..=2 => KeyCode::Enter,
                        3 => KeyCode::Esc,
                        4 => KeyCode::Backspace,
                        5 => KeyCode::Tab,
                        6 => KeyCode::PageDown,
                        7 => KeyCode::PageUp,
                        8..=9 => KeyCode::Char('y'),
                        10 => {
                            KeyCode::Char(['/', 'a', 'd', 'x', 'r', 'c', 'n'][d.roll(7) as usize])
                        }
                        _ => {
                            KeyCode::Char(char::from_u32(0x4e00 + sim.typed.len() as u32).unwrap())
                        }
                    };
                    sim.log.push(format!("  key {code:?}"));
                    sim.key(code);
                    let pause = [30, 80, 150, 300, 520, 700, 1100][d.roll(7) as usize];
                    sim.s.wait(Duration::from_millis(pause));
                }
            }
        }
        sim.draw();
    }
    sim.counts
}

#[test]
#[ignore = "takes 30 seconds"]
fn ra_random() {
    let mut all: BTreeMap<&'static str, u32> = BTreeMap::new();
    let from: u64 = std::env::var("FROM").map_or(1, |f| f.parse().unwrap());
    for seed in from..from + 400 {
        for (k, n) in random(seed) {
            *all.entry(k).or_default() += n;
        }
    }
    println!("ok {all:?}");
}

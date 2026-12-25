//! The messages and their fixtures against the rules in `src/proto/mod.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use app::proto::action::{Action, CheckCause, OpenTo};
use app::proto::askpass::{AskpassReply, AskpassRequest};
use app::proto::frame::{MAX_LINE, to_line};
use app::proto::prompt::Question;
use app::proto::reply::{Error, Field, Outcome, ValueProblem};
use app::proto::state::*;
use app::proto::{Answer, ClientMessage, ClosingReason, DaemonMessage};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::fixtures::{self, Body, Flow, Party, Step};

const HOW_TO: &str = "run `cargo run --example write-fixtures` and look at the difference";

/// Every single message in the fixtures, with the name of its file.
fn messages() -> Vec<(&'static str, Body)> {
    let mut messages = Vec::new();
    for fixture in fixtures::all() {
        match fixture.body {
            Body::Flow(Flow::Flow { steps }) => {
                for step in steps {
                    if let Step::Message { from, to, message } = step {
                        let fits = match *message {
                            Body::Client(_) => from != Party::Askpass && to == Party::Daemon,
                            Body::Daemon(_) => from == Party::Daemon && to != Party::Askpass,
                            Body::AskpassRequest(_) => from == Party::Askpass,
                            Body::AskpassReply(_) => to == Party::Askpass,
                            Body::Newer(_) | Body::Flow(_) => false,
                        };
                        assert!(fits, "{}: a message with the wrong sides", fixture.name);
                        messages.push((fixture.name, *message));
                    }
                }
            }
            body => messages.push((fixture.name, body)),
        }
    }
    messages
}

/// Every object in a message with the key it sits at; a list hands its own key on.
fn walk(key: &str, value: &Value, visit: &mut impl FnMut(&str, &Value)) {
    visit(key, value);
    match value {
        Value::Object(fields) => fields.iter().for_each(|(k, v)| walk(k, v, visit)),
        Value::Array(items) => items.iter().for_each(|v| walk(key, v, visit)),
        _ => {}
    }
}

#[test]
fn the_folder_holds_exactly_the_fixtures() {
    let expected = fixtures::files();
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(fixtures::dir()).expect(HOW_TO) {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        found.insert(name, fs::read_to_string(&path).unwrap());
    }
    let names = |files: &BTreeMap<String, String>| files.keys().cloned().collect::<BTreeSet<_>>();
    let (expected_names, found_names) = (names(&expected), names(&found));
    let missing: Vec<_> = expected_names.difference(&found_names).collect();
    let extra: Vec<_> = found_names.difference(&expected_names).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:?}, extra {extra:?}: {HOW_TO}"
    );
    for (name, text) in &expected {
        assert!(&found[name] == text, "{name} is out of date: {HOW_TO}");
    }
}

#[test]
fn every_message_reads_back_the_same() {
    fn check<T: Serialize + DeserializeOwned + PartialEq>(name: &str, message: &T) {
        let line = to_line(message).unwrap();
        let read: T = serde_json::from_slice(&line).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(&read == message, "{name} reads back different");
    }
    for (name, body) in messages() {
        match body {
            Body::Client(message) => check(name, &message),
            Body::Daemon(message) => check(name, &message),
            Body::AskpassRequest(message) => check(name, &message),
            Body::AskpassReply(message) => check(name, &message),
            Body::Newer(_) | Body::Flow(_) => {}
        }
    }
}

#[test]
fn unknown_fields_are_ignored_everywhere() {
    fn add(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                fields.values_mut().for_each(add);
                fields.insert("from_the_future".into(), serde_json::json!({"type": "x"}));
            }
            Value::Array(items) => items.iter_mut().for_each(add),
            _ => {}
        }
    }
    fn check<T: Serialize + DeserializeOwned + PartialEq>(name: &str, message: &T) {
        let mut value = serde_json::to_value(message).unwrap();
        add(&mut value);
        let read: T = serde_json::from_value(value).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(&read == message, "{name}: an unknown field changed it");
    }
    for (name, body) in messages() {
        match body {
            Body::Client(message) => check(name, &message),
            Body::Daemon(message) => check(name, &message),
            Body::AskpassRequest(message) => check(name, &message),
            Body::AskpassReply(message) => check(name, &message),
            Body::Newer(_) | Body::Flow(_) => {}
        }
    }
}

#[test]
fn a_state_from_a_newer_daemon_shows_the_worst_case() {
    let all = messages();
    let (_, Body::Newer(value)) = all
        .iter()
        .find(|(name, _)| *name == "state-from-newer-daemon")
        .unwrap()
    else {
        panic!("not a message of the future");
    };
    let message: DaemonMessage = serde_json::from_value(value.clone()).unwrap();
    let DaemonMessage::State(state) = message else {
        panic!("not a state");
    };
    let Direction::Expose {
        who_can_connect, ..
    } = state.tunnels[0].direction
    else {
        panic!("not an expose");
    };
    assert_eq!(who_can_connect, WhoCanConnect::Anyone);
}

/// The names serde knows for an enum. Its error for a wrong one lists them all.
fn variants<T: DeserializeOwned>() -> BTreeSet<String> {
    // Plain codes are strings, the others are objects with a "type".
    let errors = [r#""?""#, r#"{"type":"?"}"#].map(|json| match serde_json::from_str::<T>(json) {
        Ok(_) => panic!("it takes unknown names, so list them by hand"),
        Err(e) => e.to_string(),
    });
    let list = errors
        .iter()
        .find_map(|e| e.strip_prefix("unknown variant `?`, expected "))
        .unwrap_or_else(|| panic!("no list in {errors:?}"));
    let names: BTreeSet<_> = list
        .split('`')
        .skip(1)
        .step_by(2)
        .map(String::from)
        .collect();
    assert!(!names.is_empty());
    names
}

/// The fixtures show every variant and code there is, so both sides test them all.
#[test]
fn every_variant_is_in_a_fixture() {
    fn known(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }
    let expected: Vec<(&str, Vec<BTreeSet<String>>)> = vec![
        (
            "message",
            vec![
                variants::<ClientMessage>(),
                variants::<DaemonMessage>(),
                variants::<AskpassRequest>(),
                variants::<AskpassReply>(),
            ],
        ),
        ("client", vec![known(&["tui", "menu_bar", "command"])]),
        (
            "verdict",
            vec![known(&[
                "accepted",
                "handing_over",
                "handover_waiting",
                "update_needed",
            ])],
        ),
        (
            "who_can_connect",
            vec![known(&["nobody", "server_only", "not_confirmed", "anyone"])],
        ),
        ("action", vec![variants::<Action>()]),
        ("asked_for", vec![variants::<OpenTo>()]),
        ("open_to", vec![variants::<OpenTo>()]),
        ("outcome", vec![variants::<Outcome>()]),
        ("error", vec![variants::<Error>()]),
        ("field", vec![variants::<Field>()]),
        (
            "problem",
            vec![variants::<ValueProblem>(), variants::<LoginShellProblem>()],
        ),
        (
            "reason",
            vec![
                variants::<ClosedReason>(),
                variants::<Refusal>(),
                variants::<ConnectFailure>(),
                variants::<ClosingReason>(),
            ],
        ),
        (
            "cause",
            vec![
                variants::<CannotTell>(),
                variants::<DropCause>(),
                variants::<CheckCause>(),
            ],
        ),
        ("used_by", vec![variants::<PortUser>()]),
        ("question", vec![variants::<Question>()]),
        ("answer", vec![variants::<Answer>()]),
        ("warnings", vec![variants::<Warning>()]),
        ("source", vec![variants::<HostSource>()]),
        ("reach", vec![variants::<Reach>()]),
        ("connection", vec![variants::<Connection>()]),
        ("scan", vec![variants::<Scan>()]),
        ("direction", vec![variants::<Direction>()]),
        ("status", vec![variants::<TunnelStatus>()]),
        ("answering", vec![variants::<Answering>()]),
    ];

    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, body) in messages() {
        if matches!(body, Body::Newer(_)) {
            continue;
        }
        // What the helper prints is free text at the key "answer".
        let free_text = matches!(body, Body::AskpassReply(_));
        walk(
            "message",
            &serde_json::to_value(&body).unwrap(),
            &mut |key, value| {
                let code = match value {
                    Value::Object(fields) => match fields.get("type") {
                        Some(Value::String(code)) => code,
                        _ => return,
                    },
                    Value::String(code) if !(free_text && key == "answer") => code,
                    _ => return,
                };
                let key = if key == "local_scan" { "scan" } else { key };
                if value.is_object() && !expected.iter().any(|(k, _)| *k == key) {
                    panic!("{name}: `{key}` holds a variant, add it to this test");
                }
                found
                    .entry(key.to_string())
                    .or_default()
                    .insert(code.clone());
            },
        );
    }
    for (key, names) in expected {
        let names: BTreeSet<String> = names.into_iter().flatten().collect();
        assert_eq!(found[key], names, "at `{key}`");
    }
}

/// What Swift reads without special cases.
#[test]
fn names_ids_and_times_have_one_form() {
    fn snake_case(name: &str) -> bool {
        name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    }
    for (name, body) in messages() {
        walk(
            "message",
            &serde_json::to_value(&body).unwrap(),
            &mut |key, value| {
                assert!(snake_case(key), "{name}: {key}");
                assert!(!value.is_null(), "{name}: {key} is null");
                if let Value::Object(fields) = value
                    && let Some(kind) = fields.get("type")
                {
                    assert!(snake_case(kind.as_str().unwrap()), "{name}: {kind}");
                }
                if key == "id" || key.ends_with("_id") {
                    assert!(value.is_string(), "{name}: {key} is {value}");
                }
                if key.ends_with("_at") || key.ends_with("_seconds") {
                    assert!(value.is_u64(), "{name}: {key} is {value}");
                }
                if let Value::Number(number) = value {
                    assert!(number.is_u64(), "{name}: {key} is {value}");
                }
            },
        );
    }
}

/// A typed answer is only ever on its way from the client to ssh.
#[test]
fn typed_answers_are_only_in_answers() {
    let mut seen = 0;
    for (name, body) in messages() {
        let text = serde_json::to_string(&body).unwrap();
        if !fixtures::FAKE_ANSWERS
            .iter()
            .any(|fake| text.contains(fake))
        {
            continue;
        }
        let debug = match &body {
            Body::Client(message @ ClientMessage::Answer { .. }) => format!("{message:?}"),
            Body::AskpassReply(message) => format!("{message:?}"),
            _ => panic!("{name}: a typed answer in {text}"),
        };
        assert!(debug.contains("hidden") && !debug.contains("not-a-real"));
        seen += 1;
    }
    assert!(seen >= 4);
}

/// The tunnel's facts are separate, but some mixes would be a lie.
#[test]
fn tunnels_make_sense() {
    for (name, body) in messages() {
        let Body::Daemon(DaemonMessage::State(state)) = body else {
            continue;
        };
        let host_ids: BTreeSet<_> = state.hosts.iter().map(|host| &host.id).collect();
        assert_eq!(host_ids.len(), state.hosts.len(), "{name}: a host id twice");
        let ids: BTreeSet<_> = state.tunnels.iter().map(|tunnel| &tunnel.id).collect();
        assert_eq!(ids.len(), state.tunnels.len(), "{name}: a tunnel id twice");
        for tunnel in &state.tunnels {
            let what = format!("{name}, {}", tunnel.id.0);
            assert!(host_ids.contains(&tunnel.host_id), "{what}: no such host");
            if let Direction::Expose {
                who_can_connect, ..
            } = tunnel.direction
            {
                let nobody = who_can_connect == WhoCanConnect::Nobody;
                match tunnel.status {
                    TunnelStatus::Open => assert!(!nobody, "{what}: open to nobody"),
                    TunnelStatus::Checking => {}
                    _ => assert!(nobody, "{what}: not open, but someone can connect"),
                }
            }
            let mut again = tunnel.clone();
            again.update_needs_look();
            assert_eq!(&again, tunnel, "{what}: needs_look is out of date");
        }
    }
}

#[test]
fn every_design_screen_has_a_fixture_or_a_reason() {
    let design = |file| {
        let path = fixtures::dir().join("../../docs/design-src").join(file);
        fs::read_to_string(path).unwrap()
    };
    let tui = design("tui.txt");
    let screens: BTreeSet<_> = tui.lines().filter_map(|l| l.strip_prefix("## ")).collect();
    let all = fixtures::all();
    let mut covered: BTreeSet<_> = all.iter().flat_map(|f| f.tui).copied().collect();
    for (title, _) in fixtures::NO_FIXTURE {
        assert!(covered.insert(title), "{title} has both");
    }
    let missing: Vec<_> = screens.difference(&covered).collect();
    let unknown: Vec<_> = covered.difference(&screens).collect();
    assert!(
        missing.is_empty() && unknown.is_empty(),
        "screens without a fixture {missing:?}, titles that do not exist {unknown:?}"
    );

    let popover = design("build.mjs");
    let without = fixtures::NO_FIXTURE_POPOVER.iter().map(|(title, _)| title);
    for title in all.iter().flat_map(|f| f.popover).chain(without) {
        assert!(popover.contains(&format!("'{title}'")), "no screen {title}");
    }
}

/// Prints the sizes with `cargo test worst_case -- --nocapture`.
#[test]
fn the_worst_case_is_far_below_the_longest_line() {
    let mut largest = 0;
    for (name, body) in messages() {
        let Body::Daemon(message @ DaemonMessage::State(_)) = body else {
            continue;
        };
        let bytes = to_line(&message).unwrap().len();
        if name == "state-worst" {
            let DaemonMessage::State(state) = &message else {
                unreachable!()
            };
            let Scan::Done { ports, .. } = &state.hosts[0].scan else {
                panic!("not scanned");
            };
            let host = &state.hosts[0].id;
            let tunnels = state.tunnels.iter().filter(|t| &t.host_id == host).count();
            assert_eq!((state.hosts.len(), ports.len(), tunnels), (60, 200, 12));
            println!("worst case: {bytes} bytes, the limit is {MAX_LINE}");
        }
        largest = largest.max(bytes);
    }
    assert!(largest < MAX_LINE / 50, "{largest} bytes");
}

/// Fields that came later: a build that does not know them, or does not send them, still fits.
#[test]
fn later_fields_are_optional() {
    use app::proto::Action;
    use app::proto::state::HostsFileProblem;
    let read = |text: &str| serde_json::from_str::<Action>(text).unwrap();
    let show = |shows_list| Action::ShowHost {
        host_id: None,
        shows_list,
    };
    assert_eq!(read(r#"{"type":"show_host"}"#), show(None));
    let hidden = r#"{"type":"show_host","shows_list":false}"#;
    assert_eq!(read(hidden), show(Some(false)));
    let old = serde_json::to_string(&show(None)).unwrap();
    assert_eq!(old, r#"{"type":"show_host"}"#);

    let problem = |text: &str| serde_json::from_str::<HostsFileProblem>(text).unwrap();
    assert_eq!(
        problem("\"needs_newer_build\""),
        HostsFileProblem::NeedsNewerBuild
    );
    assert_eq!(problem("\"of_the_future\""), HostsFileProblem::Damaged);

    let scan = |more: &str| {
        let text =
            format!(r#"{{"type":"done","scanned_at":1,"ports":[],"ports_left_out":0{more}}}"#);
        (serde_json::from_str::<Scan>(&text).unwrap(), text)
    };
    let (all, text) = scan("");
    assert_eq!(all, Scan::done(1, vec![]));
    assert_eq!(serde_json::to_string(&all).unwrap(), text);
    let (some, text) = scan(r#","may_miss_ports":true"#);
    assert_ne!(some, all);
    assert_eq!(serde_json::to_string(&some).unwrap(), text);
}

//! Every 80 column screen of `docs/design-src/tui.txt`, drawn from its fixture and compared cell
//! by cell. What may differ is written down here, each with the task that ends it.
//!
//! **Size.** Fewer keys work now than the design shows, so the key line can need a row less, and
//! the panes would get it. To compare like with like, the terminal is then made that much
//! smaller: the panes always have the size they have in the design.

use std::collections::BTreeMap;

use super::Screen;

/// Keys of the design that do not work yet, by what the key line says, and their tasks.
const KEYS_LATER: &[(&str, &str, u8)] = &[
    ("a", "auto reconnect", 13),
    ("h", "hide host", 13),
    (",", "settings", 13),
    ("t", "all tunnels", 13),
    ("s", "save", 13),
    ("s", "unsave", 13),
    ("e", "open to anyone", 13),
    ("c", "copy address", 13),
    ("o", "open in browser", 13),
    ("o", "open System Settings", 13),
    ("p", "pick server port", 13),
    // The tab of this machine is the only other list.
    ("1 2", "port lists", 13),
    ("?", "help", 14),
];

/// Screens that are not compared at all, and their tasks.
const LATER: &[(&str, u8)] = &[
    ("80x24, warning before opening to anyone", 13),
    ("80x24, choosing the server port", 13),
    ("80x24, all tunnels", 13),
    ("80x24, settings", 13),
    ("80x24, stop all and quit", 13),
    ("80x10, too short", 14),
    ("80x12, the lowest height", 14),
    ("80x24, help", 14),
    ("No scan tool: exposing always asks first", 13),
    (
        "Asked for server only, the server would open it to anyone",
        13,
    ),
    ("The scan cannot tell who could connect", 13),
    ("All tunnels, problems first", 13),
    ("All tunnels, problems first, NO_COLOR", 13),
    ("All tunnels, none yet", 13),
    ("80x24, 14 tunnels", 13),
    ("80x24, tunnels of one host", 13),
];

struct Case {
    title: &'static str,
    fixture: &'static str,
    keys: &'static str,
    /// The design shows the ports of this machine (task 13), or another message below the
    /// tunnels, so of the open host only its tunnels are compared.
    other_tab: bool,
    /// More differences: the task, what the design has, and what is there now.
    differences: &'static [(u8, &'static str, &'static str)],
}

const fn case(title: &'static str, fixture: &'static str, keys: &'static str) -> Case {
    Case {
        title,
        fixture,
        keys,
        other_tab: false,
        differences: &[],
    }
}

const fn top(title: &'static str, fixture: &'static str, keys: &'static str) -> Case {
    Case {
        other_tab: true,
        ..case(title, fixture, keys)
    }
}

const CASES: &[Case] = &[
    case("80x24, server ports", "state-main", "enter down*9"),
    top("80x24, this machine’s ports", "state-main", "enter"),
    case(
        "80x24, a forwarded port selected",
        "state-main",
        "enter down*6",
    ),
    case(
        "80x24, tunnels pane focused, saved tunnel",
        "state-main",
        "enter tab*2",
    ),
    case("80x24, hosts pane focused", "state-main", "enter tab"),
    case(
        "80x24, choosing the local port",
        "state-main",
        "enter down*4 p",
    ),
    case("80x24 with NO_COLOR", "state-main", "enter down*9"),
    case("80x24, light terminal", "state-main", "enter down*9"),
    top(
        "Hosts with a tunnel that needs a look",
        "state-open-to-anyone",
        "enter",
    ),
    case(
        "After sleep or a network change",
        "state-network-changed",
        "enter",
    ),
    case("Dropped, automatic reconnect off", "state-dropped", "enter"),
    case(
        "Needs login after a failed reconnect",
        "state-needs-login",
        "enter",
    ),
    case(
        "Key passphrase, only for ssh's own question",
        "state-login-in-terminal",
        "as-c2 down enter prompt-key-passphrase",
    ),
    case(
        "Password, after a wrong try",
        "state-login-in-terminal",
        "as-c2 down enter prompt-password-again",
    ),
    case(
        "2FA code",
        "state-login-in-terminal",
        "as-c2 down enter prompt-code",
    ),
    case(
        "A server that imitates the passphrase question",
        "state-login-in-terminal",
        "as-c2 down enter prompt-server-imitates",
    ),
    case(
        "First connection, confirm host key",
        "state-login-in-terminal",
        "as-c2 down enter prompt-new-host-key",
    ),
    case(
        "Host key changed, blocked",
        "state-host-key-changed",
        "down enter enter",
    ),
    case(
        "Host key changed, host on port 2222",
        "state-host-key-changed-port",
        "down*5 enter enter",
    ),
    case(
        "80x24, add host",
        "state-main",
        "a spruce-api! tab 203.0.113.24! tab*2 deploy! tab*3",
    ),
    case(
        "Login open in the menu bar app",
        "state-login-in-menu-bar",
        "down enter",
    ),
    case("macOS blocks the local network", "state-local-network", ""),
    case("No hosts", "state-no-hosts", ""),
    case("Host filter with no match", "state-main", "/ larch! enter"),
    case("Host unreachable", "state-unreachable", "down*8 enter"),
    case("Scanning", "state-scanning", "enter"),
    case(
        "No ports on the server",
        "state-no-server-ports",
        "down*2 enter",
    ),
    top(
        "No ports on this machine",
        "state-no-local-ports",
        "down*2 enter",
    ),
    case(
        "Port filter with no match",
        "state-main",
        "enter / mysql! enter",
    ),
    case(
        "Programs the login cannot see",
        "state-unknown-programs",
        "enter down*6",
    ),
    case("Host with no shell", "state-no-shell", "down*2 enter"),
    case(
        "Host with no scan tool",
        "state-no-scan-tool",
        "down*2 enter",
    ),
    case(
        "No scan tool: forward a port by number",
        "state-no-scan-tool",
        "down*2 enter p 5432!",
    ),
    case(
        "Local port used by another tunnel",
        "state-main",
        "down enter down*2 enter reply-local-port-taken-by-tunnel",
    ),
    case(
        "Local port used by a program",
        "state-main",
        "enter down*9 enter reply-local-port-taken",
    ),
    case(
        "Local port below 1024",
        "state-main",
        "enter down*2 enter reply-local-port-needs-admin",
    ),
    top(
        "Expose: checking first, nothing open yet",
        "state-expose-checking",
        "enter",
    ),
    top(
        "After a reconnect: stays closed until the user chooses",
        "state-expose-closed",
        "enter tab*2",
    ),
    top(
        "Rare: opened to anyone after all, closed at once",
        "state-expose-opened-to-anyone",
        "enter tab*2",
    ),
    top(
        "Asked for anyone, server kept it server only",
        "state-expose-kept-server-only",
        "enter",
    ),
    top(
        "Reverse forward refused: port in use, below 1024",
        "state-expose-refused",
        "enter tab*2",
    ),
    top(
        "Reverse forward refused: turned off on the server",
        "state-expose-server-said-no",
        "enter tab*2",
    ),
    top(
        "Opened anyway, not confirmed who can connect",
        "state-expose-not-confirmed",
        "enter",
    ),
    top(
        "Another program now uses the exposed port",
        "state-program-changed",
        "enter tab*2",
    ),
    case(
        "The program behind a tunnel stopped",
        "state-program-stopped",
        "enter tab*2",
    ),
    Case {
        differences: &[(13, "── 9 more, press t ", "───── 9 more below ")],
        ..case(
            "80x24, 60 hosts and 200 ports",
            "state-worst",
            "enter down*5",
        )
    },
    Case {
        // The design has nothing to pick on the tab of this machine.
        differences: &[(
            13,
            "None yet.                             ",
            "None yet. Pick a port and press enter.",
        )],
        ..top(
            "80x24, no tunnels, no local ports",
            "state-worst-empty",
            "enter",
        )
    },
    Case {
        differences: &[(13, "── 9 more, press t ", "───── 9 more below ")],
        ..top("80x24, a port open to anyone", "state-worst", "enter")
    },
    Case {
        // The fixture has only the tunnel of the first host. Not a task: the fixture's choice.
        differences: &[(0, "atlas-staging  1 tunnel ", "atlas-staging 0 tunnels ")],
        ..top(
            "80x24, long alias in a warning",
            "state-worst-closed",
            "enter",
        )
    },
];

fn design() -> BTreeMap<String, Vec<String>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/design-src/tui.txt");
    let text = std::fs::read_to_string(path).unwrap();
    let screens = text.split("## ").skip(1);
    screens
        .map(|screen| {
            let mut lines = screen.lines().map(str::to_string);
            let title = lines.next().unwrap();
            // The files ends without the last blanks, and an empty line follows each screen.
            let mut lines: Vec<_> = lines.collect();
            while lines.last().is_some_and(String::is_empty) {
                lines.pop();
            }
            (title, lines)
        })
        .collect()
}

fn is_80_columns(lines: &[String]) -> bool {
    lines.iter().map(|line| line.chars().count()).max() == Some(80)
}

/// The keys in the last lines of a screen, and how many lines they take.
fn keys_of(lines: &[String]) -> (Vec<String>, usize) {
    let frame = |line: &String| line.starts_with(['└', '┌', '│', '├']);
    let last = lines.iter().rposition(frame).unwrap() + 1;
    let keys = (lines[last..].iter().flat_map(|line| line.split("  ")))
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty());
    (keys.collect(), lines.len() - last)
}

/// Of the same width, so that the frame stays in place.
fn replace(line: &str, from: &str, to: &str) -> String {
    assert_eq!(from.chars().count(), to.chars().count());
    line.replace(from, to)
}

fn run_case(case: &Case, expected: &[String]) -> Vec<String> {
    let mut screen = Screen::of(case.fixture);
    for word in case.keys.split_whitespace() {
        if word.starts_with("reply-") {
            screen.refuse(word);
        } else if word.starts_with("prompt-") {
            screen.prompt(word);
        } else if let Some(client) = word.strip_prefix("as-") {
            screen.app.client_id = Some(client.into());
        } else {
            screen.keys(word);
        }
    }

    let (design_keys, design_rows) = keys_of(expected);
    let own_rows = screen.view().keys.len().max(1);
    assert!(
        own_rows <= design_rows,
        "{}: more keys than designed",
        case.title
    );
    screen.size = (80, (24 - design_rows + own_rows) as u16);
    let actual = screen.lines();
    let (own_keys, _) = keys_of(&actual);
    let panes = 24 - design_rows;
    let mut problems = Vec::new();

    let is_later = |key: &String| {
        let later = KEYS_LATER
            .iter()
            .map(|(key, label, _)| format!("{key} {label}"));
        later.collect::<Vec<_>>().contains(key)
    };
    let mut design_keys: Vec<_> = design_keys
        .into_iter()
        .filter(|key| !is_later(key))
        .collect();
    if case.other_tab {
        // They belong to a row of the other tab, which cannot be selected.
        let row_keys = [
            "x stop",
            "x cancel",
            "x keep closed",
            "enter expose, server only",
        ];
        if !case.keys.contains("tab") {
            design_keys.retain(|key| !row_keys.contains(&key.as_str()));
        }
        // These are there only when the list beside the design's one has rows.
        let list_keys = ["up/down move", "/ filter", "r rescan"];
        let is_other = |key: &String| list_keys.contains(&key.as_str());
        design_keys.retain(|key| !is_other(key));
        let own: Vec<_> = own_keys
            .iter()
            .filter(|key| !is_other(key))
            .cloned()
            .collect();
        if own != design_keys {
            problems.push(format!("keys: {own:?}, not {design_keys:?}"));
        }
    } else if case.title == "The program behind a tunnel stopped" {
        // The design has two key lines for a tunnel. This one also filters the ports; "tunnels
        // pane focused" does not, and that is what is built.
        design_keys.retain(|key| key != "/ filter" && key != "r rescan");
        assert_eq!(own_keys, design_keys);
    } else if own_keys != design_keys {
        problems.push(format!("keys: {own_keys:?}, not {design_keys:?}"));
    }

    // From here on the design shows the other list.
    let tabs = (expected.iter()).position(|line| line.contains(" 1 Server ports"));
    for (y, expected) in expected.iter().enumerate().take(panes) {
        let mut line = expected.clone();
        for (_, from, to) in case.differences {
            line = replace(&line, from, to);
        }
        // Task 13 brings the tab.
        if let Some(at) = line.find("   2 This machine ") {
            let tab: String = line[at..].chars().take_while(|c| *c != '│').collect();
            line = line.replace(&tab, &" ".repeat(tab.chars().count()));
        }
        let mut own = actual[y].clone();
        if case.other_tab && tabs.is_some_and(|tabs| y >= tabs) {
            // The pane with the hosts.
            line = line.chars().take(28).collect();
            own = own.chars().take(28).collect();
        }
        if line != own {
            problems.push(format!("{y:2} design {line}\n   now    {own}"));
        }
    }
    problems
}

#[test]
fn every_screen_is_like_the_design() {
    let design = design();
    let mut problems = Vec::new();
    for case in CASES {
        let expected = design.get(case.title);
        let expected = expected.unwrap_or_else(|| panic!("no screen {}", case.title));
        for problem in run_case(case, expected) {
            problems.push(format!("{}: {problem}", case.title));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn no_screen_is_forgotten() {
    let design = design();
    let compared = CASES.iter().map(|case| case.title);
    let mut known: Vec<_> = compared
        .chain(LATER.iter().map(|(title, _)| *title))
        .collect();
    known.sort_unstable();
    let wide = design.iter().filter(|(_, lines)| is_80_columns(lines));
    let mut titles: Vec<_> = wide.map(|(title, _)| title.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(known, titles);
}

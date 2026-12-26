//! Every screen of `docs/design-src/tui.txt`, drawn from its fixture in its size and compared cell
//! by cell. What may differ is written down here, each with its reason.
//!
//! **Size.** When the key line needs another number of rows than designed, the terminal is made
//! that much higher or lower: the panes always have the size they have in the design.

use std::collections::BTreeMap;

use super::Screen;

/// The help is made from the keys that work, so it has none of the list in the design, and it is
/// a dialog like the others. `screens.rs` has its pictures.
const HELP: &[&str] = &["80x24, help", "40x24, help"];

/// The design has two pictures of the same state, and only one of them can be built.
const CONTRADICTED: &[(&str, &str)] = &[(
    "80x24, no tunnels, no local ports",
    "No ports on this machine",
)];

struct Case {
    title: &'static str,
    fixture: &'static str,
    keys: &'static str,
    /// More keys than designed, because they are of use there.
    more_keys: &'static [&'static str],
    /// Designed keys that are not there.
    no_keys: &'static [&'static str],
    /// What the design has, and what is there now. Of the same width.
    differences: &'static [(&'static str, &'static str)],
    /// The rows that a longer text changes, from the first one, without the list of hosts.
    rows: (usize, &'static [&'static str]),
}

const fn case(title: &'static str, fixture: &'static str, keys: &'static str) -> Case {
    Case {
        title,
        fixture,
        keys,
        more_keys: &[],
        no_keys: &[],
        differences: &[],
        rows: (0, &[]),
    }
}

const CASES: &[Case] = &[
    case("80x24, server ports", "state-main", "enter down*9"),
    case("80x24, this machine’s ports", "state-main", "enter 2 down"),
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
    case(
        "Hosts with a tunnel that needs a look",
        "state-open-to-anyone",
        "enter 2",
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
    Case {
        // The first screen of many people, so it names the keys that all its rows have.
        more_keys: &["h hide host", ", settings", "t all tunnels"],
        ..case("macOS blocks the local network", "state-local-network", "")
    },
    case("No hosts", "state-no-hosts", ""),
    case("Host filter with no match", "state-main", "/ larch! enter"),
    case("Host unreachable", "state-unreachable", "down*8 enter"),
    case("Scanning", "state-scanning", "enter"),
    case(
        "No ports on the server",
        "state-no-server-ports",
        "down*2 enter",
    ),
    case(
        "No ports on this machine",
        "state-no-local-ports",
        "down*2 enter 2",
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
    case(
        "Expose: checking first, nothing open yet",
        "state-expose-checking",
        "enter 2",
    ),
    case(
        "After a reconnect: stays closed until the user chooses",
        "state-expose-closed",
        "enter 2 backtab",
    ),
    case(
        "Rare: opened to anyone after all, closed at once",
        "state-expose-opened-to-anyone",
        "enter 2 backtab",
    ),
    case(
        "Asked for anyone, server kept it server only",
        "state-expose-kept-server-only",
        "enter 2",
    ),
    case(
        "Reverse forward refused: port in use, below 1024",
        "state-expose-refused",
        "enter 2 backtab",
    ),
    case(
        "Reverse forward refused: turned off on the server",
        "state-expose-server-said-no",
        "enter 2 backtab",
    ),
    case(
        "Opened anyway, not confirmed who can connect",
        "state-expose-not-confirmed",
        "enter 2 down",
    ),
    case(
        "Another program now uses the exposed port",
        "state-program-changed",
        "enter 2 backtab",
    ),
    Case {
        // The design has two key lines for a tunnel. The other one is "tunnels pane focused".
        no_keys: &["/ filter", "r rescan"],
        ..case(
            "The program behind a tunnel stopped",
            "state-program-stopped",
            "enter tab*2",
        )
    },
    Case {
        ..case(
            "80x24, 60 hosts and 200 ports",
            "state-worst",
            "enter down*5",
        )
    },
    Case {
        ..case(
            "80x24, a port open to anyone",
            "state-worst",
            "enter 2 down*2",
        )
    },
    Case {
        // The fixture has only the tunnel of the first host. Not a task: the fixture's choice.
        differences: &[("atlas-staging  1 tunnel ", "atlas-staging 0 tunnels ")],
        ..case(
            "80x24, long alias in a warning",
            "state-worst-closed",
            "enter 2 down*2",
        )
    },
    Case {
        // It names the program, which the design does not.
        rows: (
            10,
            &[
                "││ able to connect to python3 on port 4000 on     ││",
                "││ this machine.                                  ││",
                "││                                                ││",
                "││ enter cancel  s server only  y open to anyone  ││",
                "│└────────────────────────────────────────────────┘│",
            ],
        ),
        ..case(
            "80x24, warning before opening to anyone",
            "state-main",
            "enter 2 down e",
        )
    },
    case(
        "80x24, choosing the server port",
        "state-main",
        "enter 2 down p",
    ),
    case("80x24, all tunnels", "state-main", "t"),
    Case {
        // The design has one blank less in this row, so its values do not end below each other.
        differences: &[(
            "              every 10 seconds        │",
            "               every 10 seconds       │",
        )],
        ..case("80x24, settings", "state-main", "enter down*9 ,")
    },
    case("80x24, stop all and quit", "state-main", "t Q"),
    Case {
        // It names the program, which the design does not.
        rows: (
            11,
            &[
                "││ there. It may be open to anyone. It leads to   ││",
                "││ python3 on port 4000 on this machine. Nothing  ││",
                "││ is open yet.                                   ││",
                "││                                                ││",
                "││ enter cancel  y open anyway                    ││",
                "│└────────────────────────────────────────────────┘│",
            ],
        ),
        ..case(
            "No scan tool: exposing always asks first",
            "state-no-scan-tool",
            "down*2 enter 2 down enter reply-cannot-tell-no-scan",
        )
    },
    Case {
        // It names the program, which the design does not.
        rows: (
            10,
            &[
                "││ It leads to python3 on port 4000 on this       ││",
                "││ machine. Nothing is open yet.                  ││",
                "││                                                ││",
                "││ enter cancel  y open to anyone                 ││",
                "│└────────────────────────────────────────────────┘│",
            ],
        ),
        ..case(
            "Asked for server only, the server would open it to anyone",
            "state-main",
            "enter 2 down enter reply-would-open-to-anyone",
        )
    },
    Case {
        // It names the program, which the design does not.
        rows: (
            11,
            &[
                "││ anyone. It leads to python3 on port 4000 on    ││",
                "││ this machine. Nothing is open yet.             ││",
                "││                                                ││",
                "││ enter cancel  y open anyway                    ││",
                "│└────────────────────────────────────────────────┘│",
            ],
        ),
        ..case(
            "The scan cannot tell who could connect",
            "state-main",
            "enter 2 down enter reply-cannot-tell",
        )
    },
    case("All tunnels, problems first", "state-problems", "t"),
    case(
        "All tunnels, problems first, NO_COLOR",
        "state-problems",
        "t",
    ),
    case("All tunnels, none yet", "state-no-tunnels", "t"),
    // In the fixture the tunnel to atlas-staging was not made first.
    case("80x24, 14 tunnels", "state-worst", "atlas-first t"),
    case(
        "80x24, tunnels of one host",
        "state-worst",
        "t f down enter",
    ),
    case("60x24, hosts", "state-main", ""),
    case("60x24, one host", "state-main", "enter down*9"),
    case("60x24, this machine’s ports", "state-main", "enter 2 down"),
    Case {
        // It names the program, which the design does not.
        rows: (
            10,
            &["││ connect to python3 on port 4000 on this machine.       ││"],
        ),
        ..case(
            "60x24, warning before opening to anyone",
            "state-main",
            "enter 2 down e",
        )
    },
    case("60x24, all tunnels", "state-main", "t"),
    case(
        "60x24, 200 ports, scrolled",
        "state-worst",
        "enter down*107 up*2",
    ),
    case("40x24, hosts", "state-main", ""),
    case("40x24, one host", "state-main", "enter down*5"),
    case("40x24, this machine’s ports", "state-main", "enter 2 down"),
    Case {
        // It names the program, which the design does not.
        rows: (
            9,
            &[
                "││ will be able to connect to python3 ││",
                "││ on port 4000 on this machine.      ││",
            ],
        ),
        ..case(
            "40x24, warning before opening to anyone",
            "state-main",
            "enter 2 down e",
        )
    },
    case(
        "40x24, all tunnels, one open to anyone",
        "state-problems",
        "t",
    ),
    case(
        "40x24, host key changed",
        "state-host-key-changed",
        "down enter enter",
    ),
    case("40x24, 200 ports", "state-worst", "enter down*5"),
    case("34x24, too narrow", "state-main", "enter"),
    case("80x10, too short", "state-main", "enter"),
    Case {
        // The fixture has a warning at another host too.
        differences: &[("  pine-metrics   1", " !pine-metrics   1")],
        ..case(
            "80x12, the lowest height",
            "state-open-to-anyone",
            "enter down*4",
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

/// The keys in the last lines of a screen, and how many lines they take.
fn keys_of(lines: &[String]) -> (Vec<String>, usize) {
    let frame = |line: &String| line.starts_with(['└', '┌', '│', '├']);
    // Without a frame there is one line of keys.
    let last = lines.iter().rposition(frame);
    let last = last.map_or(lines.len() - 1, |last| last + 1);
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
    // The lists scroll by the size they have when the keys come.
    let width = expected.iter().map(|line| line.chars().count()).max();
    let width = width.unwrap() as u16;
    screen.size = (width, expected.len() as u16);
    for word in case.keys.split_whitespace() {
        if word.starts_with("reply-") {
            screen.refuse(word);
        } else if word.starts_with("prompt-") {
            screen.prompt(word);
        } else if let Some(client) = word.strip_prefix("as-") {
            screen.app.client_id = Some(client.into());
        } else if word == "atlas-first" {
            (screen.app.state.as_mut().unwrap().tunnels).sort_by_key(|it| it.host_id.0 != "h2");
        } else {
            screen.keys(word);
        }
    }

    let (design_keys, design_rows) = keys_of(expected);
    let own_rows = screen.view().keys.len().max(1);
    screen.size.1 = (expected.len() - design_rows + own_rows) as u16;
    let actual = screen.lines();
    let (own_keys, _) = keys_of(&actual);
    let panes = expected.len() - design_rows;
    let mut problems = Vec::new();

    let mut design_keys = design_keys;
    design_keys.retain(|key| !case.no_keys.contains(&key.as_str()));
    let own: Vec<_> = (own_keys.iter())
        .filter(|key| !case.more_keys.contains(&key.as_str()))
        .collect();
    if own != design_keys.iter().collect::<Vec<_>>() {
        problems.push(format!("keys: {own_keys:?}, not {design_keys:?}"));
    }

    for (y, expected) in expected.iter().enumerate().take(panes) {
        let mut line = expected.clone();
        for (from, to) in case.differences {
            line = replace(&line, from, to);
        }
        let row = y
            .checked_sub(case.rows.0)
            .and_then(|row| case.rows.1.get(row));
        if let Some(row) = row {
            let start = usize::from(width) - row.chars().count();
            line = line.chars().take(start).chain(row.chars()).collect();
        }
        let own = &actual[y];
        if line != *own {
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
        .chain(HELP.iter().copied())
        .chain(CONTRADICTED.iter().map(|(title, _)| *title))
        .collect();
    known.sort_unstable();
    let titles: Vec<_> = design.keys().map(String::as_str).collect();
    assert_eq!(known, titles);
}

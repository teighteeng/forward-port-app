# Message fixtures

Written by `cargo run --example write-fixtures`, run in `cli/`, from the Rust types in
`cli/src/proto/` and the data in `cli/tests/it/fixtures/`. Do not edit them by hand: `cargo test`
fails on any difference.

- Every file is one JSON object with a "type". `state-*`, `reply-*`, `welcome-*` and
  `prompt-*` are lines the daemon sends (on the wire without the spaces).
- `flow-*` and `list-*` have the type `flow`: steps with `from` and `to`, in order. A flow is
  one conversation; a list only shows one of each message that no other file has.
- "Now" is 1798200000 in all of them, so `scanned_at` 1798199992 reads "8 s ago".
- `state-from-newer-daemon` has fields and a `who_can_connect` that do not exist. A client must
  read it, ignore the fields, and show that tunnel as open to anyone.

## Screens

A screen is listed at the data it needs. A dialog, form, filter or selection that is not sent
yet belongs to the client and is not in the data. Popover screens are named only where the TUI
has no twin.

| Fixture | Design screens |
|---|---|
| `state-main` | 80x24, server ports; 80x24, this machine’s ports; 80x24, warning before opening to anyone; 80x24, a forwarded port selected; 80x24, tunnels pane focused, saved tunnel; 80x24, hosts pane focused; 80x24, choosing the local port; 80x24, choosing the server port; 80x24, all tunnels; 80x24, settings; 80x24, stop all and quit; 80x24 with NO_COLOR; 80x24, light terminal; 60x24, hosts; 60x24, one host; 60x24, this machine’s ports; 60x24, warning before opening to anyone; 60x24, all tunnels; 40x24, hosts; 40x24, one host; 40x24, this machine’s ports; 40x24, warning before opening to anyone; Host filter with no match; Port filter with no match; Quit with tunnels running (popover) |
| `state-open-to-anyone` | Hosts with a tunnel that needs a look; 80x12, the lowest height; Quit with a port open to anyone (popover) |
| `state-problems` | All tunnels, problems first; All tunnels, problems first, NO_COLOR; 40x24, all tunnels, one open to anyone |
| `state-no-tunnels` | All tunnels, none yet |
| `state-no-hosts` | No hosts |
| `state-network-changed` | After sleep or a network change |
| `state-reconnecting` | Tunnels reconnecting (popover) |
| `state-hosts-dropped` | Hosts that dropped: needs login, disconnected (popover) |
| `state-local-network` | macOS blocks the local network |
| `state-login-shell-failed` | Not drawn: the login shell cannot be read |
| `state-saved-tunnels-need-newer-build` | Not drawn: saved tunnels need a newer build |
| `state-added-hosts-need-newer-build` | Not drawn: the list of added and hidden hosts needs a newer build |
| `state-saved-and-settings-damaged` | Not drawn: the saved tunnels and the settings could not be read |
| `state-no-local-ports` | No ports on this machine |
| `state-connecting` | Not drawn: starting a saved tunnel connects its host |
| `state-login-in-menu-bar` | Login open in the menu bar app; Waiting for a login window (popover) |
| `state-login-in-terminal` | Key passphrase, only for ssh's own question; Password, after a wrong try; 2FA code; A server that imitates the passphrase question; First connection, confirm host key; Login open in the terminal version (popover) |
| `state-needs-login` | Needs login after a failed reconnect |
| `state-dropped` | Dropped, automatic reconnect off |
| `state-unreachable` | Host unreachable |
| `state-host-key-changed` | Host key changed, blocked; 40x24, host key changed; Host key changed, not connected (popover) |
| `state-host-key-changed-port` | Host key changed, host on port 2222 |
| `state-host-key-changed-jump` | Not drawn: the host key of a jump host changed, so the host behind it is blocked |
| `state-touch-key` | Not drawn: ssh waits until somebody touches a security key |
| `state-scanning` | Scanning |
| `state-scan-failed` | Not drawn: the scan tool is there but fails |
| `state-same-port-twice` | Not drawn: two programs have the same port on different addresses, and ssh reaches only one |
| `state-forward-refused` | Not drawn: ssh failed for a reason that only its own text tells |
| `state-no-server-ports` | No ports on the server |
| `state-unknown-programs` | Programs the login cannot see |
| `state-no-shell` | Host with no shell |
| `state-no-scan-tool` | Host with no scan tool; No scan tool: forward a port by number; No scan tool: exposing always asks first |
| `state-scan-may-miss-ports` | Not drawn: the server has only `lsof`, which shows only the programs of the user |
| `state-host-added` | Not drawn: a host added by hand, which can be removed |
| `state-host-added-same-name` | Not drawn: a host added by hand, and the SSH config has another one with its name |
| `state-expose-checking` | Expose: checking first, nothing open yet |
| `state-expose-confirming` | Not drawn: the port is open and its first scan runs, so "Nothing is open yet" is wrong |
| `state-expose-closed` | After a reconnect: stays closed until the user chooses |
| `state-expose-opened-to-anyone` | Rare: opened to anyone after all, closed at once |
| `state-expose-kept-server-only` | Asked for anyone, server kept it server only |
| `state-expose-not-confirmed` | Opened anyway, not confirmed who can connect |
| `state-expose-refused` | Reverse forward refused: port in use, below 1024 |
| `state-expose-server-said-no` | Reverse forward refused: turned off on the server |
| `state-program-changed` | Another program now uses the exposed port |
| `state-program-stopped` | The program behind a tunnel stopped |
| `state-worst` | 80x24, 60 hosts and 200 ports; 60x24, 200 ports, scrolled; 80x24, a port open to anyone; 80x24, 14 tunnels; 40x24, 200 ports; 80x24, tunnels of one host |
| `state-worst-closed` | 80x24, long alias in a warning |
| `state-worst-empty` | 80x24, no tunnels, no local ports |
| `state-from-newer-daemon` | Not drawn: a client must not break on what it does not know |
| `prompt-key-passphrase` | Key passphrase, only for ssh's own question |
| `prompt-password-again` | Password, after a wrong try |
| `prompt-code` | 2FA code |
| `prompt-server-imitates` | A server that imitates the passphrase question |
| `prompt-new-host-key` | First connection, confirm host key |
| `prompt-jump-host-password` | Not drawn: ssh's own password question, asked for the jump host of maple-db |
| `prompt-proxy-command` | Not drawn: an ssh in the ProxyCommand of the host asks, for a server that nobody knows |
| `reply-would-open-to-anyone` | Asked for server only, the server would open it to anyone |
| `reply-cannot-tell` | The scan cannot tell who could connect |
| `reply-cannot-tell-no-scan` | No scan tool: exposing always asks first |
| `reply-local-port-taken-by-tunnel` | Local port used by another tunnel |
| `reply-local-port-taken` | Local port used by a program |
| `reply-local-port-needs-admin` | Local port below 1024 |
| `welcome-update-needed` | Not drawn: "Update needed" |
| `list-actions` | 80x24, add host; Add Host (popover) |
| `list-errors` | Not drawn: errors that need no window of their own, and why the daemon closes a connection |
| `flow-expose-asks-first` | Expose: checking first, nothing open yet; Asked for server only, the server would open it to anyone |
| `flow-login-wrong-password` | Password, after a wrong try |
| `flow-login-new-host-key` | First connection, confirm host key |
| `flow-login-elsewhere` | Login open in the menu bar app |
| `flow-update-needed` | Not drawn: an older client and a newer daemon with another protocol |
| `flow-handover` | Not drawn: a newer build takes over once an open login has ended |

## Screens without a fixture

| Screen | Why |
|---|---|
| 34x24, too narrow | only the size of the terminal |
| 80x10, too short | only the size of the terminal |
| 80x24, help | fixed text |
| 40x24, help | fixed text |
| Expose menu (popover) | a menu over `state-main` |
| Forward menu (popover) | a menu over `state-main` |
| Tunnel menu, saved tunnel (popover) | a menu over `state-main` |
| Host actions menu (popover) | a menu over `state-main` |
| Settings and quit menu (popover) | a menu over `state-main` |
| Tunnels, menu on a saved tunnel (popover) | a menu over `state-main` |
| No tunnels, long program names (popover) | `state-worst` has the names, `state-worst-empty` has no tunnels |
| Menu bar icon: idle, active, needs a look (popover) | follows from the tunnels and connections of any state |

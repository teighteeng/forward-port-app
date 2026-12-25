# Forward Port App

`fwd` forwards and exposes ports over SSH: a terminal screen, commands and a macOS menu
bar app on one shared background process. For the owner only, local git only.

`cli/` is the Rust program: the terminal screen, the commands, and also the background process
that the Mac app uses. `macos/` is the menu bar app, `fixtures/` holds sample messages that the
tests of both read, and `docs/` has the design and the plan.

**State:** `fwd` opens a terminal screen (80x24) that lists the hosts of your SSH config, connects with a key after you press enter, scans the server's ports, and opens and stops forwards. It reads files that the config includes and shows each host's user and address. The background process can add, remove and hide hosts (kept in `hosts.json` in its state folder, never in your SSH config); the Mac app has the windows for that, the terminal screen not yet. Logins that ask a question (password, passphrase, code, new host key) work through the Mac app's windows; the terminal screen still cancels them. `fwd expose <host> <port>` sends a port of this machine to the server and checks who can connect there; the terminal screen shows such ports but cannot start one yet, and the Mac app can start one, but this has never run on a Mac. Servers without `ss` are scanned with `netstat` or `lsof`. Not yet: settings, saved tunnels, narrow terminals. The Mac menu bar app has every screen but has never been compiled; try it with `macos/mac-check.sh --quick` (see [docs/mac-check/README.md](docs/mac-check/README.md)). The plan is in
[docs/structure-plan.md](docs/structure-plan.md).

## Run

```
cli/fwd --self-check
```

`cli/fwd` builds for this machine on first use and whenever the sources changed (a
checksum, because Drive sync keeps file times), then runs the program. It needs `cargo`.

## Test

```
cd cli && cargo test
```

The tests need `ssh`, `ssh-keygen` and `/usr/sbin/sshd`. They start their own `sshd` as a
normal user on `127.0.0.1`, with keys and config in a folder under `/tmp`, and never read
`~/.ssh`.

## Why this stack

- Rust: one program that starts at once and stays small while it runs in the background.
- Ratatui terminal screen: a list of tunnels that keeps changing.
- A native SwiftUI menu bar app beside it, so the popover looks like macOS.

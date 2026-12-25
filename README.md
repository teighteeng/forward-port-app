# Forward Port App

`fwd` forwards and exposes ports over SSH: a terminal screen, commands and a macOS menu
bar app on one shared background process. For the owner only, local git only.

**State:** project setup and the message format between the daemon and its screens. No tunnels yet. The plan is in
[docs/structure-plan.md](docs/structure-plan.md).

## Run

```
bin/fwd --self-check
```

`bin/fwd` builds for this machine on first use and whenever the sources changed (a
checksum, because Drive sync keeps file times), then runs the program. It needs `cargo`.

## Test

```
cargo test
```

The tests need `ssh`, `ssh-keygen` and `/usr/sbin/sshd`. They start their own `sshd` as a
normal user on `127.0.0.1`, with keys and config in a folder under `/tmp`, and never read
`~/.ssh`.

## Why this stack

- Rust: one program that starts at once and stays small while it runs in the background.
- Ratatui terminal screen: a list of tunnels that keeps changing.
- A native SwiftUI menu bar app beside it, so the popover looks like macOS.

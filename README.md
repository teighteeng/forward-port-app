# Forward Port App

`fwd` forwards and exposes ports over SSH: a terminal screen, commands and a macOS menu
bar app on one shared background process. Built for one person's own use; the app is not yet checked on a Mac.

`cli/` is the Rust program: the terminal screen, the commands, and also the background process
that the Mac app uses. `macos/` is the menu bar app, `fixtures/` holds sample messages that the
tests of both read, and `docs/` has the design and the plan.

**State:** `fwd` opens a terminal screen (from 40x12) that lists the hosts of your SSH config and those you add, connects, asks for a passphrase, password, code or a new host key, scans the server's ports, and opens and stops forwards. From this machine's ports it sends a port to the server, for the server only or for anyone, after a question that names the program behind it. Lost connections and their tunnels come back by themselves. Tunnels can be saved, and settings changed. The same works as commands with `--json`. The tests pass on Linux and, since 2026-12-26, on macOS 27.3. The Mac menu bar app has every screen and compiles on a Mac, but nobody has checked it running there; try it with `macos/mac-check.sh --quick` (see [docs/mac-check/README.md](docs/mac-check/README.md)), and see the list of what nobody has checked on a Mac at the end of [docs/review/final-review-2026-12-26.md](docs/review/final-review-2026-12-26.md). The plan is in
[docs/structure-plan.md](docs/structure-plan.md).

## Run

```
cli/fwd --self-check
```

`cli/fwd` builds for this machine on first use and whenever the sources changed (a
checksum, because Drive sync keeps file times), then runs the program. It needs `cargo`.

The Mac app: open `macos/ForwardPort.xcodeproj` in Xcode and press Run. It needs `cargo` too, and
uses your real SSH hosts. To sign with your own certificate, see `macos/Signing.xcconfig`. To
install the app in `~/Applications`, run `macos/fwd-install-app`.

## Test

```
cd cli && cargo test --no-fail-fast
```

The tests need `ssh`, `ssh-keygen` and `/usr/sbin/sshd`. They start their own `sshd` as a
normal user on `127.0.0.1`, with keys and config in a folder under `/tmp`, and never read
`~/.ssh`.

## Why this stack

- Rust: one program that starts at once and stays small while it runs in the background.
- Ratatui terminal screen: a list of tunnels that keeps changing.
- A native SwiftUI menu bar app beside it, so the popover looks like macOS.

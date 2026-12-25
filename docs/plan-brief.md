# Forward Port App: planning brief (phase 2)

Planning only. No app code, no installs, no `git init` in this phase. Output is one file: `docs/structure-plan.md`.

## Read first

- `docs/design-brief.md`, `docs/design-notes.md`, `docs/design-src/tui.txt`: what the product does and how it looks.
- The owner's skill `~/.claude/skills/t18g-service-builder/SKILL.md` and its references `machines.md`, `layout.md`, `rust.md`, `screens.md`. It sets the defaults for a new tool: Rust, Ratatui, state in `~/.local/state/<tool>/`, a `bin/` wrapper that builds per machine, a set folder layout. Follow the layout, or say why not. Do not run a language contest.

## What to decide

Two choices are open; compare options for these only:

1. The menu bar shell: native SwiftUI, or Tauri.
2. Daemon or no daemon.

Starting lean, to confirm or reject: one Rust binary with several roles (TUI, daemon, askpass helper, `--json` output) plus one Swift menu bar app that talks to the daemon. Since an old daemon can keep running after an update, the protocol needs a version check.

If there is a daemon, decide its life:

- Who starts it, when it exits, how one instance is guaranteed.
- What menu bar Quit does: keep tunnels or stop them (the design asks first when tunnels are active).
- Crash recovery: an ssh master outlives the process that started it, so after a crash a port open to anyone can stay open with no app showing it. On start the daemon must adopt or close what it finds.
- Environment: a daemon started by launchd may not get the terminal's `PATH` or `SSH_AUTH_SOCK`, so Homebrew ProxyCommand tools and custom key agents can fail depending on which client started it. Confirm this and say how it is handled.
- Login prompts: which client gets the prompt when both are open. With none open, reconnect without prompting and show "needs login". Never log or store what the user types.

## What the document contains

Keep it short. Put the directory tree at the top; it is what the owner asked for.

1. Questions for the owner (only what blocks or changes the plan).
2. Directory tree, one line per folder.
3. The two decisions above, with the reason in a few lines each.
4. Boundaries: what lives in the Rust binary's roles, what lives in the Swift app, and the protocol between them at heading level.
5. Where state, saved tunnels and control sockets live on disk.
6. Test strategy: what is tested on this Linux machine against a throwaway sshd, what needs the Mac.
7. Build and distribution. Depends on whether the app is only for the owner (then: built on the owner's MacBook, no notarization, no paid Apple developer account in version 1) or for others (notarized direct download, no App Sandbox). Plan for owner-only first and note what changes otherwise. Include the macOS Local Network permission.
8. Ordered implementation tasks, each sized for one tab, with a suggested model and effort. Order: first one thin path on Linux (daemon, one host, scan, one forward, TUI), then the rest of the Rust side, then the Mac app.

## Constraints

- This machine is Linux (WSL2). The owner also has an Apple Silicon MacBook (16 GB) and works on both. The TUI runs on macOS and Linux. The menu bar app cannot be built here.
- The project folder is synced by Google Drive, which drops folders named `build`, `dist`, `out`, `tmp`, `vendor` and `target`. No source folder may use those names. Swift's `.build` is not dropped and would sync, so keep that output under `target/` or outside the tree.
- The skill checks screens at 40 columns; the design stops at 60. Say what the TUI does below 60.
- Verify claims about macOS and OpenSSH against docs or a local throwaway test, not memory. Mark what is unverified. Never touch the owner's real `~/.ssh/config` or real hosts.

## Findings already tested (OpenSSH 10.2 on Linux, throwaway server; repeat on the Mac)

Build these into the plan:

- Tunnels can be added and removed one by one on a shared connection (`-O forward`, `-O cancel`), both directions, without touching the others.
- The user's config leaks in: a `LocalForward` in it opens by itself on the shared connection. `ClearAllForwardings=yes` on the master prevents that.
- Run the `-O` commands with `-F /dev/null` and the socket path. If they read the user's config they open its `LocalForward` too; if they also carry `ClearAllForwardings` they exit 0 and do nothing.
- A host with `RemoteCommand` in its config breaks the scan command; `-o RemoteCommand=none` fixes it.
- `ssh -G` runs `Match exec` commands from the config, so it must not be called for every host on every open. It also cannot list hosts: a small reader for `Host` and `Include` names is needed.
- The control socket path has a length limit (88 characters worked, 92 failed; macOS allows slightly less, from memory). Use a short folder and a short hash.
- Local port taken: ssh says only "Port forwarding failed", so the app must check the port itself to explain why.
- Reverse forward to a server port another program holds on IPv4 only: ssh exits 0 and listens on IPv6 only. The scan must check both addresses and must not mistake the other program's listener for ours.
- `GatewayPorts` on the server can silently widen or narrow a reverse forward. The app shows what the scan finds, never what was requested.
- Askpass: the first-connection question arrives as plain text with no type marker, so prompt types are told apart by their text. A changed host key never reaches askpass: ssh exits 255 and the reason is only in stderr.

## Reporting

When done, message the session "Forward Port App" with the path and the questions for the owner, then stop.

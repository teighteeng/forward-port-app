# Forward Port App: design brief (phase 1)

Design only. No app code in this phase. Stack is decided in phase 2.

## Product

A tool that forwards ports over SSH, in two shells that share one list of tunnels:

1. A macOS menu bar app (icon in the top bar, click opens a popover).
2. A fully interactive TUI for the terminal, with the same features.

What the user does:

- See the machines they can reach, read from `~/.ssh/config`. Pick one.
- Auto scan: see which ports the remote machine has listening, and forward any of them to this machine with one action (like `ssh -L`).
- Two way: take a port listening on this machine and expose it on the remote server (like `ssh -R`).
- See active tunnels, their state, stop them, save them.

## Decisions already made

- Hosts come from `~/.ssh/config` (wildcard `Host` entries skipped). Manual add is a secondary path.
- The remote scan runs over the user's normal SSH login. Nothing is installed on the remote.
- Tunnels use the system `ssh`, with one shared connection per host that carries the scan and all its tunnels. Show status at two levels: host connection, and each tunnel.
- The app does not log in to every host when the popover opens. Only the selected host and hosts with active tunnels are scanned. Other hosts get a plain reachability check; hosts behind a jump host show "not checked".
- Local forwards listen on 127.0.0.1 only.
- Reverse forwards: default is "only on the server itself". "Anyone who can reach the server" is a deliberate choice with a warning, and the app always shows what the server really did, never what was requested (see the reverse forward states in Round 2).
- Tunnel ownership: the menu bar app and the TUI show one shared list. Closing the TUI leaves tunnels running. Quitting the menu bar app with tunnels active asks first.
- The TUI may also run on Linux, so TUI copy says "this machine", not "this Mac".

## Deliverable

One Claude Design artifact (Design type from the claude-artifacts server), built in two rounds.

### Round 1 (stop and report after this)

- Menu bar popover: host list.
- Popover: one host detail, with scanned remote ports, local ports for reverse forwarding, active tunnels.
- The matching main TUI screen.

### Round 2 (only after the orchestrator says go)

States:

- Scanning, empty (no hosts, no ports), host unreachable.
- Auth, as four separate cases, each in its own window because a popover closes on outside click and has no terminal: key passphrase; password or 2FA code; first connection (confirm host key); host key changed (blocking warning, no one-click accept).
- Local port already taken or below 1024: edit the local port, with a free one suggested.
- Tunnel dropped and reconnecting; after sleep or a network change.
- Reverse forward, what the server really did. The server can silently ignore what was asked (its `GatewayPorts` setting decides), so the app reads the real listening address from the scan after the tunnel starts and shows that, never what was requested:
  - Asked for server only, but the server opened it to anyone: warning, with stopping the tunnel at once as the suggested action.
  - Asked for anyone, but the server kept it server only: the tunnel works; say why.
  - Really refused: forwarding disabled, server port in use, or below 1024 without root.
  - Not confirmed yet, or the scan cannot tell: say "checking" or "not confirmed", never "server only".
- A tunnel whose program has stopped: the port still listens but nothing answers.
- No ports found; filter with no match.
- Scan result without a process name (a non-root login cannot see other users' processes).
- Host with no usable shell or no scan tool (Git hosts), with a way to hide it.
- Local Network permission denied (macOS).

Screens and parts:

- Saved tunnels (start at login, auto reconnect).
- Copy address, open in browser.
- Menu bar icon states: idle, active, problem.
- Settings: auto scan interval, start at login, auto reconnect.
- Quit confirmation with tunnels active.
- Choosing the port: the popover's Forward button gets the same arrow menu as Expose, to pick another local port. Reverse forwards get the same for the server port, in both shells.
- One "Tunnels" screen with active and saved tunnels across all hosts (no separate saved-tunnels screen). "Show All 12" on a host opens it filtered to that host. Tunnels open to anyone or broken sort first. A host row is marked when one of its tunnels is open to anyone or has a problem.
- Contents of the "..." and gear menus: Disconnect, Hide Host, Settings, Quit.
- Save a tunnel: button in the popover, key in the TUI.
- TUI keys: show `x stop` only when the selection has a tunnel; drop enter, e and x when the list is empty; show the up/down keys in the footer.
- TUI focus without colour: mark the focused pane's title with a character.
- TUI at 60 columns: also draw the This machine tab and the "anyone" warning.
- TUI below 60 columns, down to 40: decide what it does (a still narrower layout, or a plain "terminal too narrow" screen) and draw it.
- Everything in this list and in the states above is drawn in the TUI as well as the popover.

Defaults for the Round 1 open questions (the owner may still change 3 and 4):

1. Process name not visible: show "unknown", never a guess. For a short list of well-known ports add a hint about the port ("5432 is usually postgres"); in the TUI it goes in the detail line.
2. The app's own tunnel listeners stay out of the local ports list. When a port clashes with one, name it ("used by the tunnel to atlas-staging"). Ports opened on the server by reverse tunnels stay out of the server ports list in the same way, but the scan still reads them: that is how the app learns whether one is server only or open to anyone.
3. System ports: on the Mac, hide known macOS programs by program name behind "Show 2 system ports"; on the server, list everything. The filter also searches hidden ones.
4. One list across hosts: yes, as the Tunnels screen above.
5. More than three tunnels: opens the Tunnels screen, not in place.
6. Host list says "Reachable"; milliseconds only in the host header.

## Design rules

- Popover: macOS conventions win. System font, standard controls, light and dark. Nothing a native menu bar popover cannot do.
- TUI: drawn on a real character grid, at 80x24 and at about 60 columns, with the 16 terminal colours. Keyboard only, keys shown on screen, no meaning carried by colour alone, readable with `NO_COLOR`.
- Text and background contrast meets accessibility levels.
- Use made-up host names, users and IPs. Never read or copy the real `~/.ssh/config`.
- Worst-case data to check before calling a screen done: 60 hosts, 200 ports on one host, very long aliases, the same port forwarded from two hosts, long process names, empty lists.
- One direction, not several options, unless asked.

## Reporting

- After each round, write the artifact link, what was built, and open questions to `docs/design-notes.md`, then message the session "Forward Port App".
- Do not share the artifact or change who can see it.

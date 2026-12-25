# Forward Port App: design notes

Design canvas: [Forward Port App](https://claude.ai/artifact/WTo5qjZH9Ykp8QXyUnWzMW) (private to the owner, not shared). Current version `1798196110-0af6`, Round 3.

## Round 3, fixes after the review (2026-12-25)

161 artboards on the same six pages. `docs/structure-plan.md` decides the behaviour; this round makes the design match it. Everything below is drawn in the popover or its windows, and in the TUI, unless it says otherwise.

### Matching the plan

- **Exposing checks first.** While it checks, the tunnel says "Not open yet" and "Nothing is open yet". If the server would open the port to anyone, or the scan cannot tell, the app asks before opening. Cancel is the default (`enter` in the TUI).
- **After a reconnect** the same result keeps the tunnel "Closed", with "Open to Anyone" (or "Open Anyway" when the scan cannot tell) and "Keep Closed" as the default.
- **Opened to anyone after all** (rare): the app closes it at once, says it was open for a moment, and offers "Open to Anyone".
- **"Not confirmed"** now appears only after the user chose "Open Anyway". It counts as open to anyone.
- **Quit window:** "Stop Tunnels and Quit" (default), "Keep Running", "Cancel". A second version names the port that is open to anyone.
- **Needs login** has its own heading in the host list and a Log In button. "Waiting for login" means a window is open here. "Logging in from the terminal" or "from the menu bar" means it is open in the other one.
- **Passphrase:** the keychain option is gone. Nothing typed is saved.
- **Start at login** is gone from the TUI: key, settings and the line under the list.
- **Terminal height:** under 12 rows, "Terminal too short". At 12 rows the tunnels shrink to one line that still shows "! 1 open to anyone".
- **Local Network** now says macOS "may be" blocking it, because no API reports a denial.

### Misleading or unsafe

- **Two facts per reverse tunnel.** Who can connect shows on the server side, "No answer" on the side of the program that stopped. At 40 to 59 columns, with one State column, "! anyone" always wins.
- **Another program on the exposed port.** Server only: the tunnel keeps running and the change is shown. Open to anyone: the app closes the port and asks again.
- **Login windows.** The passphrase window is only for ssh's own question that names a key file. Every other question has the same title, "Log in to ...", the server's text under "The server says", and a warning never to answer with a key's passphrase. One artboard shows a server that imitates the passphrase question.
- **Changed host key:** a second example uses `ssh-keygen -R "[203.0.113.5]:2222"`. The quotes are needed, because zsh reads the brackets as a pattern.
- **Port in use:** "by another program" when the name is not visible.
- **"retrying"** replaces "waiting" for a reconnecting tunnel in narrow lists.
- **Dropped hosts** moved out of "Connected", to "Needs login", "Disconnected" or "Reconnecting".

### Newly drawn

- **Forward a port by number**, for a server with no scan tool. In the popover it is on the Server Ports tab itself; in the TUI, `p`. Exposing on such a host always asks first.
- **Add Host:** its own window, because a popover closes on an outside click. The list heading is now "Other hosts", since some no longer come from `~/.ssh/config`.
- **TUI help** at 80 and 40 columns.

### For the build to confirm

1. When another program takes a port that is open to anyone, the design closes the port until the user answers. The review said "ask again"; closing it meanwhile is my choice.
2. "Keep Closed" ends the tunnel: a saved one becomes "not running", an unsaved one leaves the list.
3. The passphrase window depends on telling ssh's own question from the server's text. The design assumes the app can do that reliably; if it is ever unsure, it should use "The server says".

### Not drawn

- "Update needed" (an older app with a newer daemon), the warning when the login shell cannot be read, and the message that saved tunnels need a newer build. The plan has them; they were not in this round's list.
- 13 to 23 rows, and dialogs taller than the terminal. The changed host key dialog needs about 17 rows at 80 columns, so it must scroll below that.
- Removing a host that was added by hand.

### Checks

- Every artboard that changed was rendered from the local files in headless Edge and looked at, the last fixes included. Not seen inside the canvas itself, or on a Mac.
- The generator's own checks pass (contrast, links, ids, tunnels against port lists, terminal grid).

## Round 2 (2026-12-25)

Kept as a record. Where it differs from Round 3, Round 3 wins.

### What was built

132 artboards on six pages. Popover and window states are drawn light and dark side by side.

| Page | Artboards |
| --- | --- |
| Menu bar popover | Host list, one host, the Tunnels screen across hosts, and the menus: Forward arrow, Expose arrow, tunnel arrow, "..." and gear. Picking a local or server port. Linked for Play. |
| Popover states | Scanning, no hosts, no ports, no match, unreachable, reconnecting, disconnected, network changed, login waiting, host blocked, port taken (by a program, by a tunnel), port below 1024, the reverse forward results, program stopped, unknown program, no shell, no scan tool, Local Network denied. |
| Windows and icons | Key passphrase, password, 2FA code, first connection, host key changed, settings, quit, menu bar icon states. |
| TUI | 80, 60 and 40 columns, the "too narrow" screen, `NO_COLOR`, light terminal, tunnels, port picking, settings, quit. |
| TUI states | The same states and login cases as the popover. |
| Worst-case data | Round 1 cases, plus the Tunnels screen, one host's 12 tunnels, a long alias inside a warning, and 40 columns. |

### Design decisions

- **Terminal width.** 80 and up: two panes. 60 to 79: one pane at a time. 40 to 59: compact, with no address column and one State column, where "! anyone" wins over "listening". Below 40: a plain "Terminal too narrow" screen; tunnels keep running and `q` still works.
- **Reverse forwards show what the server did, not what was asked.** Until a scan confirms it, the label is "checking". If the scan cannot tell, it says "not confirmed" and is treated as open to anyone. "Server only" appears only once confirmed.
- **Refused reverse forwards.** ssh gives no reason, so the app works it out: port in use (from the scan), below 1024 without a root login, otherwise "probably turned off".
- **Host key changed** blocks the connection. There is no accept button, only the command to remove the old key.
- **Row buttons** are split buttons: the main action, and an arrow for the rest. The bookmark button saves a tunnel; `s` in the TUI.
- **Tunnels screen** lists "Needs a look" first (open to anyone, broken), then active, then saved but not running. The host list marks a host that has one of these.
- **TUI focus** is marked with `*`, so it does not depend on colour. The key line lists only keys that work on the selected row. An open dialog shows its own keys and the key line is empty.
- **Menu bar icon** shows a problem for a broken tunnel, a port open to anyone, or a login that is waiting.
- **Secrets.** A key passphrase can go in the keychain. A password is never saved.

### Checks

- Every artboard was rendered from the local files in headless Edge and looked at. After the last text fixes, only the changed screens I picked out were rendered again, not all 132. Not seen inside the canvas itself, or on a Mac.
- The generator checks text contrast, links between artboards, duplicate ids, that every tunnel matches its port list, and that nothing is drawn off the terminal grid. All pass.
- Fixed in review: the TUI host pane now agrees with the host shown beside it, and the key line says "unsave" for a saved tunnel and offers "keep open" where a port was opened to anyone against the request.

### Open questions

Both were settled by `structure-plan.md` and are built into Round 3.

## Round 1 (2026-12-25)

Version `1798194128-216d`. Kept as a record; where it differs from Round 2, Round 2 wins.

### What was built

25 artboards on three pages.

| Page | Artboards |
| --- | --- |
| Menu bar popover | Host list; one host with server ports; one host with this Mac's ports; the menu for who can connect; the warning before opening a port to anyone. Each in light and dark. Host rows, back, tabs, the menu arrow on port 4000 and Cancel are linked, so Play walks through the flow. Filters, the other menu arrows and the other buttons are drawn only. |
| TUI | 80x24: server ports, this machine's ports, the "open to anyone" warning. 60x24: host list, one host. Also `NO_COLOR` and a light terminal. |
| Worst-case data | 60 hosts, 200 ports, 12 tunnels on one host, 50-character aliases, long process names, IPv6 addresses, the same port from two hosts, a port open to anyone, no tunnels, no local ports. |

### Design decisions

- **This machine is always on the left, the server always on the right**, in both shells. The arrow points at the program that answers. `-L` and `-R` then read the same way.
- **Two status levels.** The host header shows the connection. In the popover, each tunnel shows "Listening" (or "Open to anyone") under the side where the port is open. In the TUI, the state has its own "Tunnel" column on the right.
- **Host list:** connected hosts first, then the rest in config file order. Reachable hosts show a response time, hosts behind a jump host show "Not checked".
- **Expose** does the safe thing (server only) in one click. Opening to anyone sits in the arrow menu beside it and always asks first. In the TUI: `enter` and `e`.
- **Ports already forwarded stay in the list** and show where they went instead of a button: the local address for server ports, "Server only, port 3000" or "Open to anyone, port 3000" for local ports. Open to anyone always has the warning icon (`!` in the TUI) and the warning colour.
- **TUI under 80 columns** becomes one pane at a time, the same back and forth as the popover.
- TUI arrows are plain `->` and `<-`, because the Unicode arrows take two cells in some terminals.

### Checks

- Rendered every artboard in headless Edge from the local files and looked at them, again after the review fixes. One later change, to the host list in the TUI empty-list artboard, was checked as text. Not yet seen inside the published canvas, or on a Mac with the real system font.
- Text contrast is computed for the main text and background pairs in both themes and all three TUI palettes: all at 4.5:1 or better, TUI borders at 3:1 or better.
- The TUI generator refuses to draw outside the grid.
- Found and fixed: aliases that differ only at the end looked the same, so they are now cut in the middle.

- The generator stops if a tunnel is missing from the matching port list in the mock data.

### Review fixes (2026-12-25)

1. TUI: the right-hand column of the tunnel table is now headed "Tunnel" and always holds the tunnel's state. Who can connect moved next to the server port.
2. "On server:3000" and "server:3000" now read "Server only, port 3000" or "Open to anyone, port 3000". In a narrow TUI row the listening address gives way to this text and stays readable in the line under the list.
3. A local port open to anyone now shows the warning icon and colour in This Mac's Ports. Two worst-case artboards were added to show it, one per shell.
4. The worst-case host now lists local port 49152, which its reverse tunnel uses. The TUI empty-list artboard no longer lists a host with tunnels beside "This machine 0".
5. Menu arrows: only port 4000 has the menu and warning drawn, so only its arrow is a link now. The others no longer open the wrong port's menu; they do nothing. In the real app every row opens its own.

### Open questions

All six were answered by the updated brief and are built into Round 2.

## Source

`docs/design-src/` holds the script that generates the artboards (mock drawing only, no app code) and `tui.txt`, the TUI screens as plain text. Run `node build.mjs` in that folder; it writes to `canvas/project/`. Edits made by hand on the canvas are not in it, so read the canvas before publishing over it.

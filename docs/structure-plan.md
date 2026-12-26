# Forward Port App: one Rust program, one small Swift app, one shared daemon

**Status:** ready to build, 2026-12-25. For the owner only, local git only. The Mac code is written on the Linux machine first; the owner tries it on the MacBook later.

`fwd` is a single Rust program. It is the terminal screen (TUI), the command line, and a **daemon**: a background process that owns every SSH connection, so both screens show the same tunnels. A native Swift menu bar app draws the popover and asks the daemon to do the work.

```
forward-port-app/
  cli/                  the Rust program, with the background process that the Mac app uses
    fwd                 builds for this machine when sources changed, then runs
    src/
      main.rs           picks the role: TUI, command, daemon or askpass helper
      cli/              commands and their --json output
      daemon/           list of tunnels, reconnects, start and exit, crash recovery
      ssh/              ssh command lines, config reader, login prompts
      scan/             which ports listen, on the server and on this machine
      proto/            messages between the daemon and its clients
      tui/              terminal screens, one file per screen
    tests/              Rust tests, most of them against a throwaway sshd
      rig/              starts and stops that sshd, with its own keys and config
    Cargo.toml  Cargo.lock
    target/             build output for Rust, per machine, never synced
  macos/                the menu bar app (Swift package, plus an Xcode project that uses it)
    Package.swift       adds the app target only on macOS
    Sources/
      ForwardPortCore/  no Apple screen code, so it builds and is tested on Linux
        Messages/       the JSON messages
        Client/         talks to the daemon; the one place that starts it
        Models/         what each screen shows: all wording and decisions
        Demo/           plays the fixtures, so every screen works without a server
      ForwardPort/      thin app, Mac only
        App/            menu bar icon, popover, quit, start at login, wake from sleep
        Popover/        host list, host detail, Tunnels screen
        Windows/        login prompts, warnings, settings
    Tests/              tests for ForwardPortCore
    ForwardPort.xcodeproj  to press Run in Xcode; builds the same sources
    xcode-add-fwd.sh    runs in that build: puts fwd and the sample data in the app
    Signing.xcconfig    how Xcode signs; the owner's team is in Local.xcconfig, not in git
    fwd-install-app     Mac only: builds the menu bar app, signs it, copies it to ~/Applications
    mac-check.sh        the checks the owner runs on the Mac
    target/             build output for Swift, per machine, never synced
  fixtures/             one JSON message per state, made from the Rust types; Rust and Swift tests read them
  docs/                 design and this plan
    mac-check/          checklist for the owner, and the saved results (.txt)
  README.md  CLAUDE.md  .gitignore
```

This is the skill's "one tool" layout, moved into `cli/`, plus `macos/` and `fixtures/`. It is not split into `services/` because the Swift app is a second face of the same tool. The skill keeps tests in `src/`; here the tests that run the whole program sit in `cli/tests/`, because Cargo expects them there. The fixtures are at the top, because Swift reads them too. Unit tests stay in `cli/src/`. There is no `data/` (nothing is shared between machines) and no `.env.example` (no settings come from the environment).

## 1. Questions for the owner

| # | Question | Assumed until answered | What changes otherwise |
|---|---|---|---|
| 1 | Is `fwd` a good command name? It is the word you type in a terminal to open the terminal screen (short for "forward") | Yes; it is free on the Linux machine, not checked on the Mac | Another word, cheapest to change before task 1 |
| 2 | May one line be added to the shared `t18g.zsh`, so that word works from any folder? | Not added; the command runs by its full path | One line, on both machines |
| 3 | May `.build` and `.swiftpm` (Swift's build folders) be added to the shared Drive filter? | Not added; delete them before a sync | Two filter lines, no cleanup needed |
| 4 | When you quit the menu bar app with tunnels active, should "Stop Tunnels and Quit" be the default button? | Yes, as drawn | "Keep Running" becomes the default |

None of these blocks work.

## 2. The two decisions

### Menu bar shell: native SwiftUI, not Tauri

| | SwiftUI | Tauri |
|---|---|---|
| Looks like macOS (the design's rule) | System controls, font, light and dark | A web page that imitates them |
| Popover | Built in | Needs a community plugin to behave like a native popover |
| Login windows, start at login, wake from sleep | Built in | Possible, through plugins or native code |
| Shares code with the Rust side | Only the message format | Could share Rust types |

Tauri's gain is shared code, but the daemon already holds all the logic, so little is left to share.

Use AppKit's `NSStatusItem` and `NSPopover` (the menu bar icon and its popover) with SwiftUI views inside. SwiftUI's own `MenuBarExtra` has no built-in way to open or close its window from code, and a login window needs the popover to close first. The app itself, its menu and every screen are SwiftUI (`ForwardPortApp`); only the icon, the popover, the windows around the screens and the file picker are AppKit.

### Daemon: yes

"Closing the TUI leaves tunnels running" and "both screens show one list" need one process that outlives both screens and does the reconnecting. Without it, the TUI and the app would each have to agree through files on who reconnects what, and nobody would reconnect while both are closed.

**Start.** The first client that finds no daemon starts `fwd daemon`, detached from the terminal. The same code works on Linux and macOS. Apple does not document that a helper outlives the app that started it, so the Mac check tests it. Each side keeps "start the daemon" in one place, so another way is easy to swap in.

**Two processes.** `fwd daemon` is a small **parent** that starts a **worker** and restarts it after a crash. The worker does everything else.

**One instance.** The worker holds a lock on `daemon.lock` for its whole life. The system frees the lock on any exit, even `kill -9` (tested). Only the lock holder may delete an old socket file and create a new one.

- **ssh must not inherit the lock,** or a surviving master would block every new daemon. The file is opened close-on-exec, which is Rust's default; tested with a child that outlived its parent.
- **Planned exit** (handover, idle, stop all): the worker first tells the parent not to restart it. Otherwise the parent could restart the old build before the new one gets the lock.
- **A restarted worker finds the lock taken** (a client was faster): it exits, and its parent too.
- **Only the parent dies:** the worker sees their shared pipe close, starts a fresh `fwd daemon` and hands over to it, as in an update. The new worker waits for the lock.

**Program path.** Both processes read their own path once at start and keep it. After a rebuild, Linux reports the path of a running program as `.../fwd (deleted)` (tested), which would break the restart and the login prompts. The askpass path given to ssh is always the built binary, never `cli/fwd`, which may start a build. A new askpass helper may then talk to an older daemon, so that one message never changes shape.

**Exit.** A host with no tunnels is disconnected 5 minutes after the last client stopped showing it. The daemon exits after 60 seconds with no client, no open connection and no tunnel the user still wants. A tunnel that "needs login" counts as wanted.

**Menu bar Quit.** With no active tunnels, quit at once. Otherwise ask, with three buttons:

- **Stop Tunnels and Quit** (default, question 4: afterwards no icon shows that a port is open)
- **Keep Running**, which quits the app and leaves the daemon alone
- **Cancel**

**TUI quit.** `q` quits and tunnels stay. `Q` stops all tunnels and quits, after a confirm.

**Start at login** is a setting of the Mac app only; the TUI does not offer it. Linux has no start at login in version 1.

**Update.** Every client says its protocol number and build number first. The build number is the time of the build, in seconds, put into the binary by `cli/fwd` when the sources changed; the later one is newer. A plain `cargo build` gets 0, so it never replaces a running daemon.

| Client compared with daemon | What happens |
|---|---|
| Same build | Carry on |
| Client is newer | The daemon writes its list, exits and leaves the ssh processes alone; the client starts its own daemon, which adopts them. If a login is open, this waits. |
| Client is older, same protocol | Carry on |
| Client is older, other protocol | The client says "Update needed" and does nothing else |

**On the Mac there are two copies of `fwd`:** the terminal build and the one inside the app. `fwd-install-app` copies the terminal build into the app, so they are equal until the next rebuild. Either could start the daemon, and the Local Network permission depends on which did (section 7).

**Rule: the app's copy always starts it** when the app is installed; the TUI asks the app to. One permission then covers both. The cost: starting the TUI also opens the menu bar app. This rests on the daemon surviving Quit, which the Mac check tests.

A newer terminal build does not take over the daemon on the Mac. It carries on if the protocol matches, and otherwise says to run `fwd-install-app`.

### Crash recovery: adopt what is ours, close the rest

The shared connection of a host is one `ssh` process, called the **master**. Tested: killing the daemon leaves the master and its open ports alive, and a new process can still add and remove tunnels on it.

ssh cannot list the tunnels on a master. So the daemon writes each one to `session.json` (the **journal**) before it opens it. On start:

1. Look for masters in two places: socket files in our folder, and `ssh` processes whose arguments name that folder. The second finds a master whose socket file was deleted (tested).
2. In the journal and answering within 3 seconds: adopt it, scan at once, show what the scan finds. Cancel any tunnel or probe the journal marks as half open.
3. Anything else: ask it to exit, or end the process if it does not answer.
4. Tunnels in the journal with no master left: reconnect without prompting. After a reboot, only saved tunnels marked "start at login".

This alone leaves a gap: if the daemon crashes with no client open, an exposed port stays open unseen. The parent covers this: it restarts the worker, which runs the steps above. After 3 crashes in a minute it closes every master and stops. If both are killed at once, the ports stay open until the next `fwd` or app start; that risk remains.

`session.json` and `saved.json` each carry a version number. A build that cannot read the version of `session.json` closes every master it finds instead of guessing. If it cannot read `saved.json`, it closes them too, leaves the file untouched and says that saved tunnels need a newer build.

An adopted master is not the daemon's child, so the daemon checks its process and socket every few seconds instead of waiting for it.

### Environment: always ask the login shell

Confirmed on Linux: with only the system folders in `PATH`, a ProxyCommand tool from another folder fails with "command not found". Apple's source gives that same short default path (`/usr/bin:/bin:/usr/sbin:/sbin`), and Apple's ssh-agent job sets `SSH_AUTH_SOCK` for programs launchd starts, so Apple's own key agent should work and a custom one set in the shell profile will not. The real values inside a Mac app are part of the Mac check.

The daemon therefore never trusts what it inherited. On start it runs the user's shell as an interactive login shell, as VS Code does, and takes `PATH` and `SSH_AUTH_SOCK` from it. The result is the same whichever client started it.

- The shell gets 10 seconds. If it hangs or fails, the daemon uses the client's values and shows a warning.
- If the shell's key agent does not answer, use the one the connecting client has.
- A user pressing Retry after a failed connect runs the lookup again.

### Login prompts: only after a user action, only in that window

- **Both open:** the prompt goes to the client where the user pressed the key. The other shows "Logging in from the terminal" (or "from the menu bar").
- **That client closes mid-prompt:** the login is cancelled.
- **Reconnects and start at login:** always run with `BatchMode=yes`, which makes ssh fail instead of ask (tested for a key passphrase and an unknown host). The host then shows "Needs login" until the user clicks it, even if a client is open. A key agent may still show its own window; that is outside our control.
- **Fake questions:** a server can write its own prompt text, so a hostile one could imitate the key passphrase question. A prompt counts as a key passphrase only when the whole text is ssh's own wording and it names a key file this host, or its jump host, uses. Everything else that is not another exact ssh question is shown as "The server says". OpenSSH's 10.2 source puts `(user@host)` before text a server wrote; task 7 tests that.
- **Changed host key:** the window shows an `ssh-keygen -R` command built from the host's real settings: its `HostKeyAlias` if it has one, else `[host]:port` for a port other than 22, and the known hosts file that ssh's error names.
- **Privacy:** the answer goes from the client through the daemon to ssh, in memory only. It is never put in a log, a file, an argument or an error message. A test types a marker password and searches every file we write for it.

## 3. Boundaries

| Part | Does | Never does |
|---|---|---|
| Daemon | Runs ssh, scans, reconnects, decides every state and warning, saves files | Draw, or prompt by itself |
| TUI | Draws the state, sends actions | Run ssh or read the config |
| Commands (`fwd status`, `scan`, `forward`, `expose`, `stop`, all with `--json`) | The same actions for scripts | Prompt: a host that needs login ends with exit code 1 and says to open `fwd` |
| Askpass helper | ssh starts it to ask one question; it passes the question to the daemon and prints the answer | Keep anything |
| Swift app | Draws the state, sends actions, start at login, tells the daemon about wake from sleep | Hold tunnel logic |

`fwd expose --anyone` needs `--yes`, because there is no warning screen on the command line. A plain `fwd expose` that would need a warning opens nothing, ends with exit code 1 and names those two flags.

**Askpass detail.** ssh accepts only a program path, no arguments, so the helper is the same binary and finds its role in an environment variable with a one-time token. ssh passes both through (tested).

### Protocol: JSON lines over a private Unix socket

A Unix socket is a file two programs on the same machine talk through. Its folder is readable by the user only.

1. **Handshake:** protocol number, build number, kind of client.
2. **State:** the daemon sends the full state on connect and after each change. No partial updates in version 1. "Who can connect" and "does it answer" are separate fields.
3. **Actions:** connect, disconnect, scan, forward, expose, stop, save, hide, settings. Each has an id and gets one reply.
4. **Prompts:** type (passphrase, password, new host key, "the server says"), the server's text with control characters removed, answer or cancel.
5. **Errors:** a fixed code for the client to pick its wording, plus ssh's own text.
6. **Lifecycle:** hand over to a newer build, stop all, "network changed".

A changed host key is an error, not a prompt, because ssh never asks about it.

### Exposing a port: test with a harmless probe first

With `GatewayPorts yes` on the server, a port asked for as "server only" is public from the moment it opens (tested). Scanning afterwards is too late, so:

1. Scan IPv4 and IPv6. Refuse if the server port is already taken.
2. Open a probe on a random server port that leads nowhere: `-O forward -R localhost:0:127.0.0.1:1`, with the same listening address the real one will use. ssh prints the port it got.
3. Scan where the probe listens, then close it with port 0 in the cancel command. Cancelling with the real port number leaves it open (tested).
4. If the user asked for "server only" and the probe was public, or the scan cannot tell, warn before opening anything.
5. Open the real port and scan again. Only a listener that was not there in step 1 counts as ours.
6. If the user asked for "server only" and this scan still finds it public, close it at once, say so, and offer "Open to Anyone".

**Agreement.** Once the user agrees to "anyone", a saved tunnel remembers it, so reconnects do not ask again. "Open Anyway", offered when the scan cannot tell, counts as the same agreement. "Keep Closed" ends the tunnel: a saved one becomes "not running", an unsaved one leaves the list.

**Another program on the local port** means another program name, not another process number; otherwise every restart of a dev server would close the port. For a tunnel open to anyone, the daemon closes the server port and then asks again. If the name is not visible, it does the same when the port stops listening and comes back. For "server only", the tunnel stays and the change is shown. The daemon notices only at its next scan, so a new program can be public for up to one scan interval.

**No scan tool on the server:** Expose always asks first, and the tunnel shows "not confirmed", because nothing can tell who can connect.

**Two separate facts per tunnel:** who can connect, and whether something answers. A stopped program does not hide that a port is open to anyone.

The probe goes in the journal like a tunnel, so a crash cannot leave it behind (added in task 10, when the journal exists). Reconnects run the same steps; if the probe is now public, or the scan cannot tell, and the user has not agreed to that, the tunnel stays closed and shows the warning.

### Rules for running ssh

- **Master:** start with the user's config plus `ClearAllForwardings=yes`, `ControlPersist=no`, `ForkAfterAuthentication=no`, `RemoteCommand=none`, `ForwardAgent=no`, `ForwardX11=no`, `ServerAliveInterval=15` and `ServerAliveCountMax=3`. Without the persist and fork settings, a user's config can push the master into the background, away from the daemon (tested).
- **Log:** write it with `-E <file>`, emptied on each connect. The changed-key message lands there (tested), and it keeps working after the daemon dies.
- **Scan and `-O` commands:** use `-F /dev/null`, the socket path and `ProxyCommand=false`. If the master is gone they then fail at once instead of opening a new connection of their own (tested).
- **Time limit on every call:** a frozen master makes `-O check` hang (tested).
- **Host details:** `ssh -G` prints the final settings for a host, but it also runs `Match exec` commands. If no config file, the system one included, contains `Match exec`, call it for all hosts and cache until a file changes (60 hosts took 0.3 s here). If one does, call it only for the selected host and show the others as "not checked".
- **Stopping a tunnel:** `-O cancel` can fail and still exit 0 (tested). Read its message and confirm with a scan.
- **After sleep:** on a wake message or a clock jump, test each master with a 5 second scan and reconnect the ones that fail. Otherwise a silent server is noticed after about 45 seconds.

## 4. Where things live on disk

Everything is per machine, in `~/.local/state/fwd/` (folder readable by the user only). Nothing is on Drive, because each machine has its own `~/.ssh/config`.

| Path | Holds |
|---|---|
| `daemon.sock`, `daemon.lock` | Where clients connect; the one-instance lock |
| `s/<10 characters>` | One control socket per host, named by a short hash |
| `session.json` | The journal: open connections, tunnels and probes, for crash recovery; has a version number |
| `saved.json` | Saved tunnels; has a version number |
| `hosts.json`, `settings.json` | Hosts added by hand, hidden hosts; settings |
| `ssh_config` | Our own ssh settings (`BatchMode yes`) plus `Include` lines for the user's and the system config. Rewritten when it differs. Passed to ssh with `-F`, so a jump host gets it too |
| `log/` | Daemon log and one ssh log per host |

**Path length.** ssh adds 17 characters while it creates a socket. On Linux 90 characters work and 91 fail (tested). macOS allows 104 bytes where Linux allows 108, so the limit there should be 86. Our path uses 30 plus the home folder, and `fwd --self-check` reports a home folder that is too long.

**The user's SSH config is never written.** A host added by hand goes in `hosts.json`.

## 5. The TUI below 60 columns

| Width | Layout |
|---|---|
| 80 and up | Two panes |
| 60 to 79 | One pane at a time, as designed |
| 40 to 59 | Same one pane. The port list drops the listening address (still in the line under the list), names are cut in the middle, the footer shows the main keys and `?` for the rest |
| Below 40, or under 12 rows | "Terminal too narrow (36 of 40 columns)" or "too short (10 of 12 rows)", then "Tunnels keep running." `q` still quits |

**Height:** from 13 to 23 rows the tunnel list shrinks first. At 12 rows it is one line that still says "! 1 open to anyone". A dialog taller than the terminal scrolls: its key line always stays visible, and a sign shows when there is more text, so a warning is never cut off silently.

The warning before opening a port to anyone, and the `!` mark, are never dropped. The design's Round 3 drawing wins if it differs; no task waits for it.

## 6. Tests

**On this Linux machine**, against an `sshd` that runs as a normal user on `127.0.0.1` with its own keys, config and known hosts file. No test reads `~/.ssh`.

- **Unit:** config reader, scan parsers with saved output, prompt sorting, message fixtures.
- **Tunnels:** forward and expose, the probe (including a crash while it is open), port taken, IPv4-only clash, the three `GatewayPorts` settings, forwarding refused.
- **Failures:** kill the worker, the parent or both, rebuild while it runs, delete a socket file, freeze the server or the master, connect with an older or newer client.
- **Prompts:** passphrase, new host key, changed host key, a server that imitates the passphrase question, cancel, no client open. A successful password or 2FA login needs a server running as root, so it runs in a container.
- **Screens:** text snapshots at 80, 60 and 40 columns, at 80x12, too narrow, too short, with `NO_COLOR`, and with the design's worst-case data.

**The Swift side, also on Linux:** `ForwardPortCore` builds and its tests run in the `swift:6.0-jammy` container, reading the same fixtures (tested, command in section 8). The app target cannot be compiled here, only checked for syntax.

**On the Mac:** the owner runs `macos/mac-check.sh` and a short checklist. The script writes results and build errors to a `.txt` file in `docs/mac-check/` (Drive drops `.log`), without host names or addresses. Together they cover what Linux cannot show:

- the app target compiles, and the Rust tests pass
- the environment a Mac app really gets, and whether the daemon survives Quit
- Local Network permission: allowed, denied, and after a rebuild
- the port list from `lsof`, Keychain and key agents, sleep and wake
- the popover, windows, light and dark, VoiceOver

## 7. Build and distribution: for the owner only, built on the MacBook

`fwd-install-app` builds Rust and Swift from the same sources, puts the Rust binary inside the app and signs it. Swift output goes to `macos/target/` with `--scratch-path`. The fixtures go into the app for the demo mode.

**Drive.** `--scratch-path` covers only that script. Opening the package in Xcode or a plain `swift test` still creates `macos/.build` and `macos/.swiftpm`, and the Drive filter drops neither (checked). Both go in `.gitignore`. Adding them to the shared Drive filter is question 3; until then, delete them before a sync.

**Xcode project (owner, 2026-12-26).** `ForwardPort.xcodeproj` replaces the earlier decision to have no project file. Run builds the same sources and the same `fwd`, but the app stays in Xcode's build folder, and it uses the real hosts and the shared daemon. `fwd-install-app` still makes the installed copy, which is the one the terminal looks for. Quit one before starting the other. New files in `Sources/ForwardPort/` join the project by themselves. A version or setting that both builds need goes in `Info.plist` or `Package.swift`.

**Seen on the first Mac (macOS 27.3, 2026-12-26).** `waitid` returns for a child that was only stopped, so the end of a process is watched with a kqueue there. `netstat -p tcp` printed nothing when the program that started it was not from Apple, and then a scan has only the user's own programs, from `lsof`, and says that it may miss ports. Whether the installed app sees the same is not checked.

**Signing.** Use the "Apple Development" certificate that Xcode makes for a free Apple account. macOS remembers the Local Network choice by the app's signature, and Apple advises an Apple-issued certificate for that; an unsigned or ad hoc build may ask again. No paid account or notarization in version 1. Whether a free certificate keeps the permission across rebuilds is part of the Mac check.

**Local Network permission (macOS 15 and later).** macOS asks before an app connects to a device on the same network, such as a server at home.

- The app needs a sentence in its `Info.plist` explaining why.
- Tools started from Terminal are allowed automatically. A helper started by an app counts as that app. So the same daemon may be allowed or blocked depending on who started it, which is why section 2 fixes one rule.
- No general API reports a denial. When a local address fails from a daemon the app started, show the denied screen from the design with a link to System Settings, worded as "may be blocked".
- Apple says the first connection can fail while the question is on screen, so retry once.

**If others should use it one day:** a paid Apple Developer account, a Developer ID certificate, notarization and a way to update. The structure does not change.

**Rust packages:** `ratatui` 0.30, `crossterm` 0.29, `serde`, `serde_json`, `signal-hook`, `libc`. No async runtime: threads are enough for a handful of hosts.

## 8. Tasks, in order

A fresh tab per task. Each ends with its tests passing and a commit.

**First, one at a time**

| # | Task | Needs | Model, effort |
|---|---|---|---|
| 1 | Project setup: `git init`, Rust skeleton, `bin/fwd`, the throwaway sshd rig (brief in section 9) | | Sonnet, medium |
| 2 | Protocol and fixtures: `src/proto/`, and a file in `tests/fixtures/` for every state in design Round 3, not only the handshake. Made from the Rust types; a test fails when they drift | 1 | Opus, high |

**Then two tracks side by side, one task per track at a time**

| # | Rust track | Needs | Model, effort |
|---|---|---|---|
| 3 | Daemon base: worker, lock, socket, handshake with build number, `fwd status`, "Update needed" as plain text | 2 | Opus, high |
| 4 | Connect one host by key, scan it, open and stop one forward; the other commands with `--json` | 3 | Opus, high |
| 5 | TUI at 80x24: host list, server ports, forward, stop. Screen tests read the fixtures | 4 | Sonnet, medium |
| 6 | Config reader, `ssh -G` rule, reachability, hosts added by hand (add and remove), hidden hosts | 5 | Sonnet, medium |
| 7 | Login prompts: askpass, sorting by exact text, how server prompts are marked, routing, changed key, "Needs login"; login shell environment and its warning | 6 | Opus, high |
| 8 | Reverse forwards: the probe, what the server really did, close if public, asking again, no scan tool, IPv4 and IPv6, refused | 7 | Opus, high |
| 9 | Security review of login prompts and exposing, then fixes | 8 | Opus, high |
| 10 | Crash recovery: journal with version number, adopt or close, parent and restart, program path. Adds the probe from task 8 to the journal and tests a crash while it is open | 9 | Opus, high |
| 11 | Reconnect, sleep, handover, idle disconnect and exit, final "Update needed" | 10 | Opus, high |
| 12 | Saved tunnels, settings, picking another port, port taken, scan fallbacks (no `ss`, no process names, no shell), "Saved tunnels need a newer build" | 11 | Sonnet, medium |
| 13 | TUI screens: Tunnels, this machine's ports, prompts, warnings, settings, `Q` with its confirm, the key to remove a host added by hand, dialogs that scroll. Shows the login shell and "newer build" messages | 12 | Opus, medium |
| 14 | TUI polish: 60 and 40 columns, 13 to 23 rows, too narrow and too short, `NO_COLOR`, worst-case data, help | 13 | Sonnet, medium |
| 15 | Full code and security review of the Rust side, then fixes. Lists the open Mac assumptions from section 10, for the README too | 14 | Opus, high |

| # | Mac track | Needs | Model, effort |
|---|---|---|---|
| M1 | App shell: the package split, icon states, an empty popover, `bin/fwd-install-app`, `mac-check.sh` and the checklist | 2 | Opus, high |
| M2 | `ForwardPortCore`: messages, daemon client on plain Unix sockets, starting the daemon, view models with all wording ("Update needed" included), demo mode, tests | M1 | Opus, high |
| M3 | Popover: host list, host detail, both port tabs, forward by number, menus (with removing a host added by hand), Tunnels screen, "newer build" message | M2 | Opus, medium |
| M4 | Windows: login prompts, changed host key, add host, warnings, settings, quit; start at login; wake; Local Network; login shell warning | M3 | Opus, high |
| M5 | Fixes after the owner's first try on the Mac | M4, the owner's results | Opus, high |

The owner can click through every screen in demo mode after M4. Real tunnels in the app also need the Rust side up to task 12.

### Two folders, one repo

| Tab | Works in | Branch |
|---|---|---|
| Rust | the project folder | `main` |
| Mac | a git worktree (a second folder of the same repo) outside Drive: `~/worktrees/forward-port-app-mac` | `feat/mac-app` |

The orchestrator merges `feat/mac-app` into `main` after each Mac task whose tests pass, at a moment when the Rust tab has nothing uncommitted. The Mac tab merges `main` into its branch when it starts a task.

### Rules every task brief carries

| Owner | Files |
|---|---|
| Rust tab | `cli/`, `fixtures/` |
| Mac tab | `macos/`; M1 also `docs/mac-check/` |
| Orchestrator | `docs/`, `README.md`, `CLAUDE.md`, `.gitignore` (task 1 creates the last three) |

- **Protocol:** only the Rust track changes `cli/src/proto/` and `fixtures/`. The Mac tab asks the orchestrator. A new optional field is fine; anything else raises the protocol number.
- **Git:** commit only in your own folder and branch. No merge except the two above, no rebase, no stash, no branch switching, no sync commands.
- **Report** what was built, what was tested and what was not.
- **Rust code only for macOS** cannot be compiled here either. Keep it small and in one file.

**Extra for the Mac tab**

- Minimum macOS 15, Apple frameworks only, no other packages. Check each SwiftUI or AppKit call against Apple's documentation, and prefer older, stable calls.
- Put as much as possible in `ForwardPortCore`. Its client uses plain Unix sockets, because Apple's Network framework does not exist on Linux.
- Every report says "app target not compiled".
- The owner starts the app through `macos/fwd-install-app`, or with Run in `macos/ForwardPort.xcodeproj` (section 7).
- Run these from the worktree's top folder. The whole repo is mounted, because the tests read `fixtures/` (both commands tested on a small sample package):

```
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD":/repo -w /repo/macos \
  swift:6.0-jammy swift test --scratch-path /repo/macos/target/swift-linux

docker run --rm --network none -v "$PWD":/repo -w /repo/macos \
  swift:6.0-jammy sh -c 'find Sources/ForwardPort -name "*.swift" -exec swiftc -frontend -parse {} +'
```

### Drive sync

`sync-pull` replaces this repo's `.git` with the copy from Drive, so nobody runs it here while tabs work.

1. **For a try on the Mac:** merge, commit, `sync-push` here, then `sync-pull` on the Mac.
2. **If files changed on the Mac:** all tabs idle, everything here merged and pushed first; then `sync-push` there and `sync-pull` here. Check that `git worktree list` still shows the Mac tab's folder before work goes on.

## 9. Task 1 brief

**Scope:** skeleton only. No daemon, scan or TUI, and only the crates this task needs. Check each crate by hand (downloads, last release), because the library hook does not see `cargo add`.

**`bin/fwd` must not use the house template's file time check.** Google Drive sync keeps file times, so a changed source can arrive older than the binary; the template misses it and `cargo build` skips it too (tested).

- Compare a checksum of `src/`, `Cargo.toml` and `Cargo.lock`, file names included, saved next to the binary after a successful build. Use a checksum tool both systems have.
- When it differs, pass cargo a new build number. That forces the rebuild (tested), but only for the part of the crate that reads the number, so read it in the library part if there is one.
- The script must work with Bash 3.2, the Mac's version.

**Tests must never reach the owner's real SSH setup.** ssh ignores `$HOME` when it looks for its config (tested), so a fake home does not help.

- Every ssh call in a test has `-F <test config>`.
- The test config sets `IdentityAgent none`, `UserKnownHostsFile` inside the rig and `GlobalKnownHostsFile /dev/null`.
- The program has an internal setting for the config path and the state folder from the start.

**The rig** starts `sshd` by its full path (with a full path to its config too), as a normal user, on `127.0.0.1` with a free port chosen at run time.

- Keys are made at run time and never committed.
- Its folder is a short one under `/tmp`, because of the socket path limit; the Mac's default temp path is long.
- It stops only the processes it started, also when a test fails.
- It says clearly when `sshd` is missing.

**Git:** the first commit includes `docs/` and `Cargo.lock`. Ignore `target/`, `macos/.build`, `macos/.swiftpm` and `docs/design-src/canvas/`. Commit titles are `type(scope): short title`, with no body or trailers. No remote.

**Done means:**

1. `cargo test` starts the rig, logs in, runs one command and stops.
2. Two test runs at the same time both pass, and no process or port is left afterwards.
3. `fwd --help` and `fwd --self-check` work.
4. A source change with an older file time triggers a rebuild.
5. The service builder skill's `portability-check.py` passes.

## 10. What is checked and what is not

Linux results are from OpenSSH 10.2 against a throwaway server, 2026-12-25. Apple's published source shows OpenSSH 10.0, so the Mac check repeats the Rust tests there. Rows marked **Mac** are open assumptions until the owner has run it; the work goes on under them.

| Claim | Status |
|---|---|
| Master outlives a killed daemon and can be adopted; user config can push it to the background; `BatchMode` never prompts; `-O check` hangs on a frozen master; socket length limit of 90 | Tested on Linux |
| The lock frees itself after `kill -9` even while a child lives on; the path shows `(deleted)` after a rebuild; the probe, and cancelling it with port 0 | Tested on Linux |
| Server prompts start with `(user@host)`; a host key alias is stored without the port | [OpenSSH 10.2 source](https://github.com/openssh/openssh-portable/blob/V_10_2_P1/sshconnect2.c); not tested yet (task 7) |
| Local Network rules in section 7 | [Apple TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) |
| Socket path of 104 bytes on macOS | [Apple source](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/un.h); the 86 limit is calculated. **Mac** |
| launchd sets `SSH_AUTH_SOCK` for Apple's agent | [Apple source](https://github.com/apple-oss-distributions/OpenSSH/blob/main/com.openssh.ssh-agent.plist). **Mac** |
| A Mac app gets only the short `PATH` | Default path is in Apple's source; what an app gets is not verified. **Mac** |
| Daemon survives Quit and closing Terminal | Not verified. **Mac** |
| Local Network permission after Quit with "Keep Running", and for a daemon Terminal started | Not verified. **Mac** |
| Free certificate keeps the permission across rebuilds, and needs no 7-day renewal for this app | Not verified. **Mac** |
| `lsof` on macOS gives full program names; sleep shows up as a clock jump | From memory. **Mac** |
| The split Swift package builds, and its test reads a JSON fixture outside the package, in the container | Tested on Linux with a small sample; the app target is not compiled |
| Detecting a stopped program behind a tunnel | Use the scan (nothing listens on the port). My test of ssh's own log for this was inconclusive |

## 11. Notes from reviews, for later tasks

Paths in notes from before the layout change of 2026-12-26 are the old ones, also in the task table (section 8) and the task 1 brief (section 9): `src/`, `tests/` and `bin/fwd` are now in `cli/`, `tests/fixtures/` is `fixtures/`, `bin/fwd-install-app` is in `macos/`.

- **Own state folder per tab.** From task 3 on, every tab runs the program with its own `--state-dir`. Otherwise tabs and the owner's own use share `~/.local/state/fwd`, and the newer build takes over the daemon.
- **Task 4:** rig sessions run the owner's real login shell, so zsh reads the owner's `~/.zshenv`; it can slow or change scan tests. The scan and `-O` calls need `-F /dev/null` always, so give them their own function next to `ssh::command()`.
- **Tasks 7 and 8:** the rig config has `BatchMode` on and fixed sshd settings; both need options.
- **M1:** to get the built binary for the app, run `bin/fwd --version` to trigger the build, then copy from `target/<OS>-<arch>/release/`. Do not repeat the build logic.
- **Integration tests** live in one test program (`tests/it/main.rs` with modules), so a test that uses part of the rig does not fail clippy.
- **Expose, the moment after opening:** between opening the real port and its first scan the tunnel is "checking" with who can connect "not confirmed". Both screens say one fixed sentence: "The port is open. Checking who can connect." After about 10 s without an answer, a "server only" port is closed with `cannot_tell`.
- **ssh's own password question** uses the server password window with our own title, for example "Password for jump@edge-gate". Only ssh's exact wording without the "(user@host)" prefix counts; task 7 tests it.
- **Tasks 4 and 8:** when a cancel prints anything or the scan still shows the port, end that host's master and reconnect its other tunnels. Stop then always closes the port.
- **Task 3 to 10:** `handing_over` works from task 3, `handover_waiting` comes in task 11. Until task 10 can adopt connections, a daemon that ends closes its masters.
- **M2, reading the messages in Swift** (tested in the container by the checker):
  - Swift's generated enum decoder cannot read objects with a "type"; each such enum needs a hand-written one.
  - `ssh_text` is left out when empty, so it is optional.
  - Unknown client, verdict and who can connect need their fallback by hand; unknown who can connect reads as "anyone".
  - Times are whole numbers, never `Date`.
  - With convertFromSnakeCase a property is `hostId`, not `hostID`.
  - Rows need an id made from port, address and program, not the port alone.
  - Split lines on the newline byte, not on characters.
  - If a state cannot be read, drop the old one and say "Update needed". Never keep showing an old "server only".
  - A test checks that Swift's protocol number equals the one in the fixtures' `hello`.
- **Mac app target:** Swift language mode 5 for the app target, 6 for ForwardPortCore, because nobody can compile the app target on Linux and strict concurrency errors are the most likely first-build failures.
- **Local Network check on the Mac** needs a real `fwd` that connects, so it waits until task 4 is merged.
- **Task 8 (expose):** when the user allows "anyone" on a tunnel that was asked for as server only (`allow_anyone`), the daemon sets `asked_for` to anyone. The app decides the wording and the default button of a later refusal from `asked_for` alone.
- **Merge order:** Rust task 7 (login prompts) is not merged into main before Mac M4, because the app cannot show a login question until then and a login would hang. Rust task 4 is not merged into main before the owner's first Mac try, because that check assumes a daemon that reads no hosts.
- **Known, left as is:** a second `handing_over` after the app's own start says "daemon is older", which is wrong if an old terminal client started its daemon in the gap. Try Again solves it.
- **Stop and open connections:** `ssh -O cancel` only closes the listening port; a connection opened before Stop keeps carrying data (tested). For a forward this is accepted, since only programs on this machine can use it. For an expose (task 8) it is not: after Stop, Keep Closed or an automatic close, if the server still shows an open connection on that port, or this cannot be told, end the master and bring the other tunnels back. It needs its own test and a line in the security review (task 9).
- **Task 10:** a hung master of a killed daemon loses its socket in `clear_the_place` but may live on with its ports, so the journal needs its process number.
- **Task 5 (TUI) uses Opus at medium effort**, not Sonnet: it is the base for tasks 13 and 14 (event loop, focus, dialogs, widths). Sonnet still fits task 14.
- **Task 10:** a planned stop empties the journal. The Mac app restarts its daemon at once after a stop (the TUI waits for `r`), and a restarted daemon must not open ports again that somebody has just closed.
- **Task 6 uses Opus at medium effort**, not Sonnet: it writes typed text into an ssh config, reads files that can run commands, and probes servers. The Mac app sends Add Host fields as typed (a key file arrives as `~/.ssh/x` with the `~`), so the daemon validates every field.
- **Task 12:** the Mac settings offer scan times of 5, 10, 30 and 60 seconds; accept these.
- **Merge order, changed:** feat/rust is no longer held back for the owner's Mac try. From then on the app on the Mac lists the owner's real hosts; nothing connects before a click, with keys only.
- **Task 11:** `check_connections` can come before the network is back; a failed test then means "try again", not "dropped". Until the idle disconnect exists, a connected host stays connected after Quit, also without a tunnel, so `fwd` does not end by itself.
- **Task 12:** accept every whole number of seconds from 5 to 3600 as the scan time and answer anything else with `invalid_value` for `scan_every_seconds`. The start of saved tunnels at login must work when the app starts the daemon before the network is up: try again for a while, without a question.
- **Local scan on macOS** uses `lsof`; today the scan only knows `ss`, so "This Mac's Ports" says it cannot scan (task 12, scan fallbacks).
- **M5, where the first Mac build is most likely to fail** (from the read-through; details in `macos/type-check/apple-calls.md`):
  1. Windows open tiny or cut off: `WindowsController.swift` near lines 46 and 59. Not a build error. Try `content.sizeThatFits(in:)` for the first size.
  2. "Unable to type-check in reasonable time" in a long view: `gearMenu` in `PopoverView.swift`, the heading in `HostDetailView.swift`. Split the view.
  3. `@State` macro, "External macro implementation not found": the build is not using the full Xcode.
  4. Actor or overload errors in `Binding(get:set:)` closures: `TunnelViews.swift`, `SettingsView.swift`, `PartViews.swift`.
  5. `DialogWindow(contentViewController:)` in `WindowsController.swift`: the subclass should inherit it; no compiler has shown it.
- **Task 8:** `remove_host` also removes the saved tunnels of that host.
- **Task 13 (and the Mac):** when the user's config has a host with the name of an added one, the added one wins and the host page says "Your SSH config also has a host web. This one is used here." When `ssh -G` fails, put ssh's sentence into a warning instead of only "settings not read". Check the visible or opened host for reachability first. Later, as an optional field: "Uses a ProxyCommand", because the shown address may not be where the connection goes.
- **Mac M4c step B** (shows_list, the hosts file banner, Remove Host reasons) stays out of main until the owner's Mac result is there, so "nothing connects before a click" stays true in the check.
- **Reachability, after task 7:** ask again after 15 s when the last answer was "Unreachable" (keep 60 s for "Reachable"). Task 11: `check_connections` drops all old answers, also for a VPN that was just switched on.
- **Mac list for the owner's try:** does the popover close on Command-Tab or a locked screen? While it stays open, hosts are asked once a minute.
- **Leftover `index.lock`:** on 2026-12-25 at 22:05:30 the same empty lock appeared in the main git dir and both worktrees; no cause found. If it comes back, write down the running processes before removing it.
- **Task 9 (security review):** if someone kills only the askpass helper from outside, ssh may send one empty password before the daemon kills it. Accepted as a limit; look at it again. `cargo check --target aarch64-apple-darwin --all-targets` has to be repeated where that target exists.
- **Login questions from a ProxyCommand:** `Prompt.from_proxy_command` is true when the ssh that asks is not one of the login's own; `login_host` then names only the host the user picked, not where the answer goes.
- **After every merge into main, run both test sets:** `cargo test` and the Swift tests in the container (command in section 8, with `-u`). A fixture that arrives with a Rust merge can break a Swift test that lists all fixtures.
- **Order after task 8, changed:** (1) scan fallbacks brought forward from task 12, Opus medium: this Mac's ports (`lsof`, `netstat`) and servers without `ss`. `lsof` without root may show only the user's own programs, so a missing port means "cannot tell", not "nothing there"; mac-check records the shape of both outputs without program names and addresses. (2) Task 9, the security review, by a fresh tab (Opus high) that gets the code, the plan's rules and the accepted limits, not earlier conclusions; the Checker then checks its findings. (3) Task 10, Opus high: the journal also keeps the program the user agreed to and our own addresses on the server; an adopted expose reads "not confirmed" until a new scan; the probe goes into the journal before it opens.
- **Expose limits:** a server with `PermitListen` for certain ports refuses the probe, so the expose is refused although that port might work. Where the server cannot be scanned, every stop of an expose ends the master; on a host that asks for a login the other tunnels then do not come back by themselves (task 11: pass on the client that pressed Stop if it has a screen).
- **Mac, expose:** the app needs fields to type a port for "This Mac's Ports" while the Mac cannot be scanned, and the sentence "Forward Port cannot see which program uses port 3000, so it would not notice another one." for a port open to anyone.
- **Expose, more accepted limits:** after a lost connection, an expose that ran next to another program on the same port number does not come back (`taken` looks at every address), and each such try holds the host's queue for 5 s. Without a program name on the screen, "Open to Anyone" counts for whatever uses the port. When the connection dies during the probe, the action can answer refused/other instead of not_connected.
- **Task 9 brief** (fresh tab, Opus high, findings only): attackers are a hostile server (everything it prints: scan rows, program names, ssh text, login questions), another user on the server, another user on this machine, and a daemon or helper killed at any moment. Scope: tasks 4 to 8 with fixes a to d and the scan fallbacks; from the Swift side only how the app finds, starts and trusts the daemon and what it does with login answers. Main rule to break: a port is never reachable by more people than the screen says, and a password never goes to anyone but the ssh that asked. Each finding with a test in a copy, or marked "by reading"; say what was not checked. It gets the accepted limits and the project rules, not earlier reviews or verdicts.
- **Mac, later:** an empty "Port on the server" could mean the same number, as `fwd expose` does.
- **Scan, accepted limits:** the scan script runs what the server's PATH gives, and a hostile server can always lie about who can connect. With netstat a busy server prints every connection; above about 30,000 the answer passes 4 MiB and the scan fails. One listening row that cannot be read makes the whole scan "may miss". Some BSDs can hide other users' sockets. A hanging lsof on a Mac fails the whole scan after 10 s. Nothing of the macOS and BSD forms has run on a real machine.
- **Scan, open:** the test helper `open` retries on refused/other; let it count retries and fail above one per test. Nothing sets `system` or `usually` for local ports yet, so "This Mac's Ports" lists every system service; decide the rule after the Mac result. `netstat -anlv -p tcp` may give program names for all users on macOS (the Mac check records it); do not build on it before the result.
- **Merge order, changed again (2026-12-26):** the Mac branch is no longer held back for the owner's result. From main ab53e39 on, feat/mac-app is merged into main after each review, like the Rust branch. Opening the host list in the app makes one short connection per host without a login; the Mac check explains it.
- **After the security review (task 9), rules that changed:** an unclear answer to `-O forward` (anything but exit 255 with ssh's own refusal words) closes the connection. A changed key of a jump host is shown, with its remove command, only after that jump host was asked by itself and said the same; a host may speak about itself and hosts behind it, never about one nearer to the user. A login question with an unknown token is not answered unless it comes from a master of this daemon, so an orphaned ssh ends. `ListeningPort.not_reached` marks a row that a tunnel to its port never leads to. The ssh log is cut at 1 MB.
- **Task 10 brief, additions:** (1) first commit: `look_behind_tunnels` takes name and answering from the tunnel's own target (`scan::listens_on` for an address; for `localhost` only if one program has both loopback addresses or only one is taken, otherwise no name); in the TUI `forwards_of` must not return nothing for a not_reached row whose program is the tunnel's. The journal stores the target of each forward and the exact `-L`/`-R` text. (2) A half-open entry closes the whole master; do not try to cancel it. (3) `Master::pid()` must give the pid of an adopted master, or a late question from an adopted connection makes the helper kill it. (4) Cleanup decides by process group: whatever is in the group of an adopted master stays (jump host ssh and the short key check name our folder too). (5) An orphan that is still logging in is ended with SIGSTOP then SIGKILL to the whole group, after checking pid and command again. (6) An adopted connection keeps its log. Also from before: a planned stop empties the journal; the journal keeps the program the user agreed to and our own addresses on the server; an adopted expose reads "not confirmed" until a new scan; the probe goes into the journal before it opens.
- **Remote and branches (2026-12-26):** the owner made a public GitHub repo, `https://github.com/teighteeng/forward-port-app.git`, and `main` is pushed there (b3be784). The owner's guard forbids commits to `main` of a repo with a remote, so reviewed work is merged into the local branch `develop` in the project folder; the owner moves `main` and pushes. Nothing else is pushed without the owner's word.
- **Layout change, decided by the owner (2026-12-26), to do right after task 10 is merged and while no tab has open work:** the Rust program moves into `fwd/` (`src`, `tests`, `Cargo.toml`, `Cargo.lock`, and `bin/fwd` as `fwd/fwd` or similar), the shared sample files move from `tests/fixtures` to `fixtures/` at the top, `bin/fwd-install-app` moves into `macos/`, and `bin/` goes away. Top level then: `fwd/`, `macos/`, `fixtures/`, `docs/`. Moves only, no change of logic; every path in scripts, tests, the Mac check, CLAUDE.md, README and this plan follows.
- **Layout change, the name:** the Rust program's folder is `cli/`, not `fwd/` (owner, 2026-12-26): it pairs with `macos/` and survives a change of the command name. Top level: `cli/`, `macos/`, `fixtures/`, `docs/`. The launcher becomes `cli/fwd`, the installer `macos/fwd-install-app`. The README says in its first lines that `cli/` also holds the background process that the Mac app uses.
- **Integration branch:** the guard protects `develop` too, so reviewed work is merged into the local branch `feat/next` in the project folder (not `develop` as written above).
- **Task 11 brief, additions from the task 10 review:** (1) adopted connections without polling: wait on a pidfd (Linux) and kqueue EVFILT_PROC with NOTE_EXIT (Mac, check Apple's page), then check the command line once. (2) A tunnel of a lost connection is "reconnecting" and in the journal at once; test: kill ssh, then the daemon within 60 ms. (3) Never ask, never insist: reconnect without prompts; a question means "needs login"; a refused login or a changed key ends the tries; pauses 1, 2, 5, 10, 30, 60 s, back to the start after wake or a network change; few logins at a time, one at a time per jump host. (4) "Server port taken" during a reconnect means try again; only for a new expose is it a refusal; the agreed program and "open to" stay; the probe runs again each time. (5) Sleep: compare Instant with SystemTime at every check; a jump only starts a test and never closes anything. (6) After wake or a network change show public ports as "not confirmed" until a scan has answered; close only after a second failed test about 10 s later; drop old reachability answers; ask again 15 s after "unreachable". (7) Handover: first take no new work, let a running open, close or probe end (about 5 s), then write the journal; `handover_waiting` while a login is open; if two newer clients wait, only one gets `handing_over`. (8) Idle: a host with any wanted tunnel is not idle; for an adopted connection the 5 minutes start at the adoption; the daemon's own 60 s follow the same rule. (9) Parent gone: clients may start a daemon themselves; two starts at once are safe. (10) can_take_over on the Mac: decided in one place by "is the app installed", both answers tested. Also: check_connections drops old answers, a failed test before the network is back means try again, pass on the client that pressed Stop.
- **Fixed names in the daemon:** the word `worker`, the pipe on stdin and the exit codes 0 and 1 between parent and worker never change, because after an app update a crash starts the new file under the old parent.
- **Task 12 uses Opus at high effort** (it opens public ports with nobody there). Brief additions from the task 11 review: (1) `auto_reconnect` off on one of two tunnels of a host: the connection comes back for the other, and the one that is off waits until the user connects or starts it. (2) `saved.json` keeps the agreement with its program, also "had no name"; at login a tunnel open to anyone whose program had no name does not open by itself; if nothing listens yet the saved name still counts. (3) Start at login happens once per start of the system: write down for which one it was done. (4) No network at login: the normal retry; "needs login" ends it. (5) `saved.json` must survive a power cut: write, fsync, rename; reply only after that; a newer version is never written to; a damaged one is copied before the first write. (6) Ids stay the same across restarts and never equal a new one; two saved tunnels may have the same port, the second start is refused. (7) Stop, disconnect and stop all make a saved one `not_running`, also after a crash; a saved one that does not run must not keep the daemon alive. (8) A host that left the ssh config: the tunnel stays in the list and never connects to its name as an address. (9) `start_at_login` without `saved`: `not_possible`; `saved: false` clears it; new journal fields are optional. (10) Scan time 5 to 3600 s, in use at once; a damaged settings file means the defaults.
- **Open after task 11:** on a Mac with the app and no daemon, the terminal still starts its own daemon instead of the app. Nothing of sleep, wake and network change has run on a real machine.
- **After task 11, how reconnect behaves:** lost connections and their running tunnels come back without asking anybody, with pauses 1, 2, 5, 10, 30, 60 s. "Needs login", a refused login and a changed key end the tries. A login without questions that ends silently at 30 s twice in a row becomes "needs login" (something here waits for a person, such as a key agent). With a ProxyCommand on the way, 5 failed tries in a row end it until a wake, a new network or the user. After a wake or a network change the daemon tests each connection and closes it after a second failed test 10 s later, but never one whose login somebody had to answer (`needs_somebody` in session.json; missing means yes). A tunnel whose opening ends the connection three times in a row is refused. A third config file, `ssh_config_unasked`, is in the state folder. Limits: with two or more jump hosts a window for any but the last still counts as unreachable; an ssh inside a ProxyCommand can open up to 5 windows.
- **Reconnect, accepted cost:** a server behind a ProxyCommand that is away for more than about 50 s (a reboot) stays "failed" until a wake, another network or the user. With only the terminal on Linux nothing reports another network, so there it is a wake or the user. Kept on purpose: the host shows why, and the alternative is a browser page every minute.
- **Task 12 review (2026-12-26):** saved tunnels with no agreed program stay closed at login; a public expose makes this machine scan at least every 10 s whatever the scan time says; accepted limit: when the start of the system cannot be written, a tunnel started and stopped by hand can open once more after a restart. Accepted decisions: a forward that does not run shows no program; add_host answers "taken" while a saved tunnel names that host; root programs below 1024 are hidden as system. The CLI names are saved, save, forget, start, settings.
- **Task 13 is split, one after the other in one tab.** 13a (Opus, high): everything that asks a question: dialogs that scroll, login prompts, changed host key, touch notice, add and remove host. Typed answers never reach the state, a log, a panic text or the scrollback, are cleared after use, a paste with a line break does not send, server text is marked as the server's, a new question never takes a key press meant for the last one, and Ctrl-C, a lost connection and a closed terminal cancel the login. The Checker looks at 13a's typed answers before 13b starts. 13b (Opus, medium): this machine's ports, expose dialogs (Cancel is the default, enter never opens a port to anyone), tunnels of all hosts, saved tunnels, change port, one tunnel's auto-reconnect, settings, hide keys, warnings, Q; start at login is only shown.
- **Task 13a review (2026-12-26), accepted:** the dependency `use-dev-tty` of crossterm (adds filedescriptor and thiserror), because the default reader loses a resize or holds keys back; the allocator that wipes freed memory stays. **Accepted limit:** crossterm keeps its last 128 events, so a typed answer stays in the screen's memory until about 150 more keys, and a pasted one longer; who can read that memory can also read the keys as they come. A terminal without bracketed paste sends a paste as keys, so a line break in it sends. Not tested anywhere: a password that a server accepts, a real security key.
- **Task 13b review (2026-12-26):** `expose` and `allow_anyone` gain an optional `program` (the program the client showed; missing means whatever has the port at that moment), so a yes never opens a port for a program the user did not see. A host gains an optional mark for "the ssh config also has a host of this name". ssh's own sentence when `ssh -G` fails is not built. Every key that opens a port to anyone says so in the key itself.
- **Task 15 is a fresh tab, Opus at high effort, findings only,** without earlier verdicts; the Checker then checks its findings. It must cover: (1) the code after the security review (tasks 10 to 14) with the four attackers; (2) one table of every way that opens a port: action, who agreed, to which program, where it is checked, what the screen said; (3) two and three clients at once; (4) server text on a terminal; (5) all files and sockets (rights, links, half-written, older and newer build, full disk); (6) panics: every unwrap, expect, index and thread start in the daemon; (7) a run of some hours counting threads, files, ssh processes, memory, journal size; (8) clock jumps, sleep, network changes; (9) unsafe, dependencies, what the installed files contain; (10) 10 full test runs under load, every unstable test, rules without a test; (11) the open Mac assumptions for the README. Samples only: typed answers, the yes rule, 80x24 against the design.
- **Final review, first findings (2026-12-26): the rule for "cannot tell".** Blind means: the scan of this machine failed, or the port's row is missing in a scan that may miss ports (a row without a name is not blind). A port never opens to anyone while blind if the agreement names a program. One that is open is closed after 3 blind scans in a row at the 10 s pace; the agreement is kept, the tunnel waits as `reconnecting`, and it opens again by itself for the same program at the first good scan, or becomes closed with program_changed for another one. Agreed without a name, or nothing listened: it stays open. The daemon judges with the whole scan; only what goes into the state is cut. `connect` from a command never releases tunnels that wait for the user. Stop, disconnect and stop all cancel actions that a handover holds back. A refused run keeps what was agreed.
- **Final review done (2026-12-26).** The report is `docs/review/final-review-2026-12-26.md`. Fixed after it: its findings 1 to 13, a setting never opens a port to anyone, `fwd --anyone --yes` names and sends the program, a panic in a scan counts as a failed scan, the socket is 0600, `cli/fwd` builds inside its own crate. Left on purpose: `outdated` without a scan, a check of the peer's user id, a guard for the accept and signal threads, a word after three crashes, ssh_config_trial, the unstable test idle::an_adopted_connection, tests for is_adopted and has_our_config, a host whose name shows nothing gives a blank row. The suite is green at low load; under load of 50 and more some tests still fail on their time limits. Outdated sentences in this plan: section 2 (Q asks only when tunnels are open), section 3 (the commands also include saved, save, start, forget, settings), section 5 (one pane below 80 columns, a tiny layout from 40 to 49, at least 40x12).
- **For later, from the last check before the push:** (1) the test daemon::a_log_that_cannot_be_written_does_not_end_the_daemon is unstable (assert_closed should be wait_closed). (2) `fwd expose --anyone --yes` on a port that is one of our own forwards says "the first program that comes there", but it opens at once to what the forward leads to; look for a forward with that local port first and name it.

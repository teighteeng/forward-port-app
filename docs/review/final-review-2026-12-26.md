> Written by a fresh reviewer against commit 51a5c5d. Findings 1 to 13 were fixed afterwards on `feat/next`, except the items the plan lists as left; the tests named here lived in a throwaway worktree. Section 6, the list for the Mac, is still open.

# Final review of 51a5c5d (task 15)

Findings only; no product code was changed and nothing was committed.

- "Tested": a test in `cli/tests/it/review15.rs`, `review15b.rs` or `review15c.rs` of this worktree shows it.
  Such a test FAILS where the finding is there: `cargo test --test it review15 -- --nocapture --test-threads 1` in `cli/`.
- "By reading": nobody ran it.
- The accepted limits of the plan (section 11) are not repeated.
- The program names behind the ports in r01, r02, r05, r15 and r16 come from a stand-in `ss` that the
  test puts on the daemon's PATH; everything else (daemon, ssh, sshd, ports) is real.

**In short:** 8 ways were found in which a public port opens or stays open without the agreement
that the rules ask for (findings 1 to 6, 8 and 9). They have two roots: "the scan of this machine cannot tell" is treated as
"nothing has changed", and some actions open waiting tunnels that the user did not name.
No way was found to send a typed answer to another ssh (rule b), and no port that stays open
unseen (rule c), apart from finding 1, where the screen names the wrong program.

---

# 1. Findings, ordered by harm

## 1. A local scan that is cut off or fails switches off the program check of an open public port, without a time limit
**Rule a. Tested (r01), and it happened by itself under load (r19, first run).**

What happens: a port is open to anyone for the program "first". The scan of this machine no longer
shows the port, either because the list is cut at 256 KB (`Scan::MAX_BYTES`) or because the scan fails
(it has 10 seconds). "first" ends, "second" takes the port. The public port now leads to "second",
the status stays Open and the program on the screen stays "first", for as long as the scans fail.

- Another user of this machine can cause the cut: the list is sorted by port, so about 4000
  listeners on low ports (for example on 127.0.0.77) push every higher port out of it. That user can then
  take the port when the exposed program restarts. In r01 the 4000 rows come from the stand-in
  tool, not from 4000 real listeners.
- No attacker is needed: in the first run of r19 (load about 150) scans failed for longer than 25
  seconds, and the public port gave out "second" for all that time.
- The app says "cannot check right now which program uses port ..., so it would not notice another
  one". That is a warning, not a close.

Where: `cli/src/daemon/expose.rs`, `look_behind_exposed`: `let Some(now) = here.behind else { ... continue }`;
the cut in `Scan::done`, `cli/src/proto/state.rs`.

Fix: (1) look behind the exposed ports before the list is cut, or keep the rows of exposed ports in
it always; (2) count how long a public port with an agreed program could not be checked, and after
a short limit (for example 3 scans or 30 s) close it with "cannot tell which program has the port".

## 2. A public port opens again for another program when the local scan fails at that moment
**Rule a. Tested: after a drop (r02), after a crash of the daemon (r15), and with Start (r16).**

What happens: the user agreed to "first". The connection drops (or the daemon crashes, or the user
stops a saved tunnel). "second" gets the port, and the scan of this machine fails just then. The port
opens to anyone for "second", and the screen says "first".

Where: `cli/src/daemon/probe.rs`, `open`: only `spec.has_to_see` refuses when the scan cannot tell,
and `hosts.rs:1031` sets it only for the start at login (`spec.has_to_see = run.starting`).

Fix: set it for every opening to anyone that has an agreed program (`spec.behind` is there), whoever
started it. Refuse with "cannot tell" and let the user say "open anyway".

## 3. `fwd scan <host>` opens a public tunnel that waits for the user
**Rule a. Tested (r03).**

What happens: a public tunnel with "reconnect automatically" off is stopped by a drop and waits for
the user. `fwd scan <host>`, which only lists ports, opens it to anyone. The command prints the list
of ports and nothing about the tunnel.

Where: `cli/src/cli/tunnels.rs`, `scan` sends `Connect` when the host is not connected;
`cli/src/daemon/hosts.rs`, `connect` then sets `held = false` for every tunnel of the host. The comment in
`scan` knows the problem, but covers only a connected host, as does the test
`a_scan_opens_no_tunnel_that_waits_for_the_user`. `forward` and `expose` do not do this (r17 passes).

Fix: a field in `Connect` that says whether waiting tunnels start too, and the command says no.

## 4. A start that waits for a handover runs after the stop
**Rule a. Tested (r07).**

What happens: a newer client has said hello, so the daemon keeps back `Start` (and `Expose`, `Forward`,
`ChangePort`, `AllowAnyone`, `Connect`), but runs `Stop`, `StopAll` and `Disconnect` at once. Order: Start,
Stop (answered with "done"), then the newer client leaves or a login question opens. Now the kept
Start runs, and the port opens to anyone after the user was told that it is stopped.

Where: `cli/src/daemon/handover.rs`, `hold` and `go_on`.

Fix: `Stop`, `StopAll` and `Disconnect` take the kept actions that they cover out of `held` and answer
them as cancelled.

## 5. A refused public tunnel of a program without a name forgets what was agreed
**Rule a. Tested (r05).**

What happens: an unsaved tunnel is open to anyone for a program without a name (another user's, or
root's). The connection comes back and the server refuses once (`AllowTcpForwarding no`). The user
presses "retry". By now "second", a program with a name, has the port. It opens to anyone without the
question that a changed program gets everywhere else. A saved tunnel is safe.

Where: `cli/src/daemon/hosts.rs`, `refused` removes the run and with it the watch; `saved.rs`, `agreed`
then falls back to `shown(tunnel)`, which is "no program yet, the first one counts".

Fix: keep the agreement when a run ends as refused (also "a program without a name"), or ask again.

## 6. "Reconnect" and "Log in" open public tunnels, and do not say so
**Rule a, the words. Screen tested (r20), effect tested with the same action (r03). App by reading.**

What happens: a host whose connection dropped offers "enter reconnect" (terminal) or a button
"Reconnect" (app). Both send `Connect`, which opens every waiting tunnel of the host, public ones
too. The key, the button and the message above ("Automatic reconnect is off for these tunnels.") do
not say it. In the app the button is also the default, so Return opens a port to anyone; everywhere
else Return never does. Only the row of the tunnel says "Starting it opens port 4000 ... to anyone",
and it can be out of sight (the app shows three tunnels, the terminal scrolls).

Where: `cli/src/tui/view/keys.rs`, `ports`; `cli/src/tui/words.rs`, `Connection::Dropped` and `NeedsLogin`;
`macos/Sources/ForwardPortCore/Models/HostDetail.swift`, `case .dropped` and `case .needsLogin`.

Fix: name it: "reconnect, open 1 port to anyone", and no default button then. Or connect only, and
leave public tunnels waiting for their own key.

## 7. `cli/fwd` runs code from the folder in which it is called
**Not one of the three rules, but code runs as the user. Tested (`cli/target/cargocfg`).**

What happens: when the sources changed (after every pull), `cli/fwd` calls `cargo build` in the caller's
folder. cargo reads `.cargo/config.toml` from that folder and all folders above it. A cloned project
with `rustc-wrapper = "./wrap.sh"` in it gets `wrap.sh` run. The test did this with
`fwd --ssh-config ... --state-dir ... --version`. The planned line in the shell's settings, which makes `fwd`
work from any folder, makes this the usual case.

Where: `cli/fwd`, the `cargo build` line; `macos/fwd-install-app` calls `cli/fwd` too.

Fix: `(cd -- "$CRATE" && cargo build --locked ...)`. `--locked` also stops a build with other versions than
the ones in `Cargo.lock`. A `rust-toolchain.toml` in the caller's folder is read the same way (by reading).

## 8. A stop is not remembered when the state folder cannot be written
**Rule a. Tested (r14).**

What happens: the folder becomes read-only for a while (a disk with errors, wrong rights). The user
stops a public tunnel and hears "done". `session.json` can neither be written nor deleted, so it
still says "open". Later the folder is writable again, and the daemon and its connection die (a crash,
a kill). The next daemon opens the port to anyone again. If only the daemon dies and the connection
lives, the screen shows an open port that is closed (r10), until the next scan. A full disk alone is
fine: then the file is deleted.

Where: `cli/src/daemon/journal.rs`, `write`: `let _ = fs::remove_file(&self.file)`.

Fix: when both fail, overwrite the open file in place (truncate), and if that fails too, try again
every 2 seconds and tell the user with a warning. A stop must not say "done" without a word then.

## 9. `--anyone --yes` agrees to a program that the command never names
**Rule a, the words. By reading.**

`fwd start <id> --anyone --yes` answers "another program has the port", but sends no program (`program: None`),
and `fwd expose ... --anyone --yes` does the same. So the yes counts for whatever has the port at that
moment. The terminal and the app both send what they showed.

Where: `cli/src/cli/tunnels.rs`, `start` and `expose`.

Fix: read the program from the state, send it, and print it: "port 3000 (python3) is open to anyone".

## 10. A panic in a scan thread stops all later scans
**Leads to finding 1. By reading; the parsers did not panic in 180,000 made-up texts (four tools each).**

The threads of `scan_host` and `scan_this_machine` (`cli/src/daemon/hosts.rs`) have nothing that catches a
panic. If one dies, no result comes, `Scans` stays "running" for ever, and nothing is scanned again: the
check behind public ports is off until the daemon ends, and every action that waits for a scan
waits for ever.

Fix: `catch_unwind` around the scan, with `Scan::Failed` as the result; or a guard whose `drop` sends it.

## 11. An answered stop-all can be wrong when a thread cannot start after a crash
**Rule c, very rare. By reading.** `go_on_ending` (`recovery.rs`) logs "cannot try again" when its thread
does not start, but leaves `leftovers_since` empty. Then "stop all" says that everything is closed
although an ssh from before the crash may still run. Fix: set `leftovers_since` in any case, and try
again from the main loop.

## 12. Names that cover or show nothing
**Terminal tested (r21), app by reading. Small.**

- A name may hold 900 combining marks after one letter. In the terminal this stays in its cell. macOS
  draws such marks over the lines above and below, so a program on a server could cover a
  warning in the app. Fix: keep at most 3 or 4 marks after a letter in `clean` (`cli/src/proto/text.rs`).
- U+3164, U+115F, U+1160, U+FFA0, U+2800, U+034F, U+17B4 and U+17B5 show nothing but are not in `is_invisible`. A
  program with such a name looks like none. Fix: add them.
- Right-to-left letters stay, which is right for names, but beside a port number they change the order
  that is shown. Fix in the app's sentences: put U+2068 and U+2069 around a foreign name when it is drawn.

## 13. Small ones
- **The app's question stays valid without a scan** (by reading): `PortForm.outdated` for `.thisMac` returns nil
  when the local scan is not `.done`. The terminal closes the question then. The daemon still checks the
  program, except in the case of finding 2.
- **"Open to Anyone..." in the app names the port, not the program** (by reading; `PortForm.openToAnyone`). It
  sends the right one. Say it: "It leads to python3 on this Mac."
- **`daemon.sock` has mode 0777 with umask 0** (tested, r11). The folder is 0700, so nobody else gets there. All
  other files are 0600 or 0700 with any umask. Fix: `chmod 0600` after `bind`, as a second lock. The daemon
  also never asks who is at the other end; a check of the user id (`SO_PEERCRED`, `getpeereid`) costs little.
- **`docs/mac-check/README.md` is out of date** (by reading): it says that settings, saving tunnels and
  reconnecting do not work yet, and that `fwd` "does nothing" about sleep.
- **No licence file** (by reading): the repo is public, `Cargo.toml` has no `license` and there is no `LICENSE`.
  Then nobody else may use the code. That is the owner's choice, but it should be one.

---

# 2. Every way that opens a port

E = expose, F = forward. "Agreed" is the program that is remembered with the tunnel (`Watch.behind`).
A forward only listens on 127.0.0.1 of this machine; its program is one on the server and is shown, not agreed.

| # | Action | Who agreed | To which program | Checked in the code | What the screen says | Holds? |
|---|---|---|---|---|---|---|
| 1 | New forward (key, app, `fwd forward`) | the user, now | what the scan showed; none for a typed number | `hosts.rs` forward, `scan::local::check` | port and host | yes |
| 2 | New E, server only | the user, now | not asked: only programs on the server get in | `probe.rs open`: the trial port has to be "server only", else Closed | "programs on X only" | yes |
| 3 | The trial port of 2, 4, 5 and more (random number, for a moment, may be public) | nobody | leads to `NOWHERE` | `probe.rs try_out`; if it may still be open, the connection is closed | "checking" | yes |
| 4 | New E to anyone, terminal or app | the user, now | the one shown (`ShownProgram`) | `expose.rs expose`, `probe.rs open` (`is_other`) | the dialog names it; the app names only the port (13) | not if the scan fails (2) |
| 5 | New E to anyone, `fwd expose --anyone --yes` | the user, now | whatever has the port | none before; from then on `look_behind_exposed` | nothing (9) | no |
| 6 | New E to anyone when nothing listens (r06) | the user, now | the first that comes | `Watch.behind = None`, the first counts | terminal: "the first program that comes there is meant" | yes |
| 7 | "Open to anyone" / "Open anyway" on a closed one | the user, now | the one shown | `expose.rs allow_anyone`: another name than now is refused; `probe.rs open` | names it | not if the scan fails (2) |
| 8 | The same with `fwd start --anyone --yes` | the user, now | whatever has the port | none | nothing (9) | no |
| 9 | Start of a stopped or saved one | when it was made, and now | agreed | `saved.rs agreed`, `probe.rs open` | "Starting it opens port N to anyone" | not if the scan fails (2, r16) |
| 10 | Retry of a refused one | when it was made, and now | agreed; lost for an unsaved one without a name | `hosts.rs refused`, `saved.rs agreed` | "Trying again opens ..." | no (5, r05) |
| 11 | Change port | the user, now | agreed | `hosts.rs change_port`: `agreed`, then as 9 | "Anyone who can reach X will be able to connect to the new port" | not if the scan fails (2) |
| 12 | Reconnect by itself after a drop | when it was made | agreed; without a name it stays closed if the port was free in between | `look_behind_exposed` (`!run.sent`), `probe.rs open` | "reconnecting" | no if the scan fails (2, r02) |
| 13 | Back after "the connection was closed to be sure of a port" (another tunnel's stop) | when it was made | agreed | as 12 | "reconnecting" | as 12 |
| 14 | "Reconnect" / "Log in" / "Connect" on the host | the user, for the host | agreed | `hosts.rs connect` releases all waiting ones | the key does not say it (6) | the words do not |
| 15 | `fwd scan` on a host that is not connected | nobody | agreed | as 14 | nothing | no (3, r03) |
| 16 | `fwd forward` / `fwd expose` on such a host | the user, for the new tunnel only | - | waiting ones stay held (`Run.held`) | - | yes (r17) |
| 17 | Adopt after a crash, the connection lives | when it was made | agreed; without a name it is closed | `recovery.rs find_masters`, `restore`; `Watch::adopted`; the check starts after the first scan of the server, also a failed one (10 s at most) | "not confirmed" | yes |
| 18 | Bring back after a crash, the connection is gone | when it was made, same start of the system | agreed; without a name: Closed | `recovery.rs recover` (`is_same_boot`, `was_open`), `restore` | "reconnecting" | no if the scan fails (2, r15), or after an unwritten stop (8, r14) |
| 19 | At login, once for each start of the system | "start at login", when it was saved | agreed; none or no name: stays closed | `saved.rs list_saved`, `probe.rs open` with `has_to_see` | "reconnecting", then open or closed | yes |
| 20 | Handover to a newer build | when it was made | agreed, through the journal | as 17 | "not confirmed" | yes |
| 21 | An action kept back during a handover | the user, but a later stop is ignored | agreed | `handover.rs hold`, `go_on` | "stopped" | no (4, r07) |
| 22 | A program swap behind an open public port | nobody | closes at the next scan, 10 s at most | `look_behind_exposed` | closed, names both | no if the scan fails or is cut (1, r01) |
| 23 | A server that opens "server only" to anyone after all | nobody | - | `look_at_exposed`, closed at once | "opened port N to anyone for a moment" | yes |

---

# 3. The other points

**Two and three clients (point 3).** r12: three clients, three saved public tunnels on one host, random start, stop, change
port, allow, connect, disconnect, scan and kills of the connection, then a stop of everything. Four runs with
other seeds, 20 minutes each at a load of 80 to 160, about 600 rounds: what was open was what the state showed, and nothing opened after a
stop that came last. One run stopped after 14 minutes at the check: a trial port (row 3 of the table) was open for longer
than the 5 seconds that the check waits, while the tunnel showed "checking". No finding.
r18: a yes that comes after another client changed or closed the tunnel opens only what the yes named.
No question or answer reached another client. By reading: an action names only the tunnel's id, so
a key pressed in the same moment as another client's "change port" opens the new port, which that other user (the
same person) chose.

**Text (point 4).** Control characters, escape sequences, bidirectional and zero-width marks are taken out when a
name or text is made and again when it is read (`Label`, `ForeignText`); 1000 characters, or 40 lines of 300, are the limit.
No window title is set. The clipboard gets base64 (terminal) or a cleaned text (app). The command that
removes a host key is quoted, and is not offered when cleaning changed it. Rest: finding 12.

**Files (point 5).** Rights: r11. Links: files are replaced by `rename`, so a link is replaced and never followed. Half-written:
unfinished files are deleted at the start, a damaged `session.json` closes everything, a damaged list is kept as a copy. Newer build:
left alone, and everything closes (existing tests). Older build: only version 1 exists. Full disk: nothing opens, see 8 for
the one hole. `ssh_config_trial_N` stays after a kill in the middle of "add host" (harmless, by reading).

**Panics (point 6).** Every `unwrap`, `expect`, index and thread start outside tests was read. Those left in the daemon rest on something
that the same function made sure of, or on a message that is always valid JSON. What happens when a thread dies:
- the main thread: every connection closes, the parent starts a new daemon, tunnels come back (existing test); three times in a minute: all closed;
- the thread of a connection: `catch_unwind`, its connection closes and the host shows a drop;
- a scan thread: finding 10;
- the test of a connection after a wake (`check.rs`, spawn without `catch_unwind`): that test never ends, ssh's keep-alive still finds a dead connection;
- a client's reader or writer: only that client;
- the thread that accepts clients, or the one for signals: nobody would notice. Ports stay open, and new clients hear
  "another daemon runs, but it does not answer". Nothing in them can panic today. Fix: let the main thread end (`End::Stopping`)
  when one of these two is gone, for example with a guard that sends an event when it is dropped.

**Long run (point 7).** 85 minutes, 1832 rounds, load 20 to 160: two clients, 1021 exposes opened, 2013 stops (both clients
at once), 306 logins done and 152 cancelled, 1413 server scans, the connection killed every 5th round, the daemon killed every 40th (45 times).

| | highest | at the end |
|---|---|---|
| threads of the daemon | 16 | 10 |
| open files | 16 | 12 |
| memory (RSS) | 18.7 MB | 12.0 MB |
| ssh connections / all ssh processes | 1 / 2 | 1 / 1 |
| `session.json` | 451 bytes | 198 bytes |
| files in the state folder | 9 | 9 |
| ports left open on the server | 0 at every minute | 0 |

Nothing grows. One thing to know: after three crashes in a minute the daemon closes everything and forgets what was open, as the plan says
(my kills did this four times). The next screen then shows "0 tunnels" and no word about why. A warning would be fair (small).

**Clock (point 8).** r19: forward by a year, back, and forward by 95 years with a public port open: the connection is tested
each time and stays, and a program change is still seen (when scans work, see 1). A clock that is set back during sleep
hides the sleep (`Clocks::have_jumped`); then ssh's own keep-alive finds a dead connection later. Sleep and another network: Mac list.

**Unsafe code, dependencies, installed files (point 9).** The `unsafe` blocks are calls to libc (kill, waitid, poll, kqueue, dup2,
getsockopt, getpwuid, sysctl), the wiping allocator and `raise`; all have a reason written above that fits. `kill` only goes to processes that
are not reaped yet, or that were checked by number and command line just before. All 97 packages of `Cargo.lock` were compared
with the RustSec list of 2026-12-24, on this machine: no known fault is open. `serde_json` 1.0.157, `lru` 0.18.5 and `rustix` 1.1.7
had faults this year and are at or above the repaired versions. Licences: MIT, Apache-2.0, BSL-1.0, Unlicense, Zlib, Unicode-3.0; none
asks for the source. The installed app holds the Swift program, `fwd`, the sample data and `Info.plist`; no paths or
names of the owner are copied on purpose, but a Rust release build can hold source paths with the user's name in panic texts
(by reading; check with `strings` before the app is ever given to somebody).

**macOS type check and Swift tests.** The Rust code type-checks for aarch64-apple-darwin with all targets. Swift core: 177 tests, 0 failures, 3
skipped. App target against the stand-ins: no errors.

---

# 4. Unstable tests

Ten full `cargo test` runs in a copy that nothing else touched, load 50 to 150. No run was fully green. In runs 2, 9 and 10 a unit test failed, and cargo then
does not start the integration tests, so three more runs of those were made: 10 runs of the 352 integration tests, 2 to 18 failures each.
No failure showed a port or an answer in the wrong place; all are about time. Alone, or with a load of 20, the three most frequent ones pass (3 of 3 each), and
102 tests of five modules passed together.

| Test | Failed | Cause |
|---|---|---|
| `tui::ask::a_locked_key_opens_two_hosts` | 10 of 10 | It types the passphrase before the second question is drawn. The screen rightly says "Keys from before this question do not count", and the test never types again |
| `handover::a_port_that_takes_too_long_goes_with_its_connection` | 9 of 10 | After the 4 seconds nothing of the port has opened yet, so the connection rightly stays. The test expects a new one. (The log line "its connection ends with this daemon" is not true then) |
| `tui::live::a_small_window_shows_the_whole_question_before_a_yes` | 7 of 10 | 5 and 10 second limits while the list has about 290 ports of other tests and changes all the time; keys of an old picture are dropped by design |
| `handover::a_port_that_opens_is_open_before_the_handover` | 6 of 10 | Opening takes longer than the 4 seconds, so the client hears "handover" and not the reply |
| `tui::live::a_day_of_a_public_port` | 4 of 10 | as `a_small_window...` |
| `tui::day::an_exposed_port_is_saved_and_starts_again_after_a_restart` | 4 of 10 | the same |
| `crash::stop_all_waits_for_the_end_of_a_connection_from_before` | 4 of 10 | The list of processes comes later than 2 seconds, so "stop all" says "may still run". Right, but not what the test waits for |
| `tui::day::a_port_opens_to_anyone_only_after_y` | 3 of 10 | as `a_small_window...` |
| `idle::an_adopted_connection_has_the_whole_time_again` | 3 of 10 | The idle time (a few seconds in the test) is over before the test looks |
| `tui::live::a_yes_opens_nothing_for_a_program_that_no_scan_has_seen`, `crash::an_expose_stays_open_and_is_checked_again` | 2 of 10 | time limits |
| `scan::local::tests::a_port_in_use_is_taken_and_another_one_is_offered` (unit) | 3 of 10 | Right after the listener is dropped the port is still taken. Most likely another test starts a program at that moment and its copy of the socket lives until `exec` (not proven). Try for a moment, not once |
| once each: 20 others in `crash`, `logins`, `exposes`, `saved`, `scan_tools`, `check`, `reconnect`, `tunnels`, `tui` | 1 of 10 | slow `ps`, `ss` or login. Two in `logins` show that a question without a known asker becomes "the server says", which is the safe side |

Fixes: wait for the question before typing; give the terminal tests their own list of ports (a stand-in `ss`); scale the limits
with one factor from the environment; run the lib tests with `--no-fail-fast`, so that one of them does not hide the rest.

---

# 5. Rules without a test that fails without them

15 protections were taken out one at a time in a copy, and the matching test modules run. A failure counted only when it came again alone, and went away without the change.

| Taken out | Noticed by |
|---|---|
| A tunnel without a name whose program was gone **during a drop** counts as changed (`look_behind_exposed`, `!run.sent`, `was_gone`) | **no test** (108 unit tests and `exposes`, `reconnect`, `saved`, `crash`, `check`) |
| `session.json` is deleted when it cannot be written (`journal.rs write`) | **no test** (`crash`, `saved`, `daemon`, unit tests). This is what keeps a full disk from bringing a stopped port back |
| After an adoption, no program check before the first server scan (`is_adopted`) | **no test** (`crash`, unit tests). It guards a needless close, not an opening |
| Only an ssh with our config may ask (`has_our_config`) | a unit test only; no real login test (`logins` stays green) |
| `has_to_see` at login | `saved` |
| A public port is checked every 10 seconds at least | `saved` |
| A port that was closing does not come back | `crash` |
| Only in the same start of the system | `crash`, `saved` |
| Actions wait during a handover | `handover` |
| The state folder must not be open to others | `daemon` |
| No name after a crash: stays closed; no name and gone: closed | `crash`, `exposes` |
| Another program than agreed: stays closed | `exposes` |
| A stop cancels at once while another one opens | `exposes` |
| A connection with an open trial port is not adopted | `crash` |

By reading, no test covers these at all:
- the findings above (r01 to r03, r05, r07, r14 to r16 can be taken over as tests);
- a scan of this machine that fails or is cut while a public port is open;
- a thread that dies (scan, writer, accept) while something is open;
- a stop during a handover;
- the peer or the owner of the state folder;
- that "reconnect", "log in" and "connect" say what they open;
- `cli/fwd` and `macos/fwd-install-app`: nothing tests either script.

---

# 6. For the Mac (nobody has checked these; for the README)

The app and macOS:
1. Return never presses "Open to Anyone", "Trust and Connect" or "Reconnect" with a public tunnel. SwiftUI's default button and
   the focus decide this, and only sample data has been planned for it.
2. A login window comes to the front from an app without a Dock icon, takes the keyboard, and the one-second pause starts
   when it really has it (`windowDidBecomeKey`).
3. `SecureField` in a window of such an app switches on secure input, and typed text does not stay in the undo history.
4. The daemon that the app starts outlives Quit, a logout and an app update, and is not ended with the app's group.
5. The Local Network permission counts for the `fwd` inside the app and for the `ssh` that it starts, also after an ad hoc signed update.
6. `SMAppService` really opens the app at login, and a tunnel with "start at login" then opens once.
7. `didWakeNotification` comes, `NWPathMonitor` reports the first network and changes, and the pauses of 5 and 2 seconds are long enough.
8. The popover closes on a click outside, and does not reopen from the same click.
9. The installer: `readlink -f` (macOS 12.3 or later), `plutil -extract ... raw`, `codesign --deep --verify`, `mv` of a running app's folder.
10. `pgrep -f` with the app's path finds a running app (the path has a space).

`fwd` and macOS:
11. `lsof` and `netstat` give the forms that the parsers know, within 10 seconds on a busy Mac. If `lsof` hangs, finding 1 applies.
12. Two programs on one port: a program on 127.0.0.1:3000 beside one on *:3000. macOS allows more of this than Linux. Which one
    does ssh reach, and which one does the screen name? Also with two users.
13. The socket path limit (104 bytes) with a long home folder.
14. kqueue `NOTE_EXIT` for a process that is not a child (an adopted ssh).
15. `LOCAL_PEERPID` for the askpass helper, and `ps -A -ww -o args=` shows the whole command line.
16. `kern.bootsessionuuid` changes with each start of the system and not with sleep.
17. `Instant` stands still during sleep, so that the wake is noticed without the app.
18. The Mac's own ssh: its texts for passwords, passphrases (also "from the keychain"), changed keys, and `SSH_ASKPASS_REQUIRE=force`.
19. A crash of the daemon while the Mac sleeps, then a wake: adopted or closed, and shown.
20. Fast user switching: the second user cannot reach the socket, and can take a port of the first one's exposed program (finding 1).
21. Clipboard: `pbcopy` from the terminal version, and OSC 52 in Terminal.app and iTerm2.
22. `fsync` of a folder on APFS and on a network home folder.
23. 30 minutes with the lid closed and a public port open: what is open on the server afterwards, and what does the app say.

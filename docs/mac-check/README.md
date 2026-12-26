# Try the menu bar app on the Mac: 5 minutes first

A script builds the app, tells you what to click and saves what it finds. In Terminal, in the
project folder:

```
macos/mac-check.sh --quick
```

It takes about 5 minutes, plus a few more for the first build:

1. **Build and install.** The app has never been compiled before. If the build fails, the check
   ends here, and the result file is already useful.
2. **The icon and the window.** Does the window list your hosts? macOS may ask for the Local
   Network permission when the list opens.
3. **One Return key, in Sample Data.** The most important question: Return on "Open to Anyone…"
   must close the question and send nothing.
4. **One real server** (optional): connect, open one of its web pages through the app, stop.
5. **Quit**, and the result file.

Then go to [After it](#after-it).

**It is your real app.** It reads the host names in `~/.ssh/config` and in the files that it
includes, and lists them. A host that is missing from the list is a finding. "No hosts yet" is
right only if the config is missing or names no host.

**Opening the list makes one short connection to each host,** without a login, to see whether it
is reachable. macOS may ask for the Local Network permission at that moment: click Allow. Wait a
minute with the window open before you trust an "Unreachable" from before that. A host that goes
through another host is not checked. The app logs in only after you click a host or Connect, or
start a tunnel. The app writes `hosts.json` in its state folder, `~/.local/state/fwd`.

## What does not work yet

- **This Mac's ports:** the app lists them with the Mac's own tools, which has never run on a
  Mac. The list still shows system services too. Exposing a port is not part of this check.
- **Logins with a question** (a password, a passphrase, a code, or a server that ssh does not
  know yet): the app can ask now, in a window of its own, but this has never run on a Mac. In
  the first check, click Cancel if such a window opens, and do not type a real password.
- **Changing a setting**, except "Open Forward Port at login", which works already.
- **Saving a tunnel**, starting it at login, and connecting again after sleep or a lost network.

The app says so when you try one of these, and nothing changes. Sample Data shows how most of
them will look: click the gear, then Sample Data.

## Before you start

1. **Xcode** is installed, and you opened it once and accepted its questions.
2. **Rust** is installed: `cargo --version` answers in Terminal.
3. **A signing certificate** (free, optional). In Xcode: Settings, Accounts, add your Apple
   Account, Manage Certificates, "+", Apple Development. With it, macOS should remember the
   permissions you give the app. Without it the script still works and says "ad hoc".

## Every try starts with the installer

`macos/fwd-install-app` builds the app and puts a copy of the terminal program `fwd` in it, so
both are the same build. The check below runs it for you. For any other try, run it yourself
first. For this check, do not use the copy that Run in Xcode starts: the check looks at the
installed one.

## While it runs

- The first build takes a few minutes. If macOS asks whether `codesign` may use a key, enter
  your Mac password and choose Always Allow.
- Then follow the lines that start with `>>`. Open the app with a double-click in Finder, as
  the script says. An app opened from Terminal gets Terminal's settings, and the check would
  prove nothing.
- Do not start `fwd` in Terminal at the same time. The app would use that one, and macOS would
  count its connections as Terminal's.
- If something looks wrong, answer `n`. Where the script then asks what you saw, leave out the
  names of your servers.

## The long check, later

```
macos/mac-check.sh
```

About 20 minutes, without logging in to a real server. It looks at every screen in Sample Data, and also asks
you to:

- **Turn "Open Forward Port at login" on**, look for it in System Settings, and turn it off again.
  This setting is real. You do not have to log out.
- **Look at the windows** (optional, about 12 minutes more): logins, the changed host key, the
  question before Quit, the settings and Add Host. They are sample data: type only made-up words
  there, never a real password.
- **Click "Run Check"**, which starts a small helper. If a window asks before Quit, click Keep
  Running or Quit Anyway.

| Check | Why |
|---|---|
| The app compiles and is signed (both checks) | It was written on Linux, where only its spelling can be checked |
| The icon shows, and the window opens with your hosts (both checks) | Same |
| The icon changes between its three states, and the window closes | Same |
| The screens in Sample Data: a host with its tunnels, both lists of ports, the Tunnels screen, no text cut off | They were never drawn before, only read as text |
| **Return on "Open to Anyone…" cancels** (both checks) | The most important question. If "This is sample data, so nothing was sent." shows, Return pressed the wrong button, and with a real server the port would open to anyone |
| **Return on "New host key" cancels** (optional part) | As important. If "This is sample data, so nothing was sent." shows, Return trusted a server that nobody has checked |
| The login windows: in front of other apps, also of one in full screen, ready to type and paste, closed by Escape (optional part) | The app has no Dock icon, so macOS does not bring its windows to the front by itself |
| "Open Forward Port at login" shows in System Settings, and is gone after you turn it off | macOS keeps this setting, and only a real, signed app can ask for it |
| In the sample settings, a change that is not made goes back by itself (optional part) | The window must never show a value that the background program does not have |
| Add Host: the typed text stays after a mistake, and the file list gives only a path (optional part) | The app never opens your key files |
| A wrong port number gets a message that stays | Return and the text field work together in a way only a Mac shows |
| The Swift tests run on the Mac | The first run of the Mac's own code for sockets and for starting `fwd` |
| One real server: connect, forward a port, open it, stop it (optional part of the quick check) | On Linux this ran only against a test server on the same machine |
| Whether macOS asks for the Local Network permission (both checks) | macOS asks before an app may reach a server in your home or office network. Without the permission, that server looks unreachable |
| The app starts its `fwd` (both checks) | On Linux only stand-in programs were started this way |
| That `fwd` still runs right after Quit (both checks) | Tunnels must be able to outlive the app. With no host connected it ends by itself after about a minute |
| Which `PATH` and `SSH_AUTH_SOCK` the app gets | `PATH` lists the folders where programs are found, `SSH_AUTH_SOCK` leads to your SSH keys. The plan assumes a Mac app gets less than Terminal does |
| A small helper (`sleep`) still runs after Quit | "Keep Running" needs the background program to outlive the app. The script stops this helper at the end |
| The Rust tests, if you say yes | macOS has another version of ssh than the Linux machine |

**Not checked yet:**

- **Whether the app really opens after a login**, and without a window. See it at your next
  login if you leave the setting on.
- **What happens after sleep or on another network.** The app notices both, but `fwd` does
  nothing about them yet.

## After it

1. The result is a new file in this folder, `result-<date>.txt`. Open it and read it once:
   your name, the Mac's name, addresses and your home folder are replaced in it. The names of
   your servers are not in it, unless you typed one in an answer.
2. Copy all of its text and paste it into the "Forward Port App" session.

The file stays on the Mac. Do not sync anything back.

## Remove the app

First turn off "Open Forward Port at login" in the app's settings (Command-comma). Otherwise
macOS may keep an entry for an app that is gone. If you have deleted the app already, remove the
entry in System Settings, General, Login Items.

`fwd` keeps every host connected after Quit, also without a tunnel. So disconnect them first: open
the host, click the three dots, then Disconnect. Then quit the app from its menu, and `fwd` ends
by itself after about a minute. Only if `fwd` is still there after two minutes, end it in Terminal:

```
pkill -U "$(id -u)" -f 'Forward Port.app/Contents/Helpers/fwd '
```

Then delete "Forward Port" from the Applications folder in your home folder. `fwd` keeps its
logs and its connection files in `~/.local/state/fwd`; you can delete that folder too.

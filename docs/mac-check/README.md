# Try the menu bar app on the Mac, about 20 minutes

A script builds the app, then tells you what to click and saves what it finds. This is the
first time the app is compiled at all, so a failed build is a useful result too.

The app starts its real background program, `fwd`. This version of it reads no hosts yet and
opens no connection. So "No hosts yet" is expected, although the app says that it looked in
`~/.ssh/config`. To see the app with hosts, click the gear, then Sample Data. There you can
open hosts, ports, menus and tunnels. Nothing in it is real, and nothing is sent.

The script also offers to look at the login windows, the changed host key, the question before
Quit, the settings and Add Host. That is optional and takes about 12 minutes more. They are
sample data too: type only made-up words there, never a real password.

One setting is real: the script asks you to turn on "Open Forward Port at login", to look for it
in System Settings, and to turn it off again. You do not have to log out.

## Before you start

1. **Xcode** is installed, and you opened it once and accepted its questions.
2. **Rust** is installed: `cargo --version` answers in Terminal.
3. **A signing certificate** (free, optional). In Xcode: Settings, Accounts, add your Apple
   Account, Manage Certificates, "+", Apple Development. With it, macOS should remember the
   permissions you give the app. Without it the script still works and says "ad hoc".

## Every try starts with the installer

`bin/fwd-install-app` builds the app and puts a copy of the terminal program `fwd` in it, so
both are the same build. The check below runs it for you. For any other try, run it yourself
first, and do not start the app from Xcode.

## Run it

In Terminal, in the project folder:

```
macos/mac-check.sh
```

- The first build takes a few minutes. If macOS asks whether `codesign` may use a key, enter
  your Mac password and choose Always Allow.
- Then follow the lines that start with `>>`. Open the app with a double-click in Finder, as
  the script says. An app opened from Terminal gets Terminal's settings, and the check would
  prove nothing.
- At the end the script asks you to quit the app. If a window asks first, click Keep Running or
  Quit Anyway.
- If something looks wrong, answer `n` and write what you saw.

## What it checks

| Check | Why |
|---|---|
| The app compiles and is signed | It was written on Linux, where only its spelling can be checked |
| The icon shows, changes between its three states, and the window opens and closes | Same |
| The screens in Sample Data: a host with its tunnels, both lists of ports, the Tunnels screen, no text cut off | They were never drawn before, only read as text |
| **Return on "Open to Anyone…" cancels** | The most important question. If "This is sample data, so nothing was sent." shows, Return pressed the wrong button, and with a real server the port would open to anyone |
| **Return on "New host key" cancels** (optional part) | As important. If "This is sample data, so nothing was sent." shows, Return trusted a server that nobody has checked |
| The login windows: in front of other apps, also of one in full screen, ready to type and paste, closed by Escape (optional part) | The app has no Dock icon, so macOS does not bring its windows to the front by itself |
| "Open Forward Port at login" shows in System Settings, and is gone after you turn it off | macOS keeps this setting, and only a real, signed app can ask for it |
| In the sample settings, a change that is not made goes back by itself (optional part) | The window must never show a value that the background program does not have |
| Add Host: the typed text stays after a mistake, and the file list gives only a path (optional part) | The app never opens your key files |
| A wrong port number gets a message that stays | Return and the text field work together in a way only a Mac shows |
| The Swift tests run on the Mac | The first run of the Mac's own code for sockets and for starting `fwd` |
| The app starts its `fwd` | On Linux only stand-in programs were started this way |
| That `fwd` still runs right after Quit | Tunnels must be able to outlive the app. With no tunnels it ends by itself after about a minute |
| Which `PATH` and `SSH_AUTH_SOCK` the app gets | `PATH` lists the folders where programs are found, `SSH_AUTH_SOCK` leads to your SSH keys. The plan assumes a Mac app gets less than Terminal does |
| A small helper (`sleep`) still runs after Quit | "Keep Running" needs the background program to outlive the app. The script stops this helper at the end |
| The Rust tests, if you say yes | macOS has another version of ssh than the Linux machine |

**Not checked yet:**

- **The Local Network permission** (macOS asks before an app may reach a server in your home).
  It needs a `fwd` that can connect, so it comes with a later task.
- **Whether the app really opens after a login**, and without a window. See it at your next
  login if you leave the setting on.
- **What happens after sleep or on another network.** It needs a real connection too.

## After it

1. The result is a new file in this folder, `result-<date>.txt`. Open it and read it once:
   your name, the Mac's name, addresses and your home folder are replaced in it.
2. Copy all of its text and paste it into the "Forward Port App" session.

The file stays on the Mac. Do not sync anything back.

## Remove the app

First turn off "Open Forward Port at login" in the app's settings (Command-comma). Otherwise
macOS may keep an entry for an app that is gone. If you have deleted the app already, remove the
entry in System Settings, General, Login Items.

`fwd` ends by itself about a minute after Quit when it has no tunnels. Quit the app from its
menu before you delete it. Only if `fwd` is still there after two minutes, end it in Terminal:

```
pkill -U "$(id -u)" -f 'Forward Port.app/Contents/Helpers/fwd '
```

Then delete "Forward Port" from the Applications folder in your home folder. `fwd` keeps its
log and its connection file in `~/.local/state/fwd`; you can delete that folder too.

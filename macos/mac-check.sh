#!/usr/bin/env bash
# Mac only: the checks nobody can do on Linux. Asks the owner to click through a few steps
# and saves the results in docs/mac-check/, with names and addresses hidden. It cannot hide the
# names of the owner's servers, because it does not know them: see ask_plain and pick.
# With --quick: the build, the icon, one Return key and one real server, about 5 minutes.
# Checklist: docs/mac-check/README.md. Works with Bash 3.2, the Mac's version.
set -uo pipefail
unset CDPATH # cd would take ROOT from there
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$HOME/Applications/Forward Port.app"
HELPER="/bin/sleep 900" # as in MacCheck.swift
RESULT=
TMP=
helper_pid=
picked_xcode=
# The Command Line Tools alone have no XCTest and may not build the app. Use Xcode if it is
# there, for this script only.
XCODE=/Applications/Xcode.app

# --- hiding names and addresses ---------------------------------------------------------

# One sed rule that replaces a whole word in any letter case, run twice because two words can
# share a border. The case is spelled out ([Jj][Aa]...): not every sed has a flag for it.
word_rule() {
  local escaped
  [ "${#1}" -ge 2 ] || return 0
  escaped="$(printf '%s\n' "$1" | sed 's/[][\.*^$+?(){}|/]/\\&/g' | LC_ALL=C awk '{
    for (i = 1; i <= length($0); i++) {
      c = substr($0, i, 1)
      printf "%s", (c ~ /[A-Za-z]/) ? "[" toupper(c) tolower(c) "]" : c
    }
  }')"
  printf 's/(^|[^A-Za-z0-9])%s([^A-Za-z0-9]|$)/\\1%s\\2/g\n' "$escaped" "$2" "$escaped" "$2"
}

make_hide_rules() {
  local name home hex='[0-9A-Fa-f]'
  home="$(printf '%s' "$HOME" | sed 's/[][\.*^$+?(){}|/]/\\&/g')"
  printf 's/%s/~/g\n' "$home"
  # Signing names hold the owner's name or mail address.
  printf '%s\n' 's/(Apple Development|Developer ID Application|Apple Distribution): [^"]*/\1: <name>/g' \
    's/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+/<user>@<host>/g'
  {
    hostname
    hostname -s
    scutil --get ComputerName
    scutil --get LocalHostName
    scutil --get HostName
  } 2>/dev/null | while IFS= read -r name; do
    word_rule "$name" '<host>'
  done
  # The full name, the user name, then each word of the full name alone.
  { id -F; id -un; id -F | tr -s " .,'-" '\n'; } 2>/dev/null |
    while IFS= read -r name; do word_rule "$name" '<user>'; done
  printf '%s\n' \
    "s/(^|[^0-9A-Za-z:])($hex{1,4}:){7}$hex{1,4}/\\1<address>/g" \
    "s/(^|[^0-9A-Za-z:])($hex{1,4}:){1,6}(:$hex{1,4}){1,6}/\\1<address>/g" \
    "s/(^|[^0-9A-Za-z:])($hex{2}[:-]){5}$hex{2}/\\1<address>/g" \
    's/(^|[^0-9.])[0-9]{1,3}(\.[0-9]{1,3}){3}/\1<address>/g'
}

# Byte by byte: the Mac's sed stops at bytes that are no valid text in the user's language.
hide() { LC_ALL=C sed -E -f "$TMP/hide.sed"; }

# --- output -----------------------------------------------------------------------------

die() { printf 'mac-check: %s\n' "$*" >&2; exit 1; }
# To the screen and the result file. Only hidden text reaches the file.
note() { printf '%s\n' "$*" | hide | tee -a "$RESULT"; }
title() { note ""; note "## $*"; }
attach() { # file, title
  { printf -- '--- %s\n' "$2"; head -n 1500 "$1"; printf -- '--- end\n'; } | hide >>"$RESULT"
}
yes_or_no() { # question: 0 is yes, 1 is no, 2 is no answer
  local answer=''
  while :; do
    printf '\n>> %s [y/n] ' "$1"
    IFS= read -r answer || return 2
    case "$answer" in
      y | Y | yes) return 0 ;;
      n | N | no) return 1 ;;
    esac
  done
}
ask() { # question: records yes, no with a comment, or no answer
  local comment=''
  yes_or_no "$1"
  case $? in
    0) note "$1 -> yes"; return 0 ;;
    1)
      printf '   What did you see? (one line without names of your servers, or just Enter) '
      IFS= read -r comment || comment=
      note "$1 -> NO. $comment" ;;
    *) note "$1 -> no answer" ;;
  esac
  return 1
}
# For screens with the owner's own hosts. Only our words reach the file, nothing that is typed.
ask_plain() { # question
  yes_or_no "$1"
  case $? in
    0) note "$1 -> yes"; return 0 ;;
    1) note "$1 -> NO" ;;
    *) note "$1 -> no answer" ;;
  esac
  return 1
}
# As ask_plain, with more answers than two. The number is in $picked, 0 without an answer.
pick() { # question, answers
  local question="$1" answer='' text number=0
  shift
  picked=0
  printf '\n>> %s\n' "$question"
  for text in "$@"; do
    number=$((number + 1))
    printf '   %s. %s\n' "$number" "$text"
  done
  while :; do
    printf '   Type the number: '
    IFS= read -r answer || { note "$question -> no answer"; return 1; }
    number=0
    for text in "$@"; do
      number=$((number + 1))
      if [ "$answer" = "$number" ]; then
        picked="$number"
        note "$question -> $text"
        return 0
      fi
    done
  done
}
wait_enter() { printf '\n>> %s Then press Enter. ' "$1"; IFS= read -r _; }

# --- helpers ----------------------------------------------------------------------------

plist() { /usr/bin/plutil -extract "$1" raw -o - "$2" 2>/dev/null; }
app_runs() { pgrep -U "$(id -u)" -f "$APP/Contents/MacOS/" >/dev/null 2>&1; }
helper_runs() { [ -n "$helper_pid" ] && [ "$(ps -o command= -p "$helper_pid" 2>/dev/null)" = "$HELPER" ]; }
daemon_runs() { pgrep -U "$(id -u)" -f "$APP/Contents/Helpers/fwd " >/dev/null 2>&1; }
field() { sed -n "s/^$1=//p" "$report" | head -n 1; }

finish() {
  ! helper_runs || kill "$helper_pid"
  if [ -n "${report:-}" ]; then
    rm -f -- "$report"
    rmdir -- "$(dirname -- "$report")" 2>/dev/null
  fi
  [ -z "$TMP" ] || rm -rf -- "$TMP"
  [ -z "$RESULT" ] || printf '\nSaved: %s\nOpen it, copy all of its text and paste it into the "Forward Port App" session.\n' \
    "docs/mac-check/$(basename -- "$RESULT")"
}

# --- steps ------------------------------------------------------------------------------

machine() {
  title "This Mac"
  [ -z "$picked_xcode" ] || note "The Command Line Tools are active, so this check uses $XCODE"
  note "macOS $(sw_vers -productVersion) ($(sw_vers -buildVersion)), $(uname -m)"
  note "$(xcodebuild -version 2>&1 | head -n 2 | tr '\n' ' ')"
  note "$(swift --version 2>/dev/null | head -n 1)"
  note "$(cd -- "$ROOT/cli" && cargo --version 2>&1 | head -n 1)"
  note "$(ssh -V 2>&1)"
}

# How this Mac's own tools list its ports. Runs by itself, before the build. Only the form of
# each line is kept: digits become 9, letters a. No name, address or port number.
form() { # "netstat" or "lsof"
  LC_ALL=C awk -v kind="$1" '
    function form(word,  start) {
      if (word ~ /^(tcp|tcp4|tcp6|tcp46|[A-Z][A-Z_]*(_[12])?|TST=[A-Z]+|IPv4|IPv6)$/) return word
      if (match(word, /^127\.0\.0\.1[.:]/)) start = "loopback4"
      else if (match(word, /^\[?::1\]?[.:]/)) start = "loopback6"
      if (start != "") word = substr(word, RLENGTH)
      gsub(/[^ -~]/, "?", word); gsub(/[0-9]+/, "9", word); gsub(/[A-Za-z]+/, "a", word)
      return start word
    }
    kind == "netstat" && /^(Active|Proto) / { print; next }
    kind == "netstat" && /^tcp/ {
      line = NF " words:"
      for (i = 1; i <= NF && i <= 6; i++) if (i != 2 && i != 3) line = line " " form($i)
      print line; next
    }
    kind == "netstat" { print "another line: " form($1); next }
    /^c/ {
      name = substr($0, 2)
      print "c" (name ~ / / ? " space" : "") (name ~ /\\/ ? " backslash" : "") (length(name) > 15 ? " long" : "")
      next
    }
    /^[tnT]/ { word = substr($0, 2); print substr($0, 1, 1) form(word); next }
    { print substr($0, 1, 1) }' | LC_ALL=C sort | uniq -c
}

scan_tools() {
  title "How this Mac lists its ports"
  note "uname -s: $(uname -s)"
  local lsof_fields='-w -nP -iTCP -sTCP:LISTEN -FpcftnT' status name TIMEFORMAT='%R s'
  run_tool() { # name, command
    name="$1"; shift
    { time "$@" >"$TMP/$name.out" 2>"$TMP/$name.err"; } 2>"$TMP/$name.time"
    status=$?
    note "$*: exit $status, $(cat "$TMP/$name.time"), $(wc -l <"$TMP/$name.out" | tr -d ' ') lines, errors: $(head -n 1 "$TMP/$name.err" | cut -c 1-80)"
  }
  run_tool long netstat -anl -p tcp
  run_tool short netstat -an -p tcp
  run_tool pid netstat -anlv -p tcp
  # shellcheck disable=SC2086
  run_tool lsof lsof $lsof_fields
  run_tool none lsof -w -nP -iTCP:1 -sTCP:LISTEN -FpcftnT
  for name in long short; do form netstat <"$TMP/$name.out" >"$TMP/$name.form"; attach "$TMP/$name.form" "netstat, $name addresses"; done
  form lsof <"$TMP/lsof.out" >"$TMP/lsof.form"; attach "$TMP/lsof.form" "lsof"
  note "netstat -v: $(grep '^Proto' "$TMP/pid.out")"
  note "netstat -v, listening rows with a program and its number: $(LC_ALL=C awk '$6 == "LISTEN" { n++; for (i = 1; i <= 6; i++) $i = ""; if ($0 ~ /[^ :]:[0-9]+( |$)/) with++ } END { print with + 0 " of " n + 0 }' "$TMP/pid.out")"
  LC_ALL=C awk '$6 == "LISTEN" { sub(/.*\./, "", $4); print $4 }' "$TMP/long.out" | sort -u >"$TMP/all.ports"
  LC_ALL=C sed -n 's/^n.*://p' "$TMP/lsof.out" | sort -u >"$TMP/my.ports"
  note "Listening ports that both show: $(comm -12 "$TMP/all.ports" "$TMP/my.ports" | wc -l | tr -d ' ')"
  note "Only netstat (programs of others): $(comm -23 "$TMP/all.ports" "$TMP/my.ports" | wc -l | tr -d ' ')"
  note "Only lsof (should be 0): $(comm -13 "$TMP/all.ports" "$TMP/my.ports" | wc -l | tr -d ' ')"
}

build() {
  title "Build and sign"
  printf 'Building, this can take a few minutes the first time...\n'
  if ! "$ROOT/macos/fwd-install-app" >"$TMP/build.txt" 2>&1; then
    note "FAILED: the app was not built or not installed"
    tail -n 30 "$TMP/build.txt"
    attach "$TMP/build.txt" "output of macos/fwd-install-app"
    return 1
  fi
  note "App built and installed: yes"
  grep 'warning:' "$TMP/build.txt" | sort -u >"$TMP/warnings.txt"
  [ ! -s "$TMP/warnings.txt" ] || attach "$TMP/warnings.txt" "compiler warnings"

  local details signature=unknown build answer
  details="$(codesign -dvv "$APP" 2>&1)"
  case "$details" in
    *"Authority=Apple Development"*) signature="Apple Development certificate" ;;
    *"Signature=adhoc"*) signature="ad hoc, no certificate" ;;
  esac
  note "Signature: $signature"
  if codesign --verify --deep --strict "$APP" 2>"$TMP/verify.txt"; then
    note "Signature is valid: yes"
  else
    note "Signature is valid: NO"
    attach "$TMP/verify.txt" "output of codesign"
  fi
  build="$(plist CFBundleVersion "$APP/Contents/Info.plist")"
  answer="$("$APP/Contents/Helpers/fwd" --version 2>&1)"
  case "$answer" in
    *"(build $build)") note "The fwd inside the app runs and has the app's build number: yes ($build)" ;;
    *) note "The fwd inside the app runs and has the app's build number: NO ($build, $answer)" ;;
  esac
}

core_tests() {
  title "Tests of the shared Swift code"
  printf 'Running, about a minute...\n'
  if swift test --package-path "$ROOT/macos" --scratch-path "$ROOT/macos/target/swift-macos" \
    >"$TMP/tests.txt" 2>&1; then
    note "Passed: yes"
  else
    note "Passed: NO"
    attach "$TMP/tests.txt" "output of swift test"
  fi
}

# Both checks start with this.
first_look() {
  title "The app on screen"
  # Not opened from here: an app opened from Terminal gets Terminal's environment.
  open -R "$APP"
  wait_enter "Finder shows \"Forward Port\". Double-click it."
  if app_runs; then note "The app runs: yes"; else note "The app runs: NO"; fi
  ask "Is there a new icon in the menu bar, a line with an arrow?" || return 1
  printf '\nThe window lists your hosts and makes one short connection to each, without a login. macOS\n'
  printf 'may ask right then whether Forward Port may find devices on your local network: click\n'
  printf 'Allow. If the window has closed, click the icon again.\n'
  ask "Click the icon. Does a window open under it?" || return 1
  if daemon_runs; then
    note "The app started its fwd: yes"
  else
    note "The app started its fwd: NO"
    ask "Does the window say why?"
  fi
}

your_hosts() {
  printf '\nThe window lists the names on the "Host" lines of ~/.ssh/config. It leaves out names with\n'
  printf '* or ?. It also reads the files that the config includes.\n'
  pick "What does the window show?" "My hosts" \
    "\"No hosts yet\", and I have no names on Host lines in those files" \
    "\"No hosts yet\", but those files have names on Host lines" \
    "Some of my hosts, others are missing" "Something else" || return 1
  case "$picked" in 1 | 4) ;; *) return 1 ;; esac
  pick "Did macOS ask about devices on your local network?" "No, it did not ask" \
    "Yes, and I clicked Allow" "Yes, and I clicked Don't Allow"
  # fwd keeps every answer for a minute, so one from before Allow still says "Unreachable".
  [ "$picked" -ne 2 ] || wait_enter "Wait a minute with the window open."
  ask_plain "Click the icon again if the window has closed. Do the hosts say \"Reachable\" or \"Unreachable\", as you would expect? (One that goes through another host says \"Not checked\".)"
}

return_cancels() {
  ask "In that list, click the small arrow beside Expose at port 4000, then \"Open to Anyone...\". A question opens under the port. Press Return. Does the question close WITHOUT the line \"This is sample data, so nothing was sent.\"? (If that line shows, answer n.)"
}

# --- the quick check --------------------------------------------------------------------

quick_sample() {
  title "Return on Open to Anyone, in Sample Data"
  printf '\nThis part uses made-up hosts. Nothing in it is real, and nothing is sent.\n'
  printf 'The window closes when you come back here. Click the icon: it opens where you left it.\n'
  if ask "Click the gear at the bottom right, then Sample Data, then Main. Is there a yellow \"Sample data\" line and a list of hosts?" &&
    ask "Click the first host, atlas-staging, then \"This Mac's Ports\". Is there a list of ports, with port 4000 in it?"; then
    printf '\nThe next question is the most important one.\n'
    return_cancels
  fi
  ask "Click Leave Sample Data. Is the yellow line gone?"
}

# Nothing here may record the host or the port, so only ask_plain and pick.
real_server() {
  title "One real server"
  printf '\n>> Try one real server too? Optional, about 2 minutes. [y/n] '
  local answer=''
  IFS= read -r answer
  case "$answer" in
    y | Y | yes) ;;
    *) note "Skipped"; return 0 ;;
  esac
  printf '\nPick a server that you have used from Terminal before, where "ssh <name>" asks for nothing.\n'
  printf 'It should have a web page on a port from 1024 up. The app logs in with your key and runs one\n'
  printf 'small command there, which lists the open ports. It changes nothing on the server.\n'
  printf 'This file never gets its name or its port: do not type them here.\n'
  printf 'If a window asks for a password or anything else, click Cancel there: this first check needs no password.\n'
  wait_enter "Click the menu bar icon, then that host, then Connect. If macOS asks now whether Forward Port may find devices on your local network, click Allow."
  pick "Did macOS ask about devices on your local network just now?" "No, it did not ask" \
    "Yes, and I clicked Allow" "Yes, and I clicked Don't Allow"
  ask_plain "Is that server in the same network as this Mac, for example at home?"
  # The daemon starts the login shell with its profile, so macOS may ask in Forward Port's name.
  pick "Did macOS ask anything else, for example about a folder?" "No" \
    "Yes, about a folder" "Yes, about something else"
  if ! ask_plain "Does the top right of the page say \"Connected\"? (If it says \"Unreachable\", click Try Again once first.)"; then
    pick "What does it say there?" "Needs login" "Unreachable" "Cannot connect" "Blocked" \
      "Connecting, for more than half a minute" "A window asked for a password or something else" \
      "Something else"
    [ "$picked" -ne 5 ] || printf '\nClick Cancel on that page.\n'
    [ "$picked" -ne 6 ] || printf '\nClick Cancel in that window.\n'
    return 1
  fi
  pick "What is below \"Server Ports\"?" "A list of ports" \
    "Two fields to type a port number" "Something else"
  pick "Click \"This Mac's Ports\". What is below it?" "A list of ports" \
    "Two fields to type a port number" "Something else"
  printf '\nClick \"Server Ports\" again.\n'
  if ask_plain "Click Forward beside the port of the web page. (With two fields: type its number in both, then click Forward. If this Mac uses that port already, take the free one the app offers.) Does a line with \"Listening\" show under the host's name?"; then
    ask_plain "Click the small arrow beside Stop on that line, then \"Open in Browser\". Does the server's page open in your browser?"
    ask_plain "Click the menu bar icon, then Stop. Does the line go away?"
    ask_plain "Load the page in the browser again. Does the browser say now that it cannot connect?"
  fi
  # fwd keeps a connection after Quit, and then it would not end by itself.
  ask_plain "Click the three dots at the top right of the page, then Disconnect. Does the page say \"Not connected\"?"
}

# --- the long check ---------------------------------------------------------------------

look() {
  first_look || return 1
  your_hosts
  ask "Click the gear at the bottom right, then Sample Data, then Main. Is there a yellow \"Sample data\" line and a list of hosts?"
  printf '\nThe window closes when you come back here. Click the icon: it opens where you left it.\n'
  ask "Click the first host, atlas-staging. Do you see its tunnels, and a list of ports below them?"
  ask "Click \"This Mac's Ports\". Does the list of ports change?"
  printf '\nThe next question is the most important one.\n'
  return_cancels
  ask "Click the same arrow, then \"Choose Server Port...\". Type abc in the field and press Return. Does \"Type a port number from 1 to 65535.\" show under the field, and stay there?"
  ask "Click Cancel, then the arrow at the top left. In the list of hosts, click Tunnels. Do you see a list of tunnels?"
  ask "Click the arrow at the top left. Is the list of hosts back?"
  ask "On all these screens, was all text complete, with nothing cut off or on top of other text? (Long names may end in dots.)"
  sample_windows
  ask "Click Leave Sample Data. Is the yellow line gone?"
  open_at_login
  ask "At the bottom, click Active, then Problem, then Idle. Does the menu bar icon change each time?"
  ask "Is every icon easy to see, and all text easy to read?"
  ask "Open the window, then click the icon again. Does the window close?"
  ask "Open it once more, then click on the desktop. Does the window close?"
}

# The real setting of macOS, so it is always turned off again. No logout is needed.
open_at_login() {
  printf '\nNow the real settings, not the sample ones.\n'
  ask "Click the menu bar icon, then press Command and the comma key. Does a window \"Settings\" open?" ||
    printf 'Open it with the gear, then Settings...\n'
  if ask "Tick \"Open Forward Port at login\". Does the tick stay? (macOS may show a message about it. If the window says that macOS does not allow it, answer n and copy the line.)"; then
    ask "Open System Settings, General, Login Items. Is Forward Port in the list of apps that open at login?"
  fi
  ask "Back in the Forward Port window, take the tick away. Is it gone, and is Forward Port gone from the list in System Settings? (That page may need to be opened again.)" ||
    printf 'Take Forward Port out of the list in System Settings, so it does not open at login.\n'
  printf '\nClose both windows, and click the menu bar icon once more.\n'
}

# Optional. Every question is asked, also after a no: the windows do not need each other.
sample_windows() {
  printf '\n>> Also look at the login windows, the changed key, the quit question, the settings and Add Host? Optional, about 12 minutes. [y/n] '
  local answer=''
  IFS= read -r answer
  case "$answer" in
    y | Y | yes) ;;
    *) note "The windows in Sample Data: skipped"; return 0 ;;
  esac
  title "The windows in Sample Data"
  printf '\nType only made-up words in these windows, never a real password.\n'
  printf 'Each one opens from the menu bar icon: the gear, then Windows.\n'
  ask "Choose Key passphrase. Does a window \"Unlock your key for...\" open in front of all others?"
  ask "Type abc without clicking first. Do three dots show in the field?"
  ask "Copy any word in another app, come back to the window and press Command-V. Do more dots show?"
  ask "Press Escape. Does the window close?"
  ask "Choose Server imitates. Is the server's text in a grey box of its own, with a warning below that you must never answer with the passphrase of a key?"
  ask "Type abc and press Return. Does the window close, and does the menu bar window then say \"This is sample data, so nothing was sent.\"?"
  printf '\nThe next question is the most important one here.\n'
  ask "Choose New host key. A window \"First connection to...\" opens. Press Return. Does it close, and does the menu bar window then NOT say \"This is sample data, so nothing was sent.\"? (If that line shows, answer n.)"
  ask "Choose New host key again and watch Trust and Connect. Is it grey at first, and can you click it after about a second?"
  printf '\nClose that window if it is still open.\n'
  ask "Choose Jump host password. Does the title name jump@edge-gate, and the text maple-db?"
  ask "Click the red dot of that window. Does it close?"
  ask "Choose Login failed. Does a window say that atlas-staging refused the login, with Try Again and Close and no field to type in?"
  ask "Now the gear, Sample Data, Host key changed. Click atlas-staging, then Show Details... Does a window show two fingerprints and a command, and no button that accepts the new key?"
  ask "Click Copy Command. Does the button say Copied, and does Command-V in another app give the command?"
  ask "Close that window. Then the gear, Sample Data, Open to anyone, and the gear again, Quit Forward Port. Does a window ask first, and name port 3000 as open to anyone?"
  ask "Press Escape. Does the question close, and is the icon still in the menu bar?"
  # After a no: see collectionBehavior in WindowsController.swift, it may need
  # .fullScreenAuxiliary.
  ask "Put another app in full screen (the green dot). Move the pointer to the top edge, so the menu bar shows, and choose Key passphrase again. Does its window show, on top of that app?"
  printf '\nPress Escape, and leave full screen.\n'
  ask "Choose Settings, still under Windows. Does a window \"Settings\" show two boxes to tick, a time to scan, and the hidden hosts code-forge and old-forge?"
  ask "Take the tick away from \"Reconnect dropped tunnels\". Does it come back by itself, with the line \"This is sample data, so nothing was sent.\"?"
  ask "Choose \"Every minute\" beside Scan for ports. Does it go back to \"Every 10 seconds\"?"
  ask "Press Escape, then choose Settings need approval. Does the window say that macOS does not let Forward Port open at login yet, with a button Open System Settings?"
  ask "Click that button. Does System Settings open the page with the login items?"
  ask "Close both, then choose Add host. Can you type a name at once, without clicking first, and go to the next field with Tab?"
  ask "Click Choose... beside Key file. Does it show the files of your .ssh folder? Pick any file: does only its path show in the field? (The file is not opened. If you have no such folder, pick a file from another one.)"
  ask "Click Choose... once more and press Escape. Does only the file list close, and is the path still there?"
  ask "Type abc in Port and press Return. Does the window stay, with a line below Port, and is everything you typed still there?"
  ask "Press Escape, then choose Add host name taken. Is \"Another host already has this name.\" below the name, and does Connect through show edge-gate?"
  ask "Press Escape, then click the menu bar icon and Tunnels. Go back, and look below the list of hosts. Is there an Add Host... button, and does it open the window?"
  printf '\nPress Escape.\n'
  ask "In all these windows, was all text complete, with nothing cut off or on top of other text?"
  printf '\nLeave no window open, and click the menu bar icon once more.\n'
}

environment() {
  title "What a Mac app gets"
  while [ ! -f "$report" ]; do
    printf '\n>> Click the menu bar icon, then "Run Check". Then press Enter (or type s to skip). '
    local answer=''
    IFS= read -r answer || answer=s
    if [ "$answer" = s ] && [ ! -f "$report" ]; then
      note "Skipped: the app wrote no report"
      return 1
    fi
  done
  helper_pid="$(field helper_pid)"
  case "$helper_pid" in '' | *[!0-9]*) helper_pid= ;; esac
  local path socket
  path="$(field PATH)"
  socket="$(field SSH_AUTH_SOCK)"
  note "PATH: $path"
  if [ "$path" = /usr/bin:/bin:/usr/sbin:/sbin ]; then
    note "Only the system folders, as expected: yes"
  else
    note "Only the system folders, as expected: NO"
  fi
  note "SSH_AUTH_SOCK: $socket"
  if [ -S "$socket" ]; then note "That socket exists: yes"; else note "That socket exists: NO"; fi
  if [ "$socket" = "${SSH_AUTH_SOCK:-(not set)}" ]; then
    note "Same as in Terminal: yes"
  else
    note "Same as in Terminal: no"
  fi
  note "SHELL: $(field SHELL)"
}

quit() { # "quick" when no helper was started
  title "Quit, and what stays"
  if ! app_runs; then
    note "Skipped: the app does not run"
    return 1
  fi
  local click="Click the menu bar icon, then the gear at the bottom right, then Quit Forward Port."
  if [ "${1:-}" = quick ]; then
    wait_enter "$click If a window asks first, click Stop Tunnels and Quit, or Quit Anyway."
  else
    if helper_runs; then
      note "The helper runs while the app is open: yes"
    else
      note "The helper runs while the app is open: NO"
    fi
    wait_enter "$click If a window asks first, click Keep Running or Quit Anyway."
  fi
  local tries=0
  while app_runs && [ "$tries" -lt 10 ]; do sleep 1; tries=$((tries + 1)); done
  if app_runs; then
    note "The app ended: NO"
    printf 'End "Forward Port" in Activity Monitor before you run this again.\n'
    return 1
  fi
  note "The app ended: yes"
  # Checked at once: fwd ends by itself about a minute after the last client leaves.
  if daemon_runs; then
    note "The app's fwd still runs after Quit: yes"
    printf 'With no host connected it ends by itself after about a minute.\n'
  else
    note "The app's fwd still runs after Quit: NO"
    if [ -f "$HOME/.local/state/fwd/log/daemon.log" ]; then
      tail -n 20 "$HOME/.local/state/fwd/log/daemon.log" >"$TMP/daemon-log.txt" 2>/dev/null
      attach "$TMP/daemon-log.txt" "last lines of fwd's log"
    fi
  fi
  ask "Is the icon gone from the menu bar?"
  [ -n "$helper_pid" ] || return 1
  sleep 5
  if helper_runs; then
    note "The helper still runs after Quit: yes (parent process $(ps -o ppid= -p "$helper_pid" | tr -d ' '))"
  else
    note "The helper still runs after Quit: NO"
  fi
}

rust_tests() {
  printf '\n>> Also run the tests of the Rust program? Optional, a few minutes. [y/n] '
  local answer=''
  IFS= read -r answer
  case "$answer" in y | Y | yes) ;; *) return 0 ;; esac
  title "Tests of the Rust program"
  if (cd -- "$ROOT/cli" && cargo test --locked) >"$TMP/rust.txt" 2>&1; then
    note "Passed: yes"
  else
    note "Passed: NO"
    attach "$TMP/rust.txt" "output of cargo test"
  fi
}

usage() { printf 'usage: macos/mac-check.sh [--quick]\n'; }

main() {
  local kind=long
  case "$#:${1:-}" in
    0:) ;;
    1:--quick) kind=quick ;;
    1:-h | 1:--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
  # swift obeys settings in the folder it is called from, see fwd-install-app. cargo runs in cli/.
  cd -- "$ROOT/macos" || die "cannot open $ROOT/macos"
  [ "$(uname -s)" = Darwin ] || die "this needs a Mac, it cannot check anything on $(uname -s)"
  ! app_runs || die "Forward Port is running, quit it from its menu and run this again"
  if [ "$(xcode-select -p 2>/dev/null)" = /Library/Developer/CommandLineTools ] && [ -d "$XCODE" ]; then
    export DEVELOPER_DIR="$XCODE/Contents/Developer"
    picked_xcode=yes
  fi
  local id
  id="$(plist CFBundleIdentifier "$ROOT/macos/Info.plist")" || die "cannot read macos/Info.plist"
  report="$HOME/Library/Caches/$id/mac-check/report.txt"
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/mac-check.XXXXXX")" || die "cannot create a temporary folder"
  trap finish EXIT
  trap 'exit 1' HUP INT TERM
  rm -f -- "$report"
  make_hide_rules >"$TMP/hide.sed"
  mkdir -p "$ROOT/docs/mac-check"
  local file
  file="$ROOT/docs/mac-check/result-$(date +%Y%m%d-%H%M%S).txt"
  : >"$file" || die "cannot write to docs/mac-check"
  RESULT="$file"

  note "# Mac check ($kind), $(date '+%Y-%m-%d %H:%M')"
  machine
  scan_tools
  build || exit 1
  if [ "$kind" = quick ]; then
    if first_look; then
      your_hosts
      quick_sample
      real_server
    fi
    quit quick
    return 0
  fi
  core_tests
  look
  environment
  quit
  rust_tests
  note ""
  note "Not checked here: a real server (see --quick)."
}

# Sourced by a test: only define the functions.
[ "${BASH_SOURCE[0]}" != "$0" ] || main "$@"

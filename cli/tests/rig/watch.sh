#!/bin/sh
# usage: watch.sh <sshd> <config> <log> <rig folder>
# Runs sshd until stdin closes (the test is done, or died), then stops sshd and every
# process below it, and removes the rig folder (or keeps it, see below). Only its own process tree is signalled.
"$1" -D -f "$2" -E "$3" </dev/null &
sshd=$!
cat >/dev/null

# sshd and its descendants: sessions outlive the listener, so list them before stopping it.
all=$(ps -A -o pid= -o ppid= | awk -v root="$sshd" '
  { parent[$1] = $2 }
  END {
    for (pid in parent)
      for (p = pid; p in parent && p + 0 > 1; p = parent[p])
        if (p == root) { print pid; break }
  }')
# shellcheck disable=SC2086 # a list of process numbers
kill $all 2>/dev/null
wait "$sshd" 2>/dev/null
sleep 0.2
# shellcheck disable=SC2086
kill -9 $all 2>/dev/null

# A test that starts sshd again puts this file there.
[ -e "$4/keep" ] && exit
case $4 in
  /tmp/fwd-rig.*) rm -rf "$4" ;;
esac

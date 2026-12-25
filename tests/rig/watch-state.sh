#!/bin/sh
# usage: watch-state.sh <folder>
# Waits until stdin closes (the test is done, or died), then ends every process that has
# <folder>/state in its arguments, and removes the folder: the daemon, which detaches itself
# from the test, and the ssh connections it leaves behind when it is killed.
cat >/dev/null

ours() {
  # By environment: an argument would make awk find itself.
  ps -A -o pid= -o args= | WANTED="$1/state" awk '
    index($0 " ", ENVIRON["WANTED"] " ") || index($0, ENVIRON["WANTED"] "/") { print $1 }'
}

case $1 in
  /tmp/fwd-rig.*) ;;
  *) exit 1 ;;
esac
# Again until none is left: a client can start one more daemon before it ends.
while pids=$(ours "$1") && [ -n "$pids" ]; do
  # shellcheck disable=SC2086 # a list of process numbers
  kill -9 $pids 2>/dev/null
  sleep 0.05
done
rm -rf "$1"

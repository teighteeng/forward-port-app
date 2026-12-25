#!/bin/sh
# usage: shell.sh [<options>] -c <command>
# The login shell of every daemon that a test starts, so that it never starts the shell of the
# person who runs the tests, whose profile can do anything.
while [ $# -gt 2 ]; do shift; done
[ "$1" = -c ] && exec /bin/sh -c "$2"
exit 1

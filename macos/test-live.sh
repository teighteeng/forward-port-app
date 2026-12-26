#!/usr/bin/env bash
# Linux only: tests the Swift client against a real daemon. The daemon runs on this machine
# with a state folder and an ssh config of its own, the client in a Swift container that has
# no network and sees the state folder. Needs Docker and Rust.
set -uo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
IMAGE=swift:6.0-jammy
LIVE=
daemon_pid=

die() { printf 'test-live: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Linux ] || die "this runs on Linux; on a Mac use the app itself"
command -v docker >/dev/null 2>&1 || die "docker not found"

# It also builds when it must. The answer looks like: fwd 0.1.0 (build 1766650000)
answer="$("$ROOT/cli/fwd" --version)" || die "cli/fwd did not build"
build="$(printf '%s\n' "$answer" | sed -n 's/^.* (build \([0-9]*\))$/\1/p')"
[ "${build:-0}" -gt 0 ] || die "cannot read a build number from: $answer"
program="$ROOT/cli/target/$(uname -s)-$(uname -m)/release/${answer%% *}"

cleanup() {
  [ -z "$daemon_pid" ] || { kill "$daemon_pid" && wait "$daemon_pid"; } 2>/dev/null
  [ -z "$LIVE" ] || rm -rf -- "$LIVE"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
mkdir -p "$ROOT/macos/target" && LIVE="$(mktemp -d "$ROOT/macos/target/live.XXXXXX")" ||
  die "cannot write to macos/target/"
mkdir -m 700 "$LIVE/state" "$LIVE/home" && : >"$LIVE/ssh_config" ||
  die "cannot write to macos/target/"

start_daemon() {
  HOME="$LIVE/home" "$program" --state-dir "$LIVE/state" --ssh-config "$LIVE/ssh_config" daemon &
  daemon_pid=$!
}

start_daemon
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp \
  -e FWD_LIVE_STATE="/live/state" -e FWD_LIVE_BUILD="$build" -e FWD_LIVE_START=/live/start \
  -v "$ROOT:/repo" -v "$LIVE:/live" -w /repo/macos "$IMAGE" \
  swift test --scratch-path /repo/macos/target/swift-linux --filter LiveTests &
test_pid=$!
while kill -0 "$test_pid" 2>/dev/null; do
  if [ -e "$LIVE/start" ]; then
    rm -f -- "$LIVE/start"
    wait "$daemon_pid" # the old one ends by itself
    start_daemon
  fi
  sleep 0.1
done
wait "$test_pid" || die "the test failed"

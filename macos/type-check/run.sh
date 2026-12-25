#!/usr/bin/env bash
# Linux only: type-checks the app target, which needs Apple's frameworks, against the stand-ins
# in this folder. They hold only what the app uses, with Apple's published signatures. It finds
# wrong names, types and actors in our own code. It proves nothing about how the app looks or
# behaves, and a wrong stand-in hides a mistake: the first real build is on the Mac.
# A call that is new in the app needs its signature added here, copied from Apple's page.
set -uo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
[ "$(uname -s)" = Linux ] || { printf 'type-check: on a Mac use macos/fwd-install-app\n' >&2; exit 1; }
mkdir -p "$ROOT/macos/target/type-check" || exit 1
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -v "$ROOT:/repo" \
  -w /repo/macos swift:6.0-jammy bash -c '
set -euo pipefail
out=/repo/macos/target/type-check
flags=(-I "$out" -module-cache-path "$out/cache")
module() { # name, files
  local name="$1"
  shift
  swiftc -emit-module -parse-as-library -module-name "$name" \
    -emit-module-path "$out/$name.swiftmodule" "${flags[@]}" "$@"
}
find Sources/ForwardPortCore -name "*.swift" -print0 | sort -z >"$out/core"
mapfile -d "" core <"$out/core"
module ForwardPortCore -swift-version 6 "${core[@]}" &
core_build=$!
module Combine type-check/Combine.swift
module Network -suppress-warnings type-check/Network.swift &
network_build=$!
module ServiceManagement -suppress-warnings type-check/ServiceManagement.swift &
service_build=$!
module AppKit -suppress-warnings type-check/AppKit.swift
module SwiftUI -suppress-warnings type-check/SwiftUI.swift
wait "$core_build"
wait "$network_build"
wait "$service_build"
# There is no Objective-C on Linux. The lines keep their numbers.
rm -rf "$out/app" && cp -R Sources/ForwardPort "$out/app"
find "$out/app" -name "*.swift" -exec sed -i "s/@objc //; s/#selector(/selector(/g" {} +
find "$out/app" -name "*.swift" -print0 | sort -z >"$out/files"
mapfile -d "" app <"$out/files"
# Language mode 5, as in Package.swift.
swiftc -typecheck -parse-as-library -module-name ForwardPort -swift-version 5 "${flags[@]}" \
  "$@" "${app[@]}"
' type-check "$@" && printf 'type-check: no errors\n'

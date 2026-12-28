#!/usr/bin/env bash
# Runs inside an Xcode build (ForwardPort.xcodeproj), before Xcode signs the app: puts fwd, the
# icon, the sample data and the version numbers in it, as fwd-install-app does.
set -uo pipefail
die() { printf 'error: xcode-add-fwd: %s\n' "$*" >&2; exit 1; } # Xcode shows "error:" lines

[ -n "${TARGET_BUILD_DIR:-}" ] && [ -n "${CONTENTS_FOLDER_PATH:-}" ] || die "run this from Xcode"
ROOT="$(cd -- "$SRCROOT/.." && pwd)" || die "cannot open the repository"
contents="$TARGET_BUILD_DIR/$CONTENTS_FOLDER_PATH"

# Xcode has a short PATH without cargo, and build settings that must not reach the Rust build.
answer="$(env -i HOME="$HOME" USER="${USER:-}" TMPDIR="${TMPDIR:-/tmp}" \
  DEVELOPER_DIR="${DEVELOPER_DIR:-}" \
  PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
  "$ROOT/cli/fwd" --version)" || die "cli/fwd did not build"
name="${answer%% *}"
version="$(printf '%s\n' "$answer" | sed -n 's/^[^ ]* \([0-9.]*\) (build \([0-9]*\))$/\1/p')"
build="$(printf '%s\n' "$answer" | sed -n 's/^[^ ]* \([0-9.]*\) (build \([0-9]*\))$/\2/p')"
[ -n "$version" ] && [ "${build:-0}" -gt 0 ] || die "cannot read a build number from: $answer"

mkdir -p "$contents/Helpers" "$contents/Resources/SampleData" &&
  cp "$ROOT/cli/target/$(uname -s)-$(uname -m)/release/$name" "$contents/Helpers/$name" &&
  rm -f "$contents"/Resources/SampleData/*.json &&
  cp "$ROOT/macos/AppIcon.icns" "$contents/Resources/" &&
  cp "$ROOT"/fixtures/*.json "$contents/Resources/SampleData/" &&
  /usr/bin/plutil -replace CFBundleShortVersionString -string "$version" "$contents/Info.plist" &&
  /usr/bin/plutil -replace CFBundleVersion -string "$build" "$contents/Info.plist" &&
  /usr/bin/xattr -cr "$contents" || die "cannot put fwd in the app"

# Xcode signs the app after this script, but not the program inside it.
[ "${CODE_SIGNING_ALLOWED:-YES}" = NO ] ||
  codesign --force --timestamp=none --sign "${EXPANDED_CODE_SIGN_IDENTITY:--}" \
    --identifier "$PRODUCT_BUNDLE_IDENTIFIER.$name" "$contents/Helpers/$name" ||
  die "cannot sign $name"

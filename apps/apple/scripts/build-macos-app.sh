#!/usr/bin/env bash
set -euo pipefail

# Builds and packages a standalone macOS Vireo.app bundle directly via SwiftPM (works with Command Line Tools or Xcode).

APPLE_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$APPLE_DIR/dist"
APP_BUNDLE="$DIST_DIR/Vireo.app"

if [[ ! -d "$APPLE_DIR/Frameworks/VireoFFI.xcframework" ]]; then
  echo "==> VireoFFI.xcframework missing; building it first..."
  "$APPLE_DIR/scripts/build-xcframework.sh"
fi

cd "$APPLE_DIR"
echo "==> Building VireoApp (release) via SwiftPM..."
swift build -c release --product VireoApp

BIN_DIR="$(swift build -c release --show-bin-path)"
BIN_PATH="$BIN_DIR/VireoApp"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "ERROR: Expected built binary at $BIN_PATH" >&2
  exit 1
fi

echo "==> Assembling $APP_BUNDLE..."
rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"
cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/Vireo"
cp "$APPLE_DIR/Resources/macOS/Info.plist" "$APP_BUNDLE/Contents/Info.plist"
printf "APPL????" >"$APP_BUNDLE/Contents/PkgInfo"

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_BUNDLE"
fi

echo "==> Done! Built macOS app bundle at: $APP_BUNDLE"

#!/usr/bin/env bash
set -euo pipefail

# Builds an unsigned iOS .ipa (for AltStore / SideStore / TrollStore) and optional simulator build.
# Requires full Xcode.app (with iphoneos / iphonesimulator SDKs) and xcodegen.

APPLE_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$APPLE_DIR/dist"
DERIVED_DIR="$APPLE_DIR/DerivedData/ios"

if ! xcodebuild -version >/dev/null 2>&1; then
  echo "ERROR: Full Xcode.app is required to build iOS targets (active developer dir is $(xcode-select -p))." >&2
  echo "Install Xcode.app and run: sudo xcode-select -s /Applications/Xcode.app/Contents/Developer" >&2
  exit 1
fi

if ! command -v xcodegen >/dev/null 2>&1; then
  echo "ERROR: xcodegen is required (install via: brew install xcodegen)." >&2
  exit 1
fi

if [[ ! -d "$APPLE_DIR/Frameworks/VireoFFI.xcframework/ios-arm64" ]]; then
  echo "==> Rebuilding VireoFFI.xcframework with iOS slices..."
  "$APPLE_DIR/scripts/build-xcframework.sh"
fi

cd "$APPLE_DIR"
echo "==> Generating VireoApple.xcodeproj via XcodeGen..."
xcodegen generate --spec project.yml

echo "==> Building unsigned VireoIOS for generic/platform=iOS..."
xcodebuild \
  -project VireoApple.xcodeproj \
  -scheme VireoIOS \
  -configuration Release \
  -sdk iphoneos \
  -destination "generic/platform=iOS" \
  -derivedDataPath "$DERIVED_DIR" \
  CODE_SIGNING_ALLOWED=NO \
  CODE_SIGNING_REQUIRED=NO \
  CODE_SIGN_IDENTITY="" \
  build

IOS_APP="$DERIVED_DIR/Build/Products/Release-iphoneos/Vireo.app"
if [[ ! -d "$IOS_APP" ]]; then
  echo "ERROR: Expected Vireo.app at $IOS_APP" >&2
  exit 1
fi

echo "==> Packaging unsigned IPA..."
mkdir -p "$DIST_DIR"
TMP_PAYLOAD="$(mktemp -d)"
mkdir -p "$TMP_PAYLOAD/Payload"
cp -R "$IOS_APP" "$TMP_PAYLOAD/Payload/Vireo.app"
(cd "$TMP_PAYLOAD" && zip -qry "$DIST_DIR/Vireo-iOS-unsigned.ipa" Payload)
rm -rf "$TMP_PAYLOAD"

echo "==> Done! Unsigned iOS IPA written to: $DIST_DIR/Vireo-iOS-unsigned.ipa"

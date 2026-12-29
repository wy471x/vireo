#!/usr/bin/env bash
set -euo pipefail

# Builds VireoFFI.xcframework + Swift bindings for macOS (arm64) and iOS (arm64 + simulator).
# Works both with full Xcode (builds all 3 Apple slices via xcodebuild) and with Apple Command Line
# Tools only (builds macOS arm64 slice and assembles a valid SPM-compatible XCFramework bundle).

ROOT_DIR="$(cd "$(dirname "$0")/../../.." && pwd)"
APPLE_DIR="$ROOT_DIR/apps/apple"
OUT_SWIFT="$APPLE_DIR/Sources/VireoFFI"
GEN_HEADERS="$APPLE_DIR/GeneratedHeaders"
BUILD_TMP="$ROOT_DIR/target/apple-xcframework"
XCFRAMEWORK="$APPLE_DIR/Frameworks/VireoFFI.xcframework"

export PATH="$HOME/.cargo/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET="14.0"
export IPHONEOS_DEPLOYMENT_TARGET="17.0"

MACOS_ONLY=0
OFFLINE_FLAG=""
for arg in "$@"; do
  case "$arg" in
    --macos-only) MACOS_ONLY=1 ;;
    --offline) OFFLINE_FLAG="--offline" ;;
    *)
      echo "Unknown option: $arg" >&2
      echo "Usage: $0 [--macos-only] [--offline]" >&2
      exit 1
      ;;
  esac
done

cd "$ROOT_DIR"

HAS_XCODE=0
if xcodebuild -version >/dev/null 2>&1; then
  HAS_XCODE=1
fi

HAS_IPHONEOS_SDK=0
if xcrun --show-sdk-path --sdk iphoneos >/dev/null 2>&1; then
  HAS_IPHONEOS_SDK=1
fi

HAS_IPHONESIM_SDK=0
if xcrun --show-sdk-path --sdk iphonesimulator >/dev/null 2>&1; then
  HAS_IPHONESIM_SDK=1
fi

TARGETS=(aarch64-apple-darwin)
if [[ "$MACOS_ONLY" -eq 0 ]]; then
  if [[ "$HAS_IPHONEOS_SDK" -eq 1 ]]; then
    TARGETS+=(aarch64-apple-ios)
  else
    echo "WARN: iphoneos SDK not found (install Xcode.app to enable aarch64-apple-ios slice)."
  fi
  if [[ "$HAS_IPHONESIM_SDK" -eq 1 ]]; then
    TARGETS+=(aarch64-apple-ios-sim)
  else
    echo "WARN: iphonesimulator SDK not found (install Xcode.app to enable aarch64-apple-ios-sim slice)."
  fi
fi

echo "==> Ensuring Rust Apple targets are installed: ${TARGETS[*]}"
INSTALLED_TARGETS="$(rustup target list --installed)"
for t in "${TARGETS[@]}"; do
  if ! grep -qx "$t" <<<"$INSTALLED_TARGETS"; then
    rustup target add "$t"
  fi
done

echo "==> Building libvireo_ffi.a for: ${TARGETS[*]}"
for t in "${TARGETS[@]}"; do
  cargo build $OFFLINE_FLAG --release -p vireo-ffi --target "$t"
done

echo "==> Generating Swift bindings via uniffi-bindgen..."
rm -rf "$BUILD_TMP" "$OUT_SWIFT"
mkdir -p "$BUILD_TMP/headers" "$OUT_SWIFT" "$GEN_HEADERS" "$(dirname "$XCFRAMEWORK")"

cargo run $OFFLINE_FLAG -p vireo-ffi --bin uniffi-bindgen -- generate \
  --library "$ROOT_DIR/target/aarch64-apple-darwin/release/libvireo_ffi.a" \
  --language swift \
  --out-dir "$BUILD_TMP/generated"

cp "$BUILD_TMP/generated/vireo_ffi.swift" "$OUT_SWIFT/vireo_ffi.swift"
cp "$BUILD_TMP/generated/vireo_ffiFFI.h" "$BUILD_TMP/headers/vireo_ffiFFI.h"
cp "$BUILD_TMP/generated/vireo_ffiFFI.modulemap" "$BUILD_TMP/headers/module.modulemap"
cp "$BUILD_TMP/generated/vireo_ffiFFI.h" "$GEN_HEADERS/vireo_ffiFFI.h"
cp "$BUILD_TMP/generated/vireo_ffiFFI.modulemap" "$GEN_HEADERS/vireo_ffiFFI.modulemap"

echo "==> Packaging VireoFFI.xcframework..."
rm -rf "$XCFRAMEWORK"

if [[ "$HAS_XCODE" -eq 1 ]]; then
  XCF_ARGS=()
  for t in "${TARGETS[@]}"; do
    XCF_ARGS+=(
      -library "$ROOT_DIR/target/$t/release/libvireo_ffi.a"
      -headers "$BUILD_TMP/headers"
    )
  done
  xcodebuild -create-xcframework "${XCF_ARGS[@]}" -output "$XCFRAMEWORK"
else
  echo "==> Full Xcode not active; assembling SPM-compatible XCFramework bundle directly..."
  mkdir -p "$XCFRAMEWORK"

  PLIST_SLICES=""
  for t in "${TARGETS[@]}"; do
    case "$t" in
      aarch64-apple-darwin)
        SLICE_ID="macos-arm64"
        PLATFORM="macos"
        VARIANT_XML=""
        ;;
      aarch64-apple-ios)
        SLICE_ID="ios-arm64"
        PLATFORM="ios"
        VARIANT_XML=""
        ;;
      aarch64-apple-ios-sim)
        SLICE_ID="ios-arm64-simulator"
        PLATFORM="ios"
        VARIANT_XML="			<key>SupportedPlatformVariant</key>
			<string>simulator</string>"
        ;;
    esac

    mkdir -p "$XCFRAMEWORK/$SLICE_ID/Headers"
    cp "$ROOT_DIR/target/$t/release/libvireo_ffi.a" "$XCFRAMEWORK/$SLICE_ID/libvireo_ffi.a"
    cp "$BUILD_TMP/headers/vireo_ffiFFI.h" "$XCFRAMEWORK/$SLICE_ID/Headers/vireo_ffiFFI.h"
    cp "$BUILD_TMP/headers/module.modulemap" "$XCFRAMEWORK/$SLICE_ID/Headers/module.modulemap"

    PLIST_SLICES+="		<dict>
			<key>BinaryPath</key>
			<string>libvireo_ffi.a</string>
			<key>HeadersPath</key>
			<string>Headers</string>
			<key>LibraryIdentifier</key>
			<string>${SLICE_ID}</string>
			<key>LibraryPath</key>
			<string>libvireo_ffi.a</string>
			<key>SupportedArchitectures</key>
			<array>
				<string>arm64</string>
			</array>
			<key>SupportedPlatform</key>
			<string>${PLATFORM}</string>
${VARIANT_XML}
		</dict>
"
  done

  cat >"$XCFRAMEWORK/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AvailableLibraries</key>
	<array>
${PLIST_SLICES}	</array>
	<key>CFBundlePackageType</key>
	<string>XFWK</string>
	<key>XCFrameworkFormatVersion</key>
	<string>1.0</string>
</dict>
</plist>
EOF
fi

echo "==> Done! XCFramework written to: $XCFRAMEWORK"
ls -la "$XCFRAMEWORK"

#!/usr/bin/env bash
set -euo pipefail

# Builds VireoFFI.xcframework + Swift bindings for macOS (arm64/x86_64) and iOS (arm64 + simulator).
# Run this script on macOS (e.g. WYMacmini) from anywhere inside the vireo repo.

ROOT_DIR="$(cd "$(dirname "$0")/../../.." && pwd)"
APPLE_DIR="$ROOT_DIR/apps/apple"
OUT_SWIFT="$APPLE_DIR/Sources/VireoFFI"
BUILD_TMP="$ROOT_DIR/target/apple-xcframework"
XCFRAMEWORK="$APPLE_DIR/Frameworks/VireoFFI.xcframework"

cd "$ROOT_DIR"

TARGETS=(
  aarch64-apple-darwin
  aarch64-apple-ios
  aarch64-apple-ios-sim
)

echo "==> Ensuring Rust Apple targets are installed..."
for t in "${TARGETS[@]}"; do
  rustup target add "$t"
done

echo "==> Building libvireo_ffi.a for macOS + iOS..."
for t in "${TARGETS[@]}"; do
  cargo build --release -p vireo-ffi --target "$t"
done

echo "==> Generating Swift bindings via uniffi-bindgen..."
rm -rf "$BUILD_TMP" "$OUT_SWIFT"
mkdir -p "$BUILD_TMP/headers" "$OUT_SWIFT" "$(dirname "$XCFRAMEWORK")"

cargo run -p vireo-ffi --bin uniffi-bindgen -- generate \
  --library "$ROOT_DIR/target/aarch64-apple-darwin/release/libvireo_ffi.a" \
  --language swift \
  --out-dir "$BUILD_TMP/generated"

cp "$BUILD_TMP/generated/vireo_ffi.swift" "$OUT_SWIFT/vireo_ffi.swift"
cp "$BUILD_TMP/generated/vireo_ffiFFI.h" "$BUILD_TMP/headers/vireo_ffiFFI.h"
cp "$BUILD_TMP/generated/vireo_ffiFFI.modulemap" "$BUILD_TMP/headers/module.modulemap"

echo "==> Packaging VireoFFI.xcframework..."
rm -rf "$XCFRAMEWORK"
xcodebuild -create-xcframework \
  -library "$ROOT_DIR/target/aarch64-apple-darwin/release/libvireo_ffi.a" \
  -headers "$BUILD_TMP/headers" \
  -library "$ROOT_DIR/target/aarch64-apple-ios/release/libvireo_ffi.a" \
  -headers "$BUILD_TMP/headers" \
  -library "$ROOT_DIR/target/aarch64-apple-ios-sim/release/libvireo_ffi.a" \
  -headers "$BUILD_TMP/headers" \
  -output "$XCFRAMEWORK"

echo "==> Done! XCFramework written to: $XCFRAMEWORK"

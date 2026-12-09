#!/usr/bin/env bash
# Builds and packages the Apple apps on the macOS agent (needs Xcode).
#
#   ci/apple-package.sh macos   # dist/MyChess-macos-universal.zip (MyChess.app, arm64 + x86_64)
#   ci/apple-package.sh ios     # dist/MyChess-ios-unsigned.zip and dist/MyChess-ios-simulator.zip
set -euo pipefail

cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BUILD="${GITHUB_RUN_NUMBER:-1}"
mkdir -p dist build-apple
# Stockfish's network: stored once in each app bundle (not in the binary).
NET=$(tools/fetch-stockfish-net.sh)
export MACOSX_DEPLOYMENT_TARGET=11.0 IPHONEOS_DEPLOYMENT_TARGET=13.0

case "${1:-}" in
  macos)
    cargo build --release --target aarch64-apple-darwin
    cargo build --release --target x86_64-apple-darwin
    APP=build-apple/MyChess.app
    rm -rf "$APP"
    mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
    cp assets/icon/icon.icns "$APP/Contents/Resources/AppIcon.icns"
    cp "$NET" "$APP/Contents/Resources/"
    cp COPYING LICENCES.md "$APP/Contents/Resources/"
    lipo -create -output "$APP/Contents/MacOS/mychess" \
      target/aarch64-apple-darwin/release/mychess \
      target/x86_64-apple-darwin/release/mychess
    cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>mychess</string>
    <key>CFBundleIdentifier</key><string>com.claziosi.mychess</string>
    <key>CFBundleName</key><string>MyChess</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleDisplayName</key><string>MyChess</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${VERSION}</string>
    <key>CFBundleVersion</key><string>${BUILD}</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>LSApplicationCategoryType</key><string>public.app-category.board-games</string>
</dict>
</plist>
PLIST
    # Ad-hoc signature: required for arm64; Gatekeeper still asks on first launch.
    codesign --force --deep --sign - "$APP"
    rm -f dist/MyChess-macos-universal.zip
    ditto -c -k --keepParent "$APP" dist/MyChess-macos-universal.zip
    ;;
  ios)
    for TARGET in aarch64-apple-ios aarch64-apple-ios-sim; do
      cargo build --release --target "$TARGET"
      APP="build-apple/$TARGET/MyChess.app"
      rm -rf "$APP"
      mkdir -p "$APP"
      cp "target/$TARGET/release/mychess" "$APP/"
      cp ios/Info.plist "$APP/"
      cp ios/AppIcon*.png "$APP/"
      cp "$NET" COPYING LICENCES.md "$APP/"
      /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" -c "Set :CFBundleVersion $BUILD" "$APP/Info.plist"
    done
    codesign --force --sign - build-apple/aarch64-apple-ios-sim/MyChess.app
    rm -f dist/MyChess-ios-unsigned.zip dist/MyChess-ios-simulator.zip
    ditto -c -k --keepParent build-apple/aarch64-apple-ios/MyChess.app dist/MyChess-ios-unsigned.zip
    ditto -c -k --keepParent build-apple/aarch64-apple-ios-sim/MyChess.app dist/MyChess-ios-simulator.zip
    ;;
  *)
    echo "usage: $0 macos|ios" >&2
    exit 1
    ;;
esac

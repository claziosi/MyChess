#!/usr/bin/env bash
# Builds MyChess.app for iOS. Must run on a Mac with Xcode installed.
#
#   ./ios/build_ios.sh sim      # simulator build, installed and launched on the booted simulator
#   ./ios/build_ios.sh device   # device build, signed with $IOS_SIGN_IDENTITY and ios/embedded.mobileprovision
set -euo pipefail

cd "$(dirname "$0")/.."
MODE="${1:-sim}"
APP="ios/build/MyChess.app"
BUNDLE_ID="com.claziosi.mychess"

case "$MODE" in
  sim)
    if [[ "$(uname -m)" == "arm64" ]]; then TARGET="aarch64-apple-ios-sim"; else TARGET="x86_64-apple-ios"; fi
    ;;
  device)
    TARGET="aarch64-apple-ios"
    ;;
  *)
    echo "usage: $0 [sim|device]" >&2
    exit 1
    ;;
esac

rustup target add "$TARGET"
NET=$(tools/fetch-stockfish-net.sh)
IPHONEOS_DEPLOYMENT_TARGET=13.0 cargo build --release --target "$TARGET"

rm -rf "$APP"
mkdir -p "$APP"
cp "target/$TARGET/release/mychess" "$APP/"
cp ios/Info.plist "$APP/"
cp ios/AppIcon*.png "$APP/"
cp "$NET" COPYING LICENCES.md "$APP/"

if [[ "$MODE" == "sim" ]]; then
  xcrun simctl install booted "$APP"
  xcrun simctl launch booted "$BUNDLE_ID"
else
  : "${IOS_SIGN_IDENTITY:?set IOS_SIGN_IDENTITY, e.g. 'Apple Development: Name (TEAMID)'}"
  cp ios/embedded.mobileprovision "$APP/embedded.mobileprovision"
  # Extract entitlements from the provisioning profile.
  security cms -D -i ios/embedded.mobileprovision > ios/build/profile.plist
  /usr/libexec/PlistBuddy -x -c 'Print :Entitlements' ios/build/profile.plist > ios/build/entitlements.plist
  codesign --force --sign "$IOS_SIGN_IDENTITY" --entitlements ios/build/entitlements.plist "$APP"
  echo "Signed $APP. Install it with: ios-deploy --bundle $APP  (brew install ios-deploy)"
fi

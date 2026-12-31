#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export MACOSX_DEPLOYMENT_TARGET=14.0
tmp=$(mktemp -d "${TMPDIR:-/tmp}/rk.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
if [ ! -d vendor ]; then
 curl --proto '=https' --proto-redir '=https' -fsSL https://static.crates.io/crates/isideload/isideload-1.0.2.crate -o "$tmp/source"
 echo "2fcbbe9e7027fc94abfc89d6e8d74c10c0fd9e4d77c767fd98102b69ac37e3dd  $tmp/source" | shasum -a 256 -c -
 tar -xf "$tmp/source" -C "$tmp"
 patch -d "$tmp/isideload-1.0.2" -p1 <desktop.patch
 mv "$tmp/isideload-1.0.2" vendor
fi
if [ ! -d idevice ]; then
 curl --proto '=https' --proto-redir '=https' -fsSL https://static.crates.io/crates/idevice/idevice-0.1.68.crate -o "$tmp/device"
 echo "f5d7799c8497cef60ddfd38f7d92e267b9fa5d0b18e7691d31041453007400ca  $tmp/device" | shasum -a 256 -c -
 tar -xf "$tmp/device" -C "$tmp"
 patch -d "$tmp/idevice-0.1.68" -p1 <pairing.patch
 mv "$tmp/idevice-0.1.68" idevice
fi
cargo build --locked
out="${RK_DIST:-dist}"
app="$tmp/ReSignKit.app"
bin="$app/Contents/MacOS"
res="$app/Contents/Resources"
mkdir -p "$app/Contents/Helpers" "$bin" "$res" "$tmp/Icon.iconset" "$out"
cp "${CARGO_TARGET_DIR:-target}/debug/rkengine" "$bin/"
swiftc -target arm64-apple-macos14 -swift-version 5 App.swift Model.swift -o "$bin/ReSignKit"
swiftc -target arm64-apple-macos14 -swift-version 5 CLI.swift Model.swift -o "$app/Contents/Helpers/resignkit"
swift scripts/icon.swift "$tmp/Icon.iconset"
iconutil -c icns "$tmp/Icon.iconset" -o "$res/Icon.icns"
cp LICENSE.idevice ../LICENSE* "$res/"
python3 scripts/licenses.py >"$res/ThirdParty.txt"
cat >"$app/Contents/Info.plist" <<'INFO'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>org.resignkit.desktop</string>
<key>CFBundleExecutable</key><string>ReSignKit</string>
<key>CFBundleIconFile</key><string>Icon</string>
<key>CFBundleName</key><string>ReSignKit</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
<key>CFBundleShortVersionString</key><string>0.4.3</string>
<key>CFBundleVersion</key><string>7</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>NSLocalNetworkUsageDescription</key><string>通过局域网连接您已配对的 iPhone 或 iPad 以检查和续签应用。</string>
</dict></plist>
INFO
codesign --force -s - "$bin/rkengine"
codesign --force -s - "$app/Contents/Helpers/resignkit"
codesign --force -s - "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent "$app" "$tmp/ReSignKit.zip"
if [ -d "$out/ReSignKit.app" ]; then mv "$out/ReSignKit.app" "$tmp/previous.app"; fi
mv "$app" "$tmp/ReSignKit.zip" "$out/"

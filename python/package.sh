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
app="$tmp/ReSignKit Py.app"
bin="$app/Contents/MacOS"
res="$app/Contents/Resources"
py="$res/python"
mkdir -p "$tmp/Icon.iconset" "$bin" "$app/Contents/Helpers" "$py/bin" "$py/lib"
cp Info.plist "$app/Contents/"
swiftc -target arm64-apple-macos14 -swift-version 5 App.swift Model.swift -o "$bin/ReSignKitPy"
swiftc -target arm64-apple-macos14 -swift-version 5 CLI.swift Model.swift -o "$app/Contents/Helpers/resignkit"
cp "${CARGO_TARGET_DIR:-target}/debug/rkengine" "$bin/"
strip -S -x "$bin/rkengine"
swift icon.swift "$tmp/Icon.iconset"
cp "$tmp"/MenuTemplate*.png "$res/"
iconutil -c icns "$tmp/Icon.iconset" -o "$res/Icon.icns"
cp LICENSE.idevice ../LICENSE* identity.py transport.py "$res/"
python3 licenses.py >"$res/ThirdParty.txt"
uv python install 3.12.13
exe=$(uv python find --managed-python 3.12.13)
prefix=$("$exe" -I -c 'import sys; print(sys.base_prefix)')
cp -L "$prefix/bin/python3.12" "$py/bin/"
cp -L "$prefix/lib/libpython3.12.dylib" "$py/lib/"
rsync -a --exclude __pycache__ --exclude site-packages "$prefix/lib/python3.12" "$py/lib/"
uv pip install --python "$exe" --target "$py/lib/python3.12/site-packages" -r requirements.txt
PREFIX="$prefix" perl -pi -e 's/\Q$ENV{PREFIX}\E/\/opt\/python/g' "$py"/lib/python3.12/_sysconfigdata*py
install_name_tool -id @rpath/libpython3.12.dylib "$py/lib/libpython3.12.dylib"
codesign -fs - --deep "$app"
codesign --verify --deep --strict "$app"
"$py/bin/python3.12" -I -B test_identity.py "$res/identity.py"
"$py/bin/python3.12" -I -B -c 'import pymobiledevice3.services.installation_proxy'
ditto -c -k --norsrc --keepParent "$app" ReSignKit-Py-local.zip

#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
temp=$(mktemp -d "${TMPDIR:-/tmp}/rktest.XXXXXX")
trap 'rm -rf "$temp"' EXIT
ditto -x -k "${RK_DIST:-dist}/ReSignKit.zip" "$temp"
app="$temp/ReSignKit.app"
codesign --verify --deep --strict "$app"
python3 scripts/test_engine.py "$app/Contents/MacOS/rkengine"
python3 - "$temp" <<'PY'
import sys,zipfile,plistlib
with zipfile.ZipFile(sys.argv[1]+"/sample.ipa","w") as z:
    z.writestr("Payload/Test.app/Info.plist",plistlib.dumps(dict(CFBundleIdentifier="org.example.test",CFBundleVersion="1")))
PY
swiftc Model.swift scripts/smoke.swift -o "$app/Contents/MacOS/ReSignKit"
codesign -fs - "$app"
env -i PATH=/usr/bin:/bin TMPDIR="$temp" HOME="$temp" CFFIXED_USER_HOME="$temp" "$app/Contents/MacOS/ReSignKit" "$temp"

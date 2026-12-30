#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
umask 077
work=$(mktemp -d ./build.XXXXXXXX)
trap 'rm -r "$work"' EXIT
curl --proto '=https' --proto-redir '=https' -fsSL https://static.crates.io/crates/isideload/isideload-1.0.2.crate -o "$work/source"
echo "2fcbbe9e7027fc94abfc89d6e8d74c10c0fd9e4d77c767fd98102b69ac37e3dd  $work/source" | shasum -a 256 -c -
tar -xf "$work/source" -C "$work"
patch -d "$work/isideload-1.0.2" -p1 <existing-only.patch
if [[ -e vendor ]]; then
  diff -qr "$work/isideload-1.0.2" vendor
else
  mv "$work/isideload-1.0.2" vendor
fi
cargo build --locked
cp "${CARGO_TARGET_DIR:-target}/debug/resignkit" ./resignkit

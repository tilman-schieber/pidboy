#!/bin/sh
# Build a release archive with the browser editor embedded in pidc.
set -eu
cd "$(dirname "$0")/.."

scripts/build-editor.sh --release --no-opt -- --locked
cargo build --locked --release --bin pidc

platform="$(uname -s)-$(uname -m)"
archive="target/release/pidboy-${platform}.tar.gz"
binary=pidc
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) binary=pidc.exe ;;
esac
tar -czf "$archive" -C target/release "$binary"
printf '%s\n' "$archive"

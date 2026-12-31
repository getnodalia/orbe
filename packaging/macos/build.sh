#!/usr/bin/env bash
# Build the Orbe editor and player for one macOS architecture, into
# target/<triple>/release/{orbe-studio,orbe-player}.
#
# Usage: packaging/macos/build.sh arm64|x86_64
#
# Needs a stable Rust toolchain with the target installed (rustup target add <triple>).
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"

case "${1:-}" in
  arm64) TRIPLE=aarch64-apple-darwin ;;
  x86_64) TRIPLE=x86_64-apple-darwin ;;
  *) echo "usage: $0 arm64|x86_64" >&2; exit 2 ;;
esac

cd "$ROOT"
# The floor Info.plist declares.
export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --release --locked --target "$TRIPLE" -p orbe-studio -p orbe-player
for bin in orbe-studio orbe-player; do
  test -x "target/$TRIPLE/release/$bin" || { echo "error: $bin was not built" >&2; exit 1; }
done
echo "==> built target/$TRIPLE/release"

#!/usr/bin/env bash
# Exports a small game with a packaged player and starts what comes out, for the system this runs
# on. The release workflows run it on every system Orbe is packaged for.
#
# Usage: packaging/check-export.sh <player> [compressed player as published]
#
# With the second argument the game is made with the published player instead, as the editor does
# for another system.
set -euo pipefail
PLAYER="$1"
PUBLISHED="${2:-}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/game"
cat >"$WORK/game/project.orb" <<'P'
orbe_project 1
name = "Check me"
main_scene = "res://main.orb"
P
cat >"$WORK/game/main.orb" <<'P'
orbe_scene 1

node "Main" "Node2D"

node "Hello" "Label" parent "."
text = "Hello"
P

with=()
if [[ -n "$PUBLISHED" ]]; then
  gzip -dc "$PUBLISHED" >"$WORK/published"
  with=("$WORK/published")
fi

case "$(uname -s)" in
  Linux)
    "$PLAYER" --export "$WORK/game" "$WORK/check" linux ${with[@]+"${with[@]}"}
    said="$("$WORK/check" --check)"
    ;;
  Darwin)
    "$PLAYER" --export "$WORK/game" "$WORK/check.zip" macos ${with[@]+"${with[@]}"}
    # Opened as the Finder does.
    ditto -x -k "$WORK/check.zip" "$WORK/out"
    app="$WORK/out/Check me.app"
    plutil -lint "$app/Contents/Info.plist"
    codesign --verify --verbose=2 "$app/Contents/MacOS/orbe-player"
    said="$("$app/Contents/MacOS/orbe-player" --check)"
    ;;
  *)
    "$PLAYER" --export "$WORK/game" "$WORK/check.exe" windows ${with[@]+"${with[@]}"} | cat
    said="$("$WORK/check.exe" --check | tr -d '\r')"
    ;;
esac
echo "$said"
grep -q '^Check me: ok .* 0 problems' <<<"$said"
echo "the exported game starts"

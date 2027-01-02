#!/usr/bin/env bash
# Build and package Orbe for Linux (x86_64):
#
#   $DIST/orbe-<version>-linux-x86_64.AppImage  any distro with glibc >= the build host's
#   $DIST/orbe-<version>-linux-x86_64.AppImage.zsync  delta updates (needs zsyncmake)
#   $DIST/orbe-<version>-linux-x86_64.deb       Debian, Ubuntu, Mint, Pop!_OS, ...
#   $DIST/orbe-<version>-linux-x86_64.rpm       Fedora, openSUSE, RHEL, ...
#   $DIST/orbe-<version>-linux-x86_64.tar.gz    plain FHS-style tree (bin/, share/)
#   $DIST/orbe-<version>-player-linux-x86_64.gz the player alone, which the editor brings on the
#                                               other systems to export games for this one
#
# Usage: packaging/linux/package.sh [--skip-build] [--formats "appimage deb rpm tar"]
#
# Needs: a stable Rust toolchain (cargo); nfpm for deb/rpm
# (https://nfpm.goreleaser.com); appimagetool for the AppImage (downloaded if missing). Build on
# an old distro (CI: Ubuntu 22.04, glibc 2.35) so the binary runs on newer ones.
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/linux"
APP_ID=dev.danielmiguelt.Orbe

SKIP_BUILD=0
FORMATS="appimage deb rpm tar"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --formats) FORMATS="$2"; shift 2 ;;
    -h | --help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

ARCH="$(uname -m)"
case "$ARCH" in
  x86_64) DEB_ARCH=amd64 ;;
  *) echo "unsupported architecture $ARCH" >&2; exit 2 ;;
esac
export ORBE_MAINTAINER="${ORBE_MAINTAINER:-Nodalia <https://github.com/getnodalia/orbe/issues>}"
BASENAME="orbe-$VERSION-linux-$ARCH"

echo "==> Orbe $VERSION for Linux $ARCH ($FORMATS)"

# The editor is installed as `orbe`, with the player that exported games carry beside it.
BIN="$ROOT/target/release/orbe-studio"
PLAYER="$ROOT/target/release/orbe-player"
# The player as a web page, for games exported for the web.
PAGE="$ROOT/target/release/orbe-player.html"
if [[ "$SKIP_BUILD" = 0 ]]; then
  (cd "$ROOT" && cargo build --release --locked -p orbe-studio -p orbe-player &&
    cargo run --locked -p orbe-page -- "$PAGE")
fi
[[ -x "$BIN" ]] || { echo "error: $BIN is missing" >&2; exit 1; }
[[ -x "$PLAYER" ]] || { echo "error: $PLAYER is missing" >&2; exit 1; }
[[ -s "$PAGE" ]] || { echo "error: $PAGE is missing" >&2; exit 1; }

WORK="$ROOT/dist-work/linux-package"
STAGE="$WORK/root"
rm -rf "$WORK"

# ---- stage an FHS tree (shared by every format) -------------------------------------------------
install -Dm755 "$BIN" "$STAGE/usr/bin/orbe"
install -Dm755 "$PLAYER" "$STAGE/usr/bin/orbe-player"
install -Dm644 "$PAGE" "$STAGE/usr/share/orbe/orbe-player.html"
install -Dm644 "$HERE/$APP_ID.desktop" "$STAGE/usr/share/applications/$APP_ID.desktop"
install -Dm644 "$HERE/$APP_ID.mime.xml" "$STAGE/usr/share/mime/packages/$APP_ID.xml"
mkdir -p "$STAGE/usr/share/metainfo"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@DATE@/$ORBE_BUILD_DATE/g" \
  "$HERE/$APP_ID.metainfo.xml.in" >"$STAGE/usr/share/metainfo/$APP_ID.metainfo.xml"
# The Linux icon set (Colloid grid): misc/logo/hicolor, made by nodalia-design's icon-set.py.
for dir in "$ROOT"/misc/logo/hicolor/*/apps; do
  size="$(basename "$(dirname "$dir")")"
  for file in "$dir"/"$APP_ID".*; do
    install -Dm644 "$file" "$STAGE/usr/share/icons/hicolor/$size/apps/$(basename "$file")"
  done
done
# Licences and notices: the MIT licence and every third-party notice travel with the package.
install -Dm644 "$ROOT/LICENSE.txt" "$STAGE/usr/share/doc/orbe/LICENSE.txt"
install -Dm644 "$ROOT/COPYRIGHT.txt" "$STAGE/usr/share/doc/orbe/COPYRIGHT.txt"
install -Dm644 "$ROOT/NOTICE" "$STAGE/usr/share/doc/orbe/NOTICE"

if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$STAGE/usr/share/applications/$APP_ID.desktop"
fi
if command -v appstreamcli >/dev/null; then
  appstreamcli validate --no-net --explain "$STAGE/usr/share/metainfo/$APP_ID.metainfo.xml"
fi

has() { local format="$1"; case " $FORMATS " in *" $format "*) return 0 ;; *) return 1 ;; esac; }

# ---- .tar.gz ------------------------------------------------------------------------------------
if has tar; then
  mkdir -p "$WORK/tar"
  cp -R "$STAGE/usr" "$WORK/tar/$BASENAME"
  tar -C "$WORK/tar" -czf "$DIST/$BASENAME.tar.gz" "$BASENAME"
  echo "wrote $DIST/$BASENAME.tar.gz"
fi

# ---- .deb / .rpm --------------------------------------------------------------------------------
if has deb || has rpm; then
  command -v nfpm >/dev/null || { echo "error: nfpm not found (https://nfpm.goreleaser.com/install/)" >&2; exit 1; }
  export VERSION
  export NFPM_ARCH="$DEB_ARCH"
  # nfpm expands env vars in fields like `version` and `arch`, but not in `contents[].src`.
  sed "s|\${STAGE}|$STAGE|g" "$HERE/nfpm.yaml" >"$WORK/nfpm.yaml"
  for fmt in deb rpm; do
    if has "$fmt"; then (cd "$ROOT" && nfpm package -f "$WORK/nfpm.yaml" -p "$fmt" -t "$DIST/$BASENAME.$fmt"); fi
  done
fi

# ---- AppImage -----------------------------------------------------------------------------------
if has appimage; then
  APPDIR="$WORK/Orbe.AppDir"
  cp -R "$STAGE" "$APPDIR"
  ln -s usr/bin/orbe "$APPDIR/AppRun"
  cp "$HERE/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
  cp "$ROOT/misc/logo/icon.png" "$APPDIR/$APP_ID.png"
  ln -s "$APP_ID.png" "$APPDIR/.DirIcon"

  TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
  if [[ -z "$TOOL" ]]; then
    TOOL="$WORK/appimagetool-$ARCH.AppImage"
    curl --proto '=https' -fsSL -o "$TOOL" \
      "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
    chmod +x "$TOOL"
  fi
  OUT="$(cd "$DIST" && pwd)/$BASENAME.AppImage"
  APPDIR="$(cd "$APPDIR" && pwd)"
  TOOL="$(cd "$(dirname "$TOOL")" && pwd)/$(basename "$TOOL")"
  rm -f "$OUT.zsync"
  # Update information: AppImageUpdate reads it from the file and fetches only the blocks that
  # changed in a newer release, through the .zsync published next to each AppImage.
  REPO="${GITHUB_REPOSITORY:-getnodalia/orbe}"
  UPDATE_INFO="gh-releases-zsync|${REPO%%/*}|${REPO#*/}|latest|orbe-*-linux-$ARCH.AppImage.zsync"
  # Extract-and-run works without FUSE (containers, CI). With zsyncmake on the host appimagetool
  # also writes the .zsync, into its working directory, hence the cd.
  (cd "$DIST" && ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream -u "$UPDATE_INFO" "$APPDIR" "$OUT")
  echo "wrote $OUT"
  if [[ ! -s "$OUT.zsync" ]]; then
    warn "zsyncmake not found, so $OUT.zsync was not written; AppImage delta updates need it"
  fi
fi

# The name crates/studio/src/players.rs asks for.
gzip -9 -n -c "$PLAYER" >"$DIST/orbe-$VERSION-player-linux-$ARCH.gz"

"$STAGE/usr/bin/orbe" --version
echo "==> done"
ls -lh "$DIST"

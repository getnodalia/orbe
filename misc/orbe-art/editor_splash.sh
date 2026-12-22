#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Draws main/splash_editor.png, the loading banner of the project manager and the editor: the
# picture in a rounded island beside the app icon, the name and the painter. Needs ImageMagick, a
# static semibold Sora and Inter Regular.
#
#     misc/orbe-art/editor_splash.sh Sora-SemiBold.ttf Inter-Regular.ttf
set -euo pipefail
cd "$(dirname "$0")/../.."
sora=$1 inter=$2
background='#1d2029' # boot_splash_editor_bg_color in main/main_builders.py
island=$(mktemp --suffix=.png)
trap 'rm -f "$island"' EXIT
convert assets/splash/orbe.jpg -resize '642x584^' -gravity center -extent 642x584 \
	\( -size 642x584 xc:black -fill white -draw 'roundrectangle 0,0 641,583 14,14' \) \
	-alpha off -compose CopyOpacity -composite "$island"
convert -size 960x600 "xc:$background" "$island" -gravity northwest -geometry +310+8 -compose over -composite \
	\( misc/logo/hicolor/128x128/apps/dev.danielmiguelt.Orbe.png -resize 56x56 \) -geometry +30+32 -composite \
	-font "$sora" -fill '#f2f4f8' -pointsize 36 -annotate +30+100 'Orbe' \
	-font "$inter" -fill '#a3a9b8' -pointsize 13 -gravity southwest -annotate +30+30 'Thomas Cole, 1833' \
	-strip -define png:compression-level=9 main/splash_editor.png

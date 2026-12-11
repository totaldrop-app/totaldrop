#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Render the Android launcher icons from the mark's geometry (ADR 0030,
# docs/tasarim.md, "The mark: Beam Drop"). Run after changing the mark;
# commit the PNGs it writes.
#
#   packaging/render-icons.sh
#
# Needs rsvg-convert (librsvg).
set -eu
cd "$(dirname "$0")/.."
res=app/android/app/src/main/res
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# The Beam Drop mark in its 112-unit box; $1 = colour.
mark() {
  printf '<path fill="%s" d="M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z"/>' "$1"
}

# Adaptive icon layers: a 108-unit canvas on the Obsidian Ink background
# (values/ic_launcher_background.xml), the mark's 112-unit box centred on
# it. The apex (56, 13) is the point furthest from the box centre (56, 56),
# 43 units away. At 0.59 it sits 25.37 dp from the centre: 10.63 dp inside
# the 72 dp circle mask (36 dp radius) so it keeps generous clear space
# inside every launcher shape (#261, #840).
layer() {
  printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108"><g transform="translate(20.96 20.96) scale(0.59)">%s</g></svg>' "$(mark "$1")"
}
layer '#F2F4F8' > "$tmp/foreground.svg"
layer '#FFFFFF' > "$tmp/monochrome.svg"

# Legacy icon for launchers without adaptive icons: Chalk White on Obsidian Ink.
printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 112 112"><rect width="112" height="112" rx="22" fill="#14161D"/><g transform="translate(17.92 17.92) scale(0.68)">%s</g></svg>' \
  "$(mark '#F2F4F8')" > "$tmp/legacy.svg"

for d in mdpi:1 hdpi:1.5 xhdpi:2 xxhdpi:3 xxxhdpi:4; do
  name=${d%%:*}; k=${d#*:}
  layer=$(awk "BEGIN { print int(108 * $k) }")
  icon=$(awk "BEGIN { print int(48 * $k) }")
  rsvg-convert -w "$layer" -h "$layer" "$tmp/foreground.svg" -o "$res/mipmap-$name/ic_launcher_foreground.png"
  rsvg-convert -w "$layer" -h "$layer" "$tmp/monochrome.svg" -o "$res/mipmap-$name/ic_launcher_monochrome.png"
  rsvg-convert -w "$icon" -h "$icon" "$tmp/legacy.svg" -o "$res/mipmap-$name/ic_launcher.png"
done
echo "icons written to $res"

#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Unit tests for packaging/stores/prepare-omarchy.sh (#789).
#
#   dash packaging/stores/test-prepare-omarchy.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
prep=$here/prepare-omarchy.sh
real_pb=$root/packaging/arch/PKGBUILD
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

ver=$(sed -n 's/^_ver=\(.*\)$/\1/p' "$real_pb" | head -n 1)
pkgver=$(printf '%s' "$ver" | LC_ALL=C tr '-' '_')
src_sha=1111111111111111111111111111111111111111111111111111111111111111

pass_msg() { echo "ok   $1"; }
fail_msg() { echo "FAIL $1: $2"; failed=1; }

expect_fail() {
  name=$1 msg=$2
  shift 2
  if sh "$prep" "$@" > "$tmp/out" 2>&1; then
    fail_msg "$name" "unexpectedly passed"
    sed 's/^/     /' "$tmp/out"
  elif grep -qF -- "$msg" "$tmp/out"; then
    pass_msg "$name"
  else
    fail_msg "$name" "expected error containing \"$msg\""
    sed 's/^/     /' "$tmp/out"
  fi
}

# 1. Stage prerelease tag from real PKGBUILD with full JSON & regex validation.
out1="$tmp/out1"
if sh "$prep" --tag "linux-v$ver" --source-sha256 "$src_sha" --out "$out1" > "$tmp/out" 2>&1; then
  pb="$out1/pkgbuilds/totaldrop/PKGBUILD"
  meta="$out1/pkgbuilds/totaldrop/.omarchy/package.json"
  if grep -qxF "pkgver=$pkgver" "$pb" &&
     grep -qxF "arch=('x86_64' 'aarch64')" "$pb" &&
     grep -qxF "sha256sums=('$src_sha')" "$pb" &&
     ! grep -qF "SKIP" "$pb" &&
     grep -qF '"allow_prerelease": true' "$meta" &&
     grep -qF '"qt6-base"' "$meta" &&
     ! grep -qF '"release_ring"' "$meta" &&
     [ -s "$out1/PR_INSTRUCTIONS.md" ]; then
    pass_msg "prerelease Omarchy staging generates valid PKGBUILD and .omarchy/package.json"
  else
    fail_msg "prerelease Omarchy staging" "unexpected staged contents"
    sed 's/^/     /' "$pb"
  fi
else
  fail_msg "prerelease Omarchy staging" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

# 2. Stable 1.0.0 tag omits allow_prerelease and validates regex match.
sed 's/^_ver=.*/_ver=1.0.0/' "$real_pb" > "$tmp/stable.PKGBUILD"
out2="$tmp/out2"
if sh "$prep" --pkgbuild "$tmp/stable.PKGBUILD" --tag "linux-v1.0.0" \
  --source-sha256 "$src_sha" --out "$out2" > "$tmp/out" 2>&1; then
  meta2="$out2/pkgbuilds/totaldrop/.omarchy/package.json"
  if grep -qxF "pkgver=1.0.0" "$out2/pkgbuilds/totaldrop/PKGBUILD" &&
     ! grep -qF "allow_prerelease" "$meta2"; then
    pass_msg "stable release Omarchy staging omits allow_prerelease"
  else
    fail_msg "stable release Omarchy staging" "unexpected metadata"
  fi
else
  fail_msg "stable release Omarchy staging" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

# 3. Negative cases: SKIP, bad SHA-256, tag mismatch, bad prefix, $startdir.
expect_fail "rejects SKIP checksum" "forbids 'SKIP'" \
  --tag "linux-v$ver" --source-sha256 SKIP --out "$tmp/bad1" --no-check
expect_fail "rejects uppercase hex checksum" "64 lowercase hex" \
  --tag "linux-v$ver" --source-sha256 "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" \
  --out "$tmp/bad2" --no-check
expect_fail "rejects tag prefix mismatch" "must start with 'linux-v'" \
  --tag "v$ver" --source-sha256 "$src_sha" --out "$tmp/bad3" --no-check
expect_fail "rejects PKGBUILD version mismatch" "version mismatch" \
  --tag "linux-v9.9.9" --source-sha256 "$src_sha" --out "$tmp/bad4" --no-check

sed 's|packaging/linux/install.sh|$startdir/install.sh|' "$real_pb" > "$tmp/startdir.PKGBUILD"
expect_fail "rejects forbidden \$startdir reference" "forbidden \$startdir" \
  --pkgbuild "$tmp/startdir.PKGBUILD" --tag "linux-v$ver" \
  --source-sha256 "$src_sha" --out "$tmp/bad5" --no-check

sed 's|packaging/linux/install.sh|${startdir:-/tmp}/install.sh|' "$real_pb" > "$tmp/startdir-default.PKGBUILD"
expect_fail "rejects forbidden \${startdir:-...} expansion" "forbidden \$startdir" \
  --pkgbuild "$tmp/startdir-default.PKGBUILD" --tag "linux-v$ver" \
  --source-sha256 "$src_sha" --out "$tmp/bad6" --no-check

exit $failed

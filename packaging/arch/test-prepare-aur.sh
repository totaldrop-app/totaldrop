#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Unit tests for packaging/arch/prepare-aur.sh (#34).
# Runs under dash without Docker or makepkg by passing --no-srcinfo.
#
#   dash packaging/arch/test-prepare-aur.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
prep=$here/prepare-aur.sh
real_pb=$here/PKGBUILD
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

ver=$(sed -n 's/^_ver=\(.*\)$/\1/p' "$real_pb" | head -1)
pkgver=$(printf '%s' "$ver" | tr '-' '_')
src_sha=1111111111111111111111111111111111111111111111111111111111111111
bin_sha=2222222222222222222222222222222222222222222222222222222222222222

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

# 1. Source-only AUR staging from the real PKGBUILD.
out1="$tmp/out1"
if sh "$prep" --tag "linux-v$ver" --source-sha256 "$src_sha" --out "$out1" --no-srcinfo > "$tmp/out" 2>&1; then
  if grep -qxF "sha256sums=('$src_sha')" "$out1/totaldrop/PKGBUILD" &&
     ! grep -qF "SKIP" "$out1/totaldrop/PKGBUILD" &&
     [ ! -e "$out1/totaldrop-bin" ]; then
    pass_msg "source-only staging stamps sha256 and removes SKIP"
  else
    fail_msg "source-only staging" "unexpected PKGBUILD contents"
  fi
else
  fail_msg "source-only staging" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

# 2. Both totaldrop and totaldrop-bin via SHA256SUMS (with custom upstream pkgrel 2).
cat > "$tmp/SHA256SUMS" <<EOF
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  totaldrop_${ver}-1_amd64.deb
$bin_sha  totaldrop-${pkgver}-2-x86_64.pkg.tar.zst
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  totaldrop-${ver}-x86_64.flatpak
EOF

out2="$tmp/out2"
if sh "$prep" --tag "linux-v$ver" --source-sha256 "$src_sha" \
  --sha256sums "$tmp/SHA256SUMS" --out "$out2" --no-srcinfo > "$tmp/out" 2>&1; then
  bin_pb="$out2/totaldrop-bin/PKGBUILD"
  if grep -qxF "pkgname=totaldrop-bin" "$bin_pb" &&
     grep -qxF "_ver=$ver" "$bin_pb" &&
     grep -qxF "_upstream_rel=2" "$bin_pb" &&
     grep -qxF "arch=('x86_64')" "$bin_pb" &&
     grep -qxF "provides=('totaldrop')" "$bin_pb" &&
     grep -qxF "conflicts=('totaldrop')" "$bin_pb" &&
     grep -qxF "sha256sums_x86_64=('$bin_sha')" "$bin_pb" &&
     grep -qF "totaldrop-\$pkgver-\$_upstream_rel-\$CARCH.pkg.tar.zst" "$bin_pb" &&
     grep -qF "'libgcc' 'libstdc++' 'glibc'" "$bin_pb" &&
     grep -qF "'nautilus-python:" "$bin_pb" &&
     grep -qF 'mv "$pkgdir/usr/share/licenses/totaldrop" "$pkgdir/usr/share/licenses/$pkgname"' "$bin_pb" &&
     ! grep -qF "SKIP" "$bin_pb"; then
    pass_msg "SHA256SUMS staging writes totaldrop and totaldrop-bin PKGBUILDs"
  else
    fail_msg "SHA256SUMS staging" "missing expected lines in totaldrop-bin/PKGBUILD"
    sed 's/^/     /' "$bin_pb"
  fi
else
  fail_msg "SHA256SUMS staging" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

# 3. Idempotency: re-running into the same directory produces identical files.
cp "$out2/totaldrop/PKGBUILD" "$tmp/snap_src"
cp "$out2/totaldrop-bin/PKGBUILD" "$tmp/snap_bin"
if sh "$prep" --tag "linux-v$ver" --source-sha256 "$src_sha" \
  --sha256sums "$tmp/SHA256SUMS" --out "$out2" --no-srcinfo > /dev/null 2>&1 &&
  cmp -s "$tmp/snap_src" "$out2/totaldrop/PKGBUILD" &&
  cmp -s "$tmp/snap_bin" "$out2/totaldrop-bin/PKGBUILD"; then
  pass_msg "idempotent re-run produces identical PKGBUILDs"
else
  fail_msg "idempotent re-run" "output differed"
fi

# 4. Direct --bin-sha256 mode.
out3="$tmp/out3"
if sh "$prep" --tag "linux-v$ver" --source-sha256 "$src_sha" \
  --bin-sha256 "$bin_sha" --out "$out3" --no-srcinfo > /dev/null 2>&1 &&
  grep -qxF "_upstream_rel=1" "$out3/totaldrop-bin/PKGBUILD" &&
  grep -qxF "sha256sums_x86_64=('$bin_sha')" "$out3/totaldrop-bin/PKGBUILD"; then
  pass_msg "--bin-sha256 mode works"
else
  fail_msg "--bin-sha256 mode" "unexpected output"
fi

# 5. Parentheses inside quoted optdepends descriptions do not truncate the array.
sed "s/in the Nautilus menu'/in the Nautilus (GNOME Files) menu'/" "$real_pb" > "$tmp/paren.PKGBUILD"
out4="$tmp/out4"
if sh "$prep" --pkgbuild "$tmp/paren.PKGBUILD" --tag "linux-v$ver" \
  --source-sha256 "$src_sha" --bin-sha256 "$bin_sha" --out "$out4" --no-srcinfo > /dev/null 2>&1 &&
  grep -qF "in the Nautilus (GNOME Files) menu'" "$out4/totaldrop-bin/PKGBUILD" &&
  grep -qF "qadwaitadecorations-qt6:" "$out4/totaldrop-bin/PKGBUILD"; then
  pass_msg "quoted parentheses in optdepends preserved"
else
  fail_msg "quoted parentheses in optdepends" "array truncated"
fi

# 6. Error validation cases.
expect_fail "missing --tag" "--tag is required" \
  --source-sha256 "$src_sha" --out "$tmp/e1" --no-srcinfo

expect_fail "wrong tag prefix" "must start with 'linux-v'" \
  --tag "v$ver" --source-sha256 "$src_sha" --out "$tmp/e2" --no-srcinfo

expect_fail "shell chars in tag" "invalid version in --tag" \
  --tag "linux-v0.3.0;id" --source-sha256 "$src_sha" --out "$tmp/e3" --no-srcinfo

expect_fail "tag version mismatch with PKGBUILD" "version mismatch" \
  --tag "linux-v9.9.9" --source-sha256 "$src_sha" --out "$tmp/e4" --no-srcinfo

expect_fail "SKIP rejected as source-sha256" "forbids 'SKIP'" \
  --tag "linux-v$ver" --source-sha256 SKIP --out "$tmp/e5" --no-srcinfo

expect_fail "uppercase hex rejected" "64 lowercase hex" \
  --tag "linux-v$ver" --source-sha256 "$(printf '%s' "$src_sha" | tr '1' 'A')" --out "$tmp/e6" --no-srcinfo

expect_fail "short sha256 rejected" "64 lowercase hex" \
  --tag "linux-v$ver" --source-sha256 "deadbeef" --out "$tmp/e7" --no-srcinfo

expect_fail "SKIP rejected as bin-sha256" "forbids 'SKIP'" \
  --tag "linux-v$ver" --source-sha256 "$src_sha" --bin-sha256 SKIP --out "$tmp/e8" --no-srcinfo

expect_fail "mutually exclusive bin flags" "mutually exclusive" \
  --tag "linux-v$ver" --source-sha256 "$src_sha" --bin-sha256 "$bin_sha" \
  --sha256sums "$tmp/SHA256SUMS" --out "$tmp/e9" --no-srcinfo

# SHA256SUMS failure cases.
printf 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  totaldrop_%s-1_amd64.deb\n' "$ver" > "$tmp/no-arch.sums"
expect_fail "SHA256SUMS missing Arch package" "no x86_64 Arch package found" \
  --tag "linux-v$ver" --source-sha256 "$src_sha" --sha256sums "$tmp/no-arch.sums" --out "$tmp/e10" --no-srcinfo

printf 'not-a-valid-checksum-line\n' > "$tmp/bad.sums"
expect_fail "malformed SHA256SUMS line" "malformed SHA256SUMS line 1" \
  --tag "linux-v$ver" --source-sha256 "$src_sha" --sha256sums "$tmp/bad.sums" --out "$tmp/e11" --no-srcinfo

cat > "$tmp/dup.sums" <<EOF
$bin_sha  totaldrop-${pkgver}-1-x86_64.pkg.tar.zst
$bin_sha  totaldrop-${pkgver}-1-x86_64.pkg.tar.zst
EOF
expect_fail "duplicate SHA256SUMS entry" "duplicate entry in SHA256SUMS" \
  --tag "linux-v$ver" --source-sha256 "$src_sha" --sha256sums "$tmp/dup.sums" --out "$tmp/e12" --no-srcinfo

cat > "$tmp/two-arch.sums" <<EOF
$bin_sha  totaldrop-${pkgver}-1-x86_64.pkg.tar.zst
$src_sha  totaldrop-${pkgver}-2-x86_64.pkg.tar.zst
EOF
expect_fail "multiple Arch packages in SHA256SUMS" "multiple x86_64 Arch packages" \
  --tag "linux-v$ver" --source-sha256 "$src_sha" --sha256sums "$tmp/two-arch.sums" --out "$tmp/e13" --no-srcinfo

# Broken source PKGBUILD missing sha256sums=('SKIP').
sed "s/^sha256sums=('SKIP')$/sha256sums=('deadbeef')/" "$real_pb" > "$tmp/no-skip.PKGBUILD"
expect_fail "source PKGBUILD without SKIP placeholder" "expected exactly one sha256sums" \
  --pkgbuild "$tmp/no-skip.PKGBUILD" --tag "linux-v$ver" --source-sha256 "$src_sha" --out "$tmp/e14" --no-srcinfo

# 7. Multi-arch 4-arch SHA256SUMS (x86_64, aarch64, armv7h, riscv64).
arm64_sha=3333333333333333333333333333333333333333333333333333333333333333
armv7_sha=4444444444444444444444444444444444444444444444444444444444444444
riscv_sha=5555555555555555555555555555555555555555555555555555555555555555
cat > "$tmp/multi.sums" <<EOF
$bin_sha  totaldrop-${pkgver}-3-x86_64.pkg.tar.zst
$arm64_sha  totaldrop-${pkgver}-3-aarch64.pkg.tar.zst
$armv7_sha  totaldrop-${pkgver}-3-armv7h.pkg.tar.zst
$riscv_sha  totaldrop-${pkgver}-3-riscv64.pkg.tar.zst
EOF
out_multi="$tmp/out_multi"
if sh "$prep" --tag "linux-v$ver" --source-sha256 "$src_sha" \
  --sha256sums "$tmp/multi.sums" --out "$out_multi" --no-srcinfo > "$tmp/out" 2>&1; then
  mb="$out_multi/totaldrop-bin/PKGBUILD"
  if grep -qxF "arch=('x86_64' 'aarch64' 'armv7h' 'riscv64')" "$mb" &&
     grep -qxF "_upstream_rel=3" "$mb" &&
     grep -qxF "sha256sums_x86_64=('$bin_sha')" "$mb" &&
     grep -qxF "sha256sums_aarch64=('$arm64_sha')" "$mb" &&
     grep -qxF "sha256sums_armv7h=('$armv7_sha')" "$mb" &&
     grep -qxF "sha256sums_riscv64=('$riscv_sha')" "$mb" &&
     grep -qF "bsdtar --no-same-owner" "$mb"; then
    pass_msg "multi-arch 4-arch SHA256SUMS generates per-arch sources and checksums"
  else
    fail_msg "multi-arch 4-arch SHA256SUMS" "missing expected per-arch lines"
    sed 's/^/     /' "$mb"
  fi
else
  fail_msg "multi-arch 4-arch SHA256SUMS" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

# 8. Mismatched pkgrel across Arch architectures is rejected.
cat > "$tmp/mismatch-rel.sums" <<EOF
$bin_sha  totaldrop-${pkgver}-1-x86_64.pkg.tar.zst
$arm64_sha  totaldrop-${pkgver}-2-aarch64.pkg.tar.zst
EOF
expect_fail "mismatched Arch pkgrel across architectures" "mismatched Arch pkgrel" \
  --tag "linux-v$ver" --source-sha256 "$src_sha" --sha256sums "$tmp/mismatch-rel.sums" --out "$tmp/e15" --no-srcinfo

exit "$failed"

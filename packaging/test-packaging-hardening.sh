#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Regression tests for packaging security hardening (#770):
# - test-install.sh fails fast on non-numeric LIFE or missing Wayland socket
#   and never expands untrusted package names inside the container shell command
# - compare-packages.sh rejects totaldrop-desktop binaries that keep .rodata,
#   NEEDED, and .text size identical while altering .data or defined symbols
# - build.sh excludes app/android and app/ios from source tarballs
set -eu

here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Install a fake docker binary ahead of PATH before all rejection tests so
# any unexpected docker invocation records a marker and fails immediately.
mkdir -p "$tmp/bin" "$tmp/empty-xdg"
cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
echo "FAIL: docker was invoked despite invalid inputs: $*" > "$DOCKER_CALLED"
exit 99
EOF
chmod +x "$tmp/bin/docker"

# 1. test-install.sh rejects non-numeric LIFE before touching docker.
touch "$tmp/fake.deb"
rm -f "$tmp/docker-called"
rc=0
DOCKER_CALLED="$tmp/docker-called" PATH="$tmp/bin:$PATH" LIFE="6; touch $tmp/pwned" \
  sh "$here/test-install.sh" "$tmp/fake.deb" >/dev/null 2>&1 || rc=$?
if [ "$rc" -ne 2 ]; then
  echo "FAIL: test-install.sh returned $rc instead of 2 for non-numeric LIFE" >&2
  exit 1
fi
test ! -e "$tmp/pwned"
test ! -e "$tmp/docker-called"

# 2. test-install.sh fails fast when WAYLAND=1 and no wayland-* socket exists.
rm -f "$tmp/docker-called"
rc=0
DOCKER_CALLED="$tmp/docker-called" PATH="$tmp/bin:$PATH" XDG_RUNTIME_DIR="$tmp/empty-xdg" WAYLAND=1 \
  sh "$here/test-install.sh" "$tmp/fake.deb" >/dev/null 2>&1 || rc=$?
if [ "$rc" -ne 1 ]; then
  echo "FAIL: test-install.sh returned $rc instead of 1 for missing Wayland socket" >&2
  exit 1
fi
test ! -e "$tmp/docker-called"

# 3. test-install.sh passes filenames with shell metacharacters safely via -e
#    and a single-quoted container script (no command substitution expansion).
cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
for arg in "$@"; do
  printf '%s\n' "$arg"
done > "$OUT_ARGS"
EOF
chmod +x "$tmp/bin/docker"
tricky="$tmp/pkg-\$(touch pwned2).deb"
touch "$tricky"
(cd "$tmp" && OUT_ARGS="$tmp/docker-args.txt" PATH="$tmp/bin:$PATH" WAYLAND=0 \
  sh "$here/test-install.sh" "$tricky")
test ! -e "$tmp/pwned2"
grep -F -- 'PKG_NAME=pkg-$(touch pwned2).deb' "$tmp/docker-args.txt" >/dev/null
grep -F -- '"/pkg/$PKG_NAME"' "$tmp/docker-args.txt" >/dev/null

# 4. compare-packages.sh detects .data mutation even when .rodata, NEEDED,
#    and .text size stay identical (requires cc, dpkg-deb, objcopy, readelf).
if command -v cc >/dev/null 2>&1 && command -v dpkg-deb >/dev/null 2>&1 &&
   command -v objcopy >/dev/null 2>&1 && command -v readelf >/dev/null 2>&1; then
  make_deb() {
    val=$1
    dir=$2
    mkdir -p "$dir/root/DEBIAN" "$dir/root/usr/bin"
    cat > "$dir/root/DEBIAN/control" <<'EOF'
Package: totaldrop
Version: 0.0.1
Architecture: amd64
Maintainer: Test <test@example.com>
Description: test package
EOF
    cat > "$dir/main.c" <<EOF
#include <stdio.h>
volatile int mutable_flag = $val;
int main(void) { return mutable_flag; }
EOF
    cc -O2 "$dir/main.c" -o "$dir/root/usr/bin/totaldrop-desktop"
    mkdir -p "$dir/out"
    dpkg-deb --build "$dir/root" "$dir/out/totaldrop_0.0.1_amd64.deb" >/dev/null
  }
  make_deb 1 "$tmp/deb1"
  make_deb 2 "$tmp/deb2"
  if sh "$here/compare-packages.sh" "$tmp/deb1/out" "$tmp/deb2/out" >/dev/null 2>&1; then
    echo "FAIL: compare-packages.sh ignored a .data difference in totaldrop-desktop" >&2
    exit 1
  fi
fi

# 5. test-install.sh rejects LIFE=0 (which would disable timeout).
cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
echo "FAIL: docker was invoked despite LIFE=0: $*" > "$DOCKER_CALLED"
exit 99
EOF
chmod +x "$tmp/bin/docker"
rm -f "$tmp/docker-called"
rc=0
DOCKER_CALLED="$tmp/docker-called" PATH="$tmp/bin:$PATH" LIFE="0" \
  sh "$here/test-install.sh" "$tmp/fake.deb" >/dev/null 2>&1 || rc=$?
if [ "$rc" -ne 2 ]; then
  echo "FAIL: test-install.sh returned $rc instead of 2 for LIFE=0" >&2
  exit 1
fi
test ! -e "$tmp/docker-called"

# 6. build.sh excludes app/android and app/ios, passes CARGO_HOME=/tmp/cargo
#    for all containers, and Dockerfiles never leave /opt/rustup or /opt/cargo
#    world-writable or grant NOPASSWD: ALL.
grep -F -- '--exclude=./app/android' "$here/build.sh" >/dev/null
grep -F -- '--exclude=./app/ios' "$here/build.sh" >/dev/null
grep -F -- 'chmod 0440 /etc/sudoers.d/builder' "$here/containers/arch.Dockerfile" >/dev/null
if grep -F -- 'NOPASSWD: ALL' "$here/containers/arch.Dockerfile" >/dev/null; then
  echo "FAIL: arch.Dockerfile must not grant NOPASSWD: ALL" >&2
  exit 1
fi
for df in "$here"/containers/*.Dockerfile; do
  if grep -F -- 'a+rwX' "$df" >/dev/null; then
    echo "FAIL: $df must not make directories world-writable (a+rwX)" >&2
    exit 1
  fi
done
for df in appimage arch debian fedora; do
  grep -F -- 'a+rX,go-w /opt/rustup /opt/cargo' "$here/containers/$df.Dockerfile" >/dev/null
  grep -F -- 'ENV CARGO_HOME=/tmp/cargo' "$here/containers/$df.Dockerfile" >/dev/null
done
grep -F -- '-e HOME=/tmp -e CARGO_HOME=/tmp/cargo -e SOURCE_DATE_EPOCH' "$here/build.sh" >/dev/null

# 7. Full RELRO across all Linux recipes, pinned ubuntu-24.04 runners, and
#    SHA256SUMS attestation in linux-release.yml (#1002).
check_relro_count() {
  file=$1
  want=$2
  got=$(grep -v '^[[:space:]]*#' "$here/$file" | grep -cE '(export[[:space:]]+.*RUSTFLAGS|base_a64_rustflags=|RELRO_FLAG[[:space:]]*:=|local[[:space:]]+relro_flag=|RUSTFLAGS:).*-C link-arg=-Wl,-z,relro,-z,now' || true)
  if [ "$got" -lt "$want" ]; then
    echo "FAIL: $file has $got non-comment Full RELRO RUSTFLAGS assignments, expected at least $want" >&2
    exit 1
  fi
}
check_relro_count debian/rules 1
check_relro_count rpm/totaldrop.spec 2
check_relro_count rpm/totaldrop-opensuse.spec 4
check_relro_count arch/PKGBUILD 1
if [ "$(grep -v '^[[:space:]]*#' "$here/arch/PKGBUILD" | grep -cF -- '_append_relro_rustflags' || true)" -lt 3 ]; then
  echo "FAIL: arch/PKGBUILD must define and call _append_relro_rustflags in build() and check()" >&2
  exit 1
fi
check_relro_count alpine/APKBUILD 2
check_relro_count build.sh 2
check_relro_count appimage/build.sh 1
check_relro_count cli/build-linux-cli.sh 1
check_relro_count flatpak/app.totaldrop.TotalDrop.yml 1
check_relro_count snap/snapcraft.yaml 1
if [ "$(grep -v '^[[:space:]]*#' "$here/cli/build-linux-cli.sh" | grep -cF -- '-C link-arg=-z -C link-arg=relro -C link-arg=-z -C link-arg=now' || true)" -lt 1 ]; then
  echo "FAIL: cli/build-linux-cli.sh must pass raw -z relro -z now flags to rust-lld" >&2
  exit 1
fi
if ! grep -v '^[[:space:]]*#' "$here/cli/build-linux-cli.sh" | grep -F -- 'missing GNU_RELRO in' >/dev/null || \
   ! grep -v '^[[:space:]]*#' "$here/cli/build-linux-cli.sh" | grep -F -- 'missing BIND_NOW (Full RELRO) in' >/dev/null || \
   ! grep -v '^[[:space:]]*#' "$here/cli/build-linux-cli.sh" | grep -F -- 'expected DYNAMIC segment in glibc binary' >/dev/null; then
  echo "FAIL: cli/build-linux-cli.sh must verify unconditional GNU_RELRO, DYNAMIC BIND_NOW, and glibc DYNAMIC segment" >&2
  exit 1
fi
if [ "$(grep -v '^[[:space:]]*#' "$here/build.sh" | grep -cF -- '-fstack-clash-protection' || true)" -lt 4 ]; then
  echo "FAIL: build.sh Alpine cross and native CFLAGS/CXXFLAGS must preserve -fstack-clash-protection" >&2
  exit 1
fi
for cfile in appimage/build.sh build.sh; do
  want_c=1
  [ "$cfile" = build.sh ] && want_c=2
  for pat in '-fstack-protector-strong' '-D_GLIBCXX_ASSERTIONS=1' '-Wl,-z,relro -Wl,-z,now'; do
    got_c=$(grep -v '^[[:space:]]*#' "$here/$cfile" | grep -cF -- "$pat" || true)
    if [ "$got_c" -lt "$want_c" ]; then
      echo "FAIL: $cfile has $got_c non-comment '$pat' entries, expected at least $want_c" >&2
      exit 1
    fi
  done
done
# Ensure no non-comment CARGO_TARGET_*_RUSTFLAGS assignment omits Full RELRO.
for rel in rpm/totaldrop-opensuse.spec cli/build-linux-cli.sh; do
  if grep -v '^[[:space:]]*#' "$here/$rel" | grep -E 'CARGO_TARGET_.*_RUSTFLAGS=' | grep -vE '(-Wl,-z,relro,-z,now|-C link-arg=-z -C link-arg=relro -C link-arg=-z -C link-arg=now|base_a64_rustflags)' >/dev/null; then
    echo "FAIL: $rel has a CARGO_TARGET_*_RUSTFLAGS assignment without Full RELRO" >&2
    exit 1
  fi
done
for wf in "$here/../.github/workflows/linux.yml" "$here/../.github/workflows/linux-release.yml"; do
  if grep -v '^[[:space:]]*#' "$wf" | grep -F -- 'ubuntu-latest' >/dev/null; then
    echo "FAIL: $wf must not use floating ubuntu-latest runner" >&2
    exit 1
  fi
done
gen_line=$(grep -nv '^[[:space:]]*#' "$here/../.github/workflows/linux-release.yml" | grep -E 'sha256sum -- \* > (\.\./)?SHA256SUMS' | cut -d: -f1 | head -1 || true)
move_line=$(grep -nv '^[[:space:]]*#' "$here/../.github/workflows/linux-release.yml" | grep -E 'mv \.\./SHA256SUMS( \.\./SHA512SUMS)? \.' | cut -d: -f1 | head -1 || true)
att_line=$(grep -nv '^[[:space:]]*#' "$here/../.github/workflows/linux-release.yml" | grep -E '^[0-9]+:[[:space:]]*subject-path:.*packages/SHA256SUMS' | cut -d: -f1 | head -1 || true)
if [ -z "$gen_line" ] || [ -z "$att_line" ] || [ "$gen_line" -ge "$att_line" ]; then
  echo "FAIL: linux-release.yml must generate SHA256SUMS before attesting packages/SHA256SUMS" >&2
  exit 1
fi
if grep -nv '^[[:space:]]*#' "$here/../.github/workflows/linux-release.yml" | grep -F -- 'sha256sum -- * > ../SHA256SUMS' >/dev/null; then
  if [ -z "$move_line" ] || [ "$move_line" -le "$gen_line" ] || [ "$move_line" -ge "$att_line" ]; then
    echo "FAIL: linux-release.yml must move ../SHA256SUMS into . before attesting packages/SHA256SUMS" >&2
    exit 1
  fi
fi

if [ "$(grep -v '^[[:space:]]*#' "$here/rpm/totaldrop-opensuse.spec" | grep -cF -- 'export RUSTFLAGS="$base_a64_rustflags"' || true)" -lt 2 ]; then
  echo "FAIL: rpm/totaldrop-opensuse.spec must export RUSTFLAGS on aarch64 so Cargo does not ignore -fuse-ld=bfd" >&2
  exit 1
fi
grep -v '^[[:space:]]*#' "$here/debian/rules" | grep -F -- 'findstring $(RELRO_FLAG),$(RUSTFLAGS)' >/dev/null || { echo "FAIL: debian/rules must protect commas via RELRO_FLAG" >&2; exit 1; }
echo "packaging hardening checks passed"

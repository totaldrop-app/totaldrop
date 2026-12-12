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

# 1. test-install.sh rejects non-numeric LIFE before touching docker.
touch "$tmp/fake.deb"
if LIFE="6; touch $tmp/pwned" sh "$here/test-install.sh" "$tmp/fake.deb" >/dev/null 2>&1; then
  echo "FAIL: test-install.sh accepted shell metacharacters in LIFE" >&2
  exit 1
fi
test ! -e "$tmp/pwned"

# 2. test-install.sh fails fast when WAYLAND=1 and no wayland-* socket exists.
# Put a fake docker binary ahead of PATH that would fail the test if called.
mkdir -p "$tmp/bin"
cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
echo "FAIL: docker was invoked despite invalid inputs: $*" >&2
exit 99
EOF
chmod +x "$tmp/bin/docker"
if PATH="$tmp/bin:$PATH" WAYLAND=1 sh "$here/test-install.sh" "$tmp/fake.deb" >/dev/null 2>&1; then
  echo "FAIL: test-install.sh did not reject missing Wayland socket" >&2
  exit 1
fi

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
if LIFE="0" sh "$here/test-install.sh" "$tmp/fake.deb" >/dev/null 2>&1; then
  echo "FAIL: test-install.sh accepted LIFE=0" >&2
  exit 1
fi

# 6. build.sh excludes app/android and app/ios, passes CARGO_HOME=/tmp/cargo
#    for all containers, and Dockerfiles never leave /opt/rustup or /opt/cargo
#    world-writable or grant NOPASSWD: ALL.
grep -F -- '--exclude=./app/android' "$here/build.sh" >/dev/null
grep -F -- '--exclude=./app/ios' "$here/build.sh" >/dev/null
grep -F -- 'chmod 0440 /etc/sudoers.d/builder' "$here/containers/arch.Dockerfile" >/dev/null
! grep -F -- 'NOPASSWD: ALL' "$here/containers/arch.Dockerfile" >/dev/null
for df in "$here"/containers/*.Dockerfile; do
  ! grep -F -- 'a+rwX' "$df" >/dev/null
done
for df in appimage arch debian fedora; do
  grep -F -- 'a+rX,go-w /opt/rustup /opt/cargo' "$here/containers/$df.Dockerfile" >/dev/null
  grep -F -- 'ENV CARGO_HOME=/tmp/cargo' "$here/containers/$df.Dockerfile" >/dev/null
done
grep -F -- '-e HOME=/tmp -e CARGO_HOME=/tmp/cargo -e SOURCE_DATE_EPOCH' "$here/build.sh" >/dev/null

# 7. openSUSE native privilege drop validates numeric TD_UID/TD_GID and drops
#    bounding/inheritable capabilities with --no-new-privs --inh-caps=-all,
#    and cross-arch Docker builds tag images per target architecture.
grep -F -- 'invalid TD_UID' "$here/build.sh" >/dev/null
grep -F -- 'invalid TD_GID' "$here/build.sh" >/dev/null
grep -F -- 'setpriv --reuid="$TD_UID" --regid="$TD_GID" --clear-groups --no-new-privs --inh-caps=-all' "$here/build.sh" >/dev/null
grep -F -- 'image="totaldrop-build-deb-$deb_arch"' "$here/build.sh" >/dev/null
grep -F -- 'image="totaldrop-build-$format-$rpm_arch"' "$here/build.sh" >/dev/null
grep -F -- 'image="totaldrop-build-appimage-$target_arch"' "$here/build.sh" >/dev/null
grep -F -- 'image="totaldrop-build-deb-$target"' "$here/smoke-package.sh" >/dev/null
grep -F -- 'image="totaldrop-build-rpm-$target"' "$here/smoke-package.sh" >/dev/null
grep -F -- 'image="totaldrop-build-opensuse-$target"' "$here/smoke-package.sh" >/dev/null
grep -F -- 'image="totaldrop-build-appimage-$target"' "$here/smoke-package.sh" >/dev/null
grep -F -- 'resolve_image totaldrop-build-deb-riscv64 totaldrop-build-deb' "$here/check-package-contents.sh" >/dev/null
grep -F -- 'resolve_image totaldrop-build-opensuse-riscv64 totaldrop-build-opensuse' "$here/check-package-contents.sh" >/dev/null

echo "packaging hardening checks passed"

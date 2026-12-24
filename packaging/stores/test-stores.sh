#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Unit tests for Linux store & repository staging scripts under
# packaging/stores/ (#789).
#
#   dash packaging/stores/test-stores.sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
tmp=$(mktemp -d)
gpg_tmp=$tmp
if [ "${#tmp}" -gt 65 ]; then
  gpg_tmp=$(TMPDIR=/tmp mktemp -d)
fi
cleanup() {
  if command -v gpgconf >/dev/null 2>&1; then
    for gh in "$gpg_tmp/gnupg" "$gpg_tmp/arch-gnupg" "$gpg_tmp/arch-verify"; do
      if [ -d "$gh" ]; then
        GNUPGHOME="$gh" gpgconf --kill gpg-agent >/dev/null 2>&1 || true
      fi
    done
  fi
  rm -rf -- "$tmp"
  if [ "$gpg_tmp" != "$tmp" ]; then
    rm -rf -- "$gpg_tmp"
  fi
}
trap 'cleanup' EXIT
trap 'cleanup; trap - INT; kill -INT $$' INT
trap 'cleanup; trap - TERM; kill -TERM $$' TERM
trap 'cleanup; trap - HUP; kill -HUP $$' HUP
failed=0

ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/linux/Cargo.toml" | head -n 1)
src_sha256=1111111111111111111111111111111111111111111111111111111111111111
src_sha512=22222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222222

pass_msg() { echo "ok   $1"; }
fail_msg() { echo "FAIL $1: $2"; failed=1; }

expect_fail() {
  name=$1 script=$2 msg=$3
  shift 3
  if sh "$script" "$@" > "$tmp/out" 2>&1; then
    fail_msg "$name" "unexpectedly passed"
    sed 's/^/     /' "$tmp/out"
  elif grep -qF -- "$msg" "$tmp/out"; then
    pass_msg "$name"
  else
    fail_msg "$name" "expected error containing \"$msg\""
    sed 's/^/     /' "$tmp/out"
  fi
}

# --- 1. Flathub staging ---
fh_out="$tmp/flathub"
if sh "$here/prepare-flathub.sh" --tag "linux-v$ver" --source-sha256 "$src_sha256" --out "$fh_out" > "$tmp/out" 2>&1; then
  if grep -qF "url: https://github.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v$ver.tar.gz" "$fh_out/app.totaldrop.TotalDrop.yml" &&
     grep -qF "sha256: $src_sha256" "$fh_out/app.totaldrop.TotalDrop.yml" &&
     ! grep -qE '^[[:space:]]*- type: dir([[:space:]]|$)' "$fh_out/app.totaldrop.TotalDrop.yml" &&
     ! grep -qE '^[[:space:]]*(skip:|- \.git)([[:space:]]|$)' "$fh_out/app.totaldrop.TotalDrop.yml" &&
     grep -qF '"only-arches"' "$fh_out/flathub.json" &&
     [ -s "$fh_out/cargo-sources.json" ] &&
     [ -s "$fh_out/lint-exceptions.json" ] &&
     [ -s "$fh_out/SUBMISSION_CHECKLIST.md" ]; then
    pass_msg "prepare-flathub.sh generates valid YAML manifest without leftover skip entries"
  else
    fail_msg "prepare-flathub.sh" "unexpected output files or leftover skip entries"
  fi
else
  fail_msg "prepare-flathub.sh" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

if command -v ruby >/dev/null 2>&1; then
  if ruby -ryaml -e 'd = YAML.safe_load(File.read(ARGV[0])); raise "bad modules" unless d["modules"].is_a?(Array)' "$fh_out/app.totaldrop.TotalDrop.yml"; then
    pass_msg "prepare-flathub.sh YAML parses cleanly with ruby Psych"
  else
    fail_msg "prepare-flathub.sh YAML parse" "ruby YAML.safe_load failed"
  fi
fi

expect_fail "prepare-flathub rejects bad tag prefix" "$here/prepare-flathub.sh" "must start with 'linux-v'" \
  --tag "v$ver" --source-sha256 "$src_sha256" --out "$tmp/fh-bad1" --skip-cargo-sources
expect_fail "prepare-flathub rejects version mismatch" "$here/prepare-flathub.sh" "version mismatch" \
  --tag "linux-v9.9.9" --source-sha256 "$src_sha256" --out "$tmp/fh-bad-ver" --skip-cargo-sources
expect_fail "prepare-flathub rejects bad sha256" "$here/prepare-flathub.sh" "64 lowercase hex" \
  --tag "linux-v$ver" --source-sha256 "SKIP" --out "$tmp/fh-bad2" --skip-cargo-sources

# --- 2. Homebrew / Linuxbrew tap staging ---
cat > "$tmp/cli.sums" <<'EOF'
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl.tar.gz
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  totaldrop-cli-0.2.0-beta.6-aarch64-unknown-linux-musl.tar.gz
cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc  totaldrop-cli-0.2.0-beta.6-universal-apple-darwin.tar.gz
EOF
hb_out="$tmp/homebrew"
if sh "$here/prepare-homebrew.sh" --tag "cli-v0.2.0-beta.6" --sha256sums "$tmp/cli.sums" --out "$hb_out" > "$tmp/out" 2>&1; then
  f="$hb_out/Formula/totaldrop-cli.rb"
  if grep -qF 'class TotaldropCli < Formula' "$f" &&
     grep -qF 'version "0.2.0-beta.6"' "$f" &&
     grep -qF 'sha256 "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"' "$f" &&
     grep -qF 'sha256 "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"' "$f" &&
     grep -qF 'sha256 "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"' "$f"; then
    pass_msg "prepare-homebrew.sh writes Linux + macOS formula with pinned SHA-256"
  else
    fail_msg "prepare-homebrew.sh" "unexpected formula contents"
    sed 's/^/     /' "$f"
  fi
else
  fail_msg "prepare-homebrew.sh" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

expect_fail "prepare-homebrew rejects linux-v tag" "$here/prepare-homebrew.sh" "must start with 'cli-v'" \
  --tag "linux-v$ver" --sha256sums "$tmp/cli.sums" --out "$tmp/hb-bad1"
expect_fail "prepare-homebrew rejects Cargo.toml version mismatch" "$here/prepare-homebrew.sh" "version mismatch" \
  --tag "cli-v9.9.9" --sha256sums "$tmp/cli.sums" --out "$tmp/hb-bad-ver"
printf 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl.tar.gz\n' > "$tmp/cli-missing-arm.sums"
expect_fail "prepare-homebrew requires aarch64 linux musl" "$here/prepare-homebrew.sh" "aarch64-unknown-linux-musl" \
  --tag "cli-v0.2.0-beta.6" --sha256sums "$tmp/cli-missing-arm.sums" --out "$tmp/hb-bad2"

# --- 3. Self-hosted signed multi-arch APT repository ---
if command -v dpkg-deb >/dev/null 2>&1; then
  mkdir -p "$tmp/debs"
  for arch in amd64 arm64; do
    d="$tmp/deb-src-$arch"
    mkdir -p "$d/DEBIAN" "$d/usr/bin"
    printf '#!/bin/sh\necho totaldrop\n' > "$d/usr/bin/totaldrop"
    chmod 755 "$d/usr/bin/totaldrop"
    cat > "$d/DEBIAN/control" <<EOF
Package: totaldrop
Version: 0.3.0~beta.7-1
Section: net
Priority: optional
Architecture: $arch
Maintainer: TotalDrop <hello@totaldrop.app>
Description: Send files straight to another device
EOF
    dpkg-deb --build "$d" "$tmp/debs/totaldrop_0.3.0-beta.7-1_${arch}.deb" >/dev/null
  done

  apt_out="$tmp/apt-unsigned"
  if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-apt-repo.sh" \
    --debs "$tmp/debs" --out "$apt_out" --unsigned > "$tmp/out" 2>&1; then
    if [ -s "$apt_out/dists/stable/Release" ] &&
       grep -qF "Architectures: amd64 arm64" "$apt_out/dists/stable/Release" &&
       grep -qF "main/binary-amd64/Packages.gz" "$apt_out/dists/stable/Release" &&
       grep -qF "main/binary-arm64/Packages.gz" "$apt_out/dists/stable/Release" &&
       grep -qF "Signed-By: /usr/share/keyrings/totaldrop-archive-keyring.gpg" "$apt_out/totaldrop.sources"; then
      pass_msg "build-apt-repo.sh builds deterministic multi-arch APT repository"
    else
      fail_msg "build-apt-repo.sh (unsigned)" "missing expected Release/sources fields"
    fi
  else
    fail_msg "build-apt-repo.sh (unsigned)" "command failed"
    sed 's/^/     /' "$tmp/out"
  fi

  # Real GPG signing + signature verification with an isolated ephemeral keyring.
  if command -v gpg >/dev/null 2>&1; then
    gnupg_home="$gpg_tmp/gnupg"
    mkdir -p "$gnupg_home"
    chmod 700 "$gnupg_home"
    GNUPGHOME="$gnupg_home" gpg --batch --passphrase '' --quick-generate-key \
      "TotalDrop Test <test@totaldrop.app>" ed25519 sign 1d >/dev/null 2>&1
    fpr=$(GNUPGHOME="$gnupg_home" gpg --with-colons --list-secret-keys | awk -F: '$1=="fpr"{print $10; exit}')
    apt_signed="$tmp/apt-signed"
    if GNUPGHOME="$gnupg_home" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-apt-repo.sh" \
      --debs "$tmp/debs" --out "$apt_signed" --gpg-key "$fpr" > "$tmp/out" 2>&1 &&
      GNUPGHOME="$gnupg_home" gpg --batch --verify "$apt_signed/dists/stable/Release.gpg" "$apt_signed/dists/stable/Release" >/dev/null 2>&1 &&
      GNUPGHOME="$gnupg_home" gpg --batch --verify "$apt_signed/dists/stable/InRelease" >/dev/null 2>&1 &&
      [ -s "$apt_signed/totaldrop-archive-keyring.gpg" ]; then
      pass_msg "build-apt-repo.sh signs Release.gpg, InRelease, and exports minimal keyring"
    else
      fail_msg "build-apt-repo.sh (signed)" "GPG signing or verification failed"
      sed 's/^/     /' "$tmp/out"
    fi
  fi

  # Security regression tests (P0-3, P1-2): multiline header injection, .. traversal, bad --gpg-key, CR in URL.
  expect_fail "build-apt-repo rejects .. path traversal in --suite" "$here/build-apt-repo.sh" "invalid --suite" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-trav1" --suite ".." --unsigned
  expect_fail "build-apt-repo rejects .. path traversal in --component" "$here/build-apt-repo.sh" "invalid --component" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-trav2" --component ".." --unsigned
  expect_fail "build-apt-repo rejects flag-like --component -delete" "$here/build-apt-repo.sh" "invalid --component" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-flag1" --component "-delete" --unsigned
  expect_fail "build-apt-repo rejects flag-like --suite -bad" "$here/build-apt-repo.sh" "invalid --suite" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-flag2" --suite "-bad" --unsigned
  expect_fail "build-apt-repo rejects leading underscore --origin _bad" "$here/build-apt-repo.sh" "invalid --origin" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-flag3" --origin "_bad" --unsigned
  mkdir -p "$tmp/debs-dash"
  cp "$tmp/debs/totaldrop_0.3.0-beta.7-1_amd64.deb" "$tmp/debs-dash/-evil.deb"
  expect_fail "build-apt-repo rejects leading-dash .deb filename" "$here/build-apt-repo.sh" "unsafe .deb filename" \
    --debs "$tmp/debs-dash" --out "$tmp/apt-bad-dashdeb" --unsigned
  nl_origin=$(printf 'TotalDrop\nInjected: yes')
  expect_fail "build-apt-repo rejects multiline header injection in --origin" "$here/build-apt-repo.sh" "invalid --origin" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-nl" --origin "$nl_origin" --unsigned
  expect_fail "build-apt-repo rejects option-like --gpg-key" "$here/build-apt-repo.sh" "40-hex OpenPGP fingerprint" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-gpg" --gpg-key "--export-secret-keys"
  cr_url=$(printf 'https://pkg.totaldrop.app/apt\rInjected')
  expect_fail "build-apt-repo rejects CR control char in --base-url" "$here/build-apt-repo.sh" "unsafe or control character" \
    --debs "$tmp/debs" --out "$tmp/apt-bad-cr" --base-url "$cr_url" --unsigned
  expect_fail "build-apt-repo rejects http:// base-url" "$here/build-apt-repo.sh" "must use https://" \
    --debs "$tmp/debs" --out "$tmp/apt-bad1" --base-url "http://pkg.totaldrop.app/apt" --unsigned
  expect_fail "build-apt-repo requires gpg-key or unsigned" "$here/build-apt-repo.sh" "specify either" \
    --debs "$tmp/debs" --out "$tmp/apt-bad2"
fi

# --- 4. Self-hosted multi-arch RPM repository ---
mkdir -p "$tmp/rpms" "$tmp/rpms-fedora-only"
: > "$tmp/rpms/totaldrop-0.3.0~beta.7-1.fc44.x86_64.rpm"
: > "$tmp/rpms/totaldrop-0.3.0~beta.7-1.fc44.aarch64.rpm"
: > "$tmp/rpms/totaldrop-0.3.0~beta.7-1.opensuse.x86_64.rpm"
: > "$tmp/rpms/totaldrop-0.3.0~beta.7-1.opensuse.aarch64.rpm"
: > "$tmp/rpms-fedora-only/totaldrop-0.3.0~beta.7-1.fc44.x86_64.rpm"
rpm_out="$tmp/rpm-fedora"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms" --distro fedora --out "$rpm_out" --unsigned --no-createrepo > "$tmp/out" 2>&1; then
  if [ -f "$rpm_out/fedora/x86_64/totaldrop-0.3.0~beta.7-1.fc44.x86_64.rpm" ] &&
     [ -f "$rpm_out/fedora/aarch64/totaldrop-0.3.0~beta.7-1.fc44.aarch64.rpm" ] &&
     [ ! -e "$rpm_out/fedora/x86_64/totaldrop-0.3.0~beta.7-1.opensuse.x86_64.rpm" ] &&
     [ ! -e "$rpm_out/fedora/aarch64/totaldrop-0.3.0~beta.7-1.opensuse.aarch64.rpm" ] &&
     grep -qF "# NOTE: staged with --unsigned" "$rpm_out/totaldrop-fedora.repo" &&
     grep -qxF "gpgcheck=1" "$rpm_out/totaldrop-fedora.repo" &&
     grep -qxF "repo_gpgcheck=1" "$rpm_out/totaldrop-fedora.repo"; then
    pass_msg "build-rpm-repo.sh stages only Fedora RPMs from mixed release dir and hardened .repo config"
  else
    fail_msg "build-rpm-repo.sh (fedora)" "missing expected files, leaked openSUSE RPM, or missing gpgcheck flags"
  fi
else
  fail_msg "build-rpm-repo.sh (fedora)" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

rpm_suse="$tmp/rpm-opensuse"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms" --distro opensuse --out "$rpm_suse" --unsigned --no-createrepo > "$tmp/out" 2>&1 &&
   [ -f "$rpm_suse/opensuse/x86_64/totaldrop-0.3.0~beta.7-1.opensuse.x86_64.rpm" ] &&
   [ -f "$rpm_suse/opensuse/aarch64/totaldrop-0.3.0~beta.7-1.opensuse.aarch64.rpm" ] &&
   [ ! -e "$rpm_suse/opensuse/x86_64/totaldrop-0.3.0~beta.7-1.fc44.x86_64.rpm" ] &&
   [ ! -e "$rpm_suse/opensuse/aarch64/totaldrop-0.3.0~beta.7-1.fc44.aarch64.rpm" ] &&
   grep -qxF "autorefresh=1" "$rpm_suse/totaldrop-opensuse.repo"; then
  pass_msg "build-rpm-repo.sh stages only openSUSE RPMs from mixed release dir"
else
  fail_msg "build-rpm-repo.sh (opensuse)" "failed or leaked Fedora RPM"
fi
expect_fail "build-rpm-repo fails when no openSUSE RPMs match" "$here/build-rpm-repo.sh" "no opensuse .rpm files found" \
  --rpms "$tmp/rpms-fedora-only" --distro opensuse --out "$tmp/rpm-suse-empty" --unsigned --no-createrepo

expect_fail "build-rpm-repo rejects --gpg-key with --no-createrepo" "$here/build-rpm-repo.sh" "cannot be combined" \
  --rpms "$tmp/rpms" --distro fedora --out "$tmp/rpm-bad-combo" \
  --gpg-key "0123456789ABCDEF0123456789ABCDEF01234567" --no-createrepo
expect_fail "build-rpm-repo rejects invalid --gpg-key" "$here/build-rpm-repo.sh" "40-hex OpenPGP fingerprint" \
  --rpms "$tmp/rpms" --distro fedora --out "$tmp/rpm-bad-gpg" --gpg-key "-bad"
mkdir -p "$tmp/rpms-dash"
: > "$tmp/rpms-dash/-evil.x86_64.rpm"
expect_fail "build-rpm-repo rejects leading-dash .rpm filename" "$here/build-rpm-repo.sh" "unsafe .rpm filename" \
  --rpms "$tmp/rpms-dash" --distro fedora --out "$tmp/rpm-bad-dash" --unsigned --no-createrepo
mkdir -p "$tmp/rpms-dotless"
: > "$tmp/rpms-dotless/x86_64.rpm"
expect_fail "build-rpm-repo rejects dotless x86_64.rpm filename" "$here/build-rpm-repo.sh" "malformed .rpm filename" \
  --rpms "$tmp/rpms-dotless" --distro fedora --out "$tmp/rpm-bad-dotless" --unsigned --no-createrepo
expect_fail "build-rpm-repo rejects unknown distro" "$here/build-rpm-repo.sh" "unsupported --distro" \
  --rpms "$tmp/rpms" --distro gentoo --out "$tmp/rpm-bad1" --unsigned --no-createrepo
expect_fail "build-rpm-repo rejects http:// base-url" "$here/build-rpm-repo.sh" "must use https://" \
  --rpms "$tmp/rpms" --distro fedora --out "$tmp/rpm-bad2" --base-url "http://example.com" --unsigned --no-createrepo

# --- 4b. Self-hosted multi-arch Arch Linux pacman repository ---
mkdir -p "$tmp/archpkgs"
printf 'pkgname = totaldrop\npkgver = 0.3.0_beta.7-1\narch = x86_64\n' > "$tmp/archpkgs/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst"
printf 'pkgname = totaldrop\npkgver = 0.3.0_beta.7-1\narch = aarch64\n' > "$tmp/archpkgs/totaldrop-0.3.0_beta.7-1-aarch64.pkg.tar.zst"
arch_out="$tmp/arch-repo"
mkdir -p "$arch_out/armv7h"
printf 'stale-key\n' > "$arch_out/totaldrop-arch.asc"
: > "$arch_out/armv7h/totaldrop-0.1.0-1-armv7h.pkg.tar.zst"
printf 'keep-me\n' > "$tmp/pacman-sentinel"
ln -s "$tmp/pacman-sentinel" "$arch_out/totaldrop-pacman.conf"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
  --pkgs "$tmp/archpkgs" --out "$arch_out" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  if [ -f "$arch_out/x86_64/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst" ] &&
     [ -f "$arch_out/aarch64/totaldrop-0.3.0_beta.7-1-aarch64.pkg.tar.zst" ] &&
     [ ! -e "$arch_out/armv7h" ] &&
     [ ! -e "$arch_out/totaldrop-arch.asc" ] &&
     [ ! -L "$arch_out/totaldrop-pacman.conf" ] &&
     [ "$(cat "$tmp/pacman-sentinel")" = "keep-me" ] &&
     grep -qF "# NOTE: staged with --unsigned" "$arch_out/totaldrop-pacman.conf" &&
     grep -qxF "[totaldrop]" "$arch_out/totaldrop-pacman.conf" &&
     grep -qxF "SigLevel = Required DatabaseRequired TrustedOnly" "$arch_out/totaldrop-pacman.conf" &&
     grep -qxF 'Server = https://pkg.totaldrop.app/arch/$arch' "$arch_out/totaldrop-pacman.conf"; then
    pass_msg "build-arch-repo.sh stages multi-arch Arch pacman repo, wipes stale arch/key, avoids symlink clobber"
  else
    fail_msg "build-arch-repo.sh" "missing expected files, stale data remained, or symlink clobbered"
  fi
else
  fail_msg "build-arch-repo.sh" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

# Stub Arch helpers (bsdtar -xOqf and unsigned repo-add -p producing real
# .tar.gz sync databases with non-deterministic mtimes to prove repacking).
# Defined outside `if command -v gpg` so GPG-independent security tests always run.
arch_stub="$tmp/arch-stub-bin"
mkdir -p "$arch_stub"
cat > "$arch_stub/bsdtar" <<'EOF'
#!/bin/sh
set -eu
[ "$1" = "-xOqf" ] || exit 2
[ "$3" = ".PKGINFO" ] || exit 2
grep -q '^MISSING_PKGINFO$' "$2" && exit 1
cat -- "$2"
EOF
cat > "$arch_stub/repo-add" <<'EOF'
#!/bin/sh
set -eu
prevent_downgrade=0
while [ $# -gt 0 ]; do
  case $1 in
  -p|--prevent-downgrade) prevent_downgrade=1; shift ;;
  --sign|--key) echo "stub repo-add: build-arch-repo.sh must sign directly with gpg, not via repo-add --sign" >&2; exit 2 ;;
  *) break ;;
  esac
done
[ "$prevent_downgrade" -eq 1 ] || { echo "stub repo-add: expected -p/--prevent-downgrade" >&2; exit 2; }
db_tar=$1
shift
dir=$(dirname -- "$db_tar")
base=$(basename -- "$db_tar" .db.tar.gz)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for pkg in "$@"; do
  if [ -f "${pkg}.sig" ]; then
    if grep -qF "BEGIN PGP" "${pkg}.sig" 2>/dev/null; then
      echo "stub repo-add: ${pkg}.sig must be binary (unarmored)" >&2
      exit 1
    fi
  fi
  pbase=$(basename -- "$pkg" .pkg.tar.zst)
  mkdir -p "$work/$pbase"
  printf '%%FILENAME%%\n%s\n' "$(basename -- "$pkg")" > "$work/$pbase/desc"
  printf '%%FILES%%\nusr/bin/totaldrop\n' > "$work/$pbase/files"
done
# Intentionally vary inner mtimes via STUB_MTIME (if set) so test-stores.sh
# proves build-arch-repo.sh deterministically repacks .db/.files archives.
if [ -n "${STUB_MTIME:-}" ]; then
  find "$work" -exec touch -d "@$STUB_MTIME" -- {} +
fi
(cd "$work" && tar -cf - * | gzip -6) > "$db_tar"
(cd "$work" && tar -cf - * | gzip -6) > "$dir/${base}.files.tar.gz"
: > "$dir/${base}.db.tar.gz.old"
: > "$dir/${base}.db.tar.gz.old.sig"
ln -sf "${base}.db.tar.gz" "$dir/${base}.db"
ln -sf "${base}.files.tar.gz" "$dir/${base}.files"
EOF
chmod +x "$arch_stub/bsdtar" "$arch_stub/repo-add"

# Determinism check: two runs with differing inner tar mtimes under the same
# SOURCE_DATE_EPOCH must yield byte-identical .db/.db.tar.gz/.files/.files.tar.gz
# archives with no leading './' prefixes (libalpm compatibility).
arch_det1="$tmp/arch-det1"
arch_det2="$tmp/arch-det2"
if PATH="$arch_stub:$PATH" SOURCE_DATE_EPOCH=1700000000 STUB_MTIME=1700000101 \
     sh "$here/build-arch-repo.sh" --pkgs "$tmp/archpkgs" --out "$arch_det1" --unsigned > "$tmp/out" 2>&1 &&
   PATH="$arch_stub:$PATH" SOURCE_DATE_EPOCH=1700000000 STUB_MTIME=1700009999 \
     sh "$here/build-arch-repo.sh" --pkgs "$tmp/archpkgs" --out "$arch_det2" --unsigned > "$tmp/out" 2>&1; then
  h1_db=$(sha256sum "$arch_det1/x86_64/totaldrop.db.tar.gz" | awk '{print $1}')
  h2_db=$(sha256sum "$arch_det2/x86_64/totaldrop.db.tar.gz" | awk '{print $1}')
  h1_dbm=$(sha256sum "$arch_det1/x86_64/totaldrop.db" | awk '{print $1}')
  h1_fl=$(sha256sum "$arch_det1/x86_64/totaldrop.files.tar.gz" | awk '{print $1}')
  h2_fl=$(sha256sum "$arch_det2/x86_64/totaldrop.files.tar.gz" | awk '{print $1}')
  if [ "$h1_db" = "$h2_db" ] && [ "$h1_db" = "$h1_dbm" ] && [ "$h1_fl" = "$h2_fl" ] &&
     ! tar -tzf "$arch_det1/x86_64/totaldrop.db.tar.gz" | grep -q '^\./'; then
    pass_msg "build-arch-repo.sh deterministically repacks .db/.files under SOURCE_DATE_EPOCH without ./ prefixes"
  else
    fail_msg "build-arch-repo.sh determinism" "archive hashes differed ($h1_db vs $h2_db / $h1_fl vs $h2_fl) or ./ prefix present"
  fi
else
  fail_msg "build-arch-repo.sh determinism" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

# .PKGINFO mismatch, duplicate arch=, spoofed pkgname/pkgver, and missing .PKGINFO negative tests
mkdir -p "$tmp/archpkgs-mismatch" "$tmp/archpkgs-duparch" "$tmp/archpkgs-nopkginfo" "$tmp/archpkgs-badmeta"
printf 'pkgname = totaldrop\npkgver = 1.0-1\narch = aarch64\n' > "$tmp/archpkgs-mismatch/totaldrop-1.0-1-x86_64.pkg.tar.zst"
printf 'pkgname = totaldrop\npkgver = 1.0-1\narch = x86_64\narch = aarch64\n' > "$tmp/archpkgs-duparch/totaldrop-1.0-1-x86_64.pkg.tar.zst"
printf 'MISSING_PKGINFO\n' > "$tmp/archpkgs-nopkginfo/totaldrop-1.0-1-x86_64.pkg.tar.zst"
printf 'pkgname = ../../evil\npkgver = 0.0.1-1\narch = x86_64\n' > "$tmp/archpkgs-badmeta/totaldrop-1.0-1-x86_64.pkg.tar.zst"
if PATH="$arch_stub:$PATH" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
     --pkgs "$tmp/archpkgs-mismatch" --out "$tmp/arch-bad-mis" --unsigned > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects .PKGINFO arch mismatch" "unexpectedly succeeded"
elif grep -qF ".PKGINFO architecture" "$tmp/out"; then
  pass_msg "build-arch-repo rejects .PKGINFO arch mismatch"
else
  fail_msg "build-arch-repo rejects .PKGINFO arch mismatch" "wrong error: $(cat "$tmp/out")"
fi
if PATH="$arch_stub:$PATH" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
     --pkgs "$tmp/archpkgs-duparch" --out "$tmp/arch-bad-dup" --unsigned > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects duplicate arch= in .PKGINFO" "unexpectedly succeeded"
elif grep -qF ".PKGINFO architecture" "$tmp/out"; then
  pass_msg "build-arch-repo rejects duplicate arch= in .PKGINFO"
else
  fail_msg "build-arch-repo rejects duplicate arch= in .PKGINFO" "wrong error: $(cat "$tmp/out")"
fi
if PATH="$arch_stub:$PATH" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
     --pkgs "$tmp/archpkgs-nopkginfo" --out "$tmp/arch-bad-nopi" --unsigned > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects missing .PKGINFO" "unexpectedly succeeded"
elif grep -qF "failed to extract .PKGINFO" "$tmp/out"; then
  pass_msg "build-arch-repo rejects missing .PKGINFO"
else
  fail_msg "build-arch-repo rejects missing .PKGINFO" "wrong error: $(cat "$tmp/out")"
fi
if PATH="$arch_stub:$PATH" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
     --pkgs "$tmp/archpkgs-badmeta" --out "$tmp/arch-bad-meta" --unsigned > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects spoofed .PKGINFO pkgname/pkgver" "unexpectedly succeeded"
elif grep -qF ".PKGINFO pkgname/pkgver" "$tmp/out"; then
  pass_msg "build-arch-repo rejects spoofed .PKGINFO pkgname/pkgver"
else
  fail_msg "build-arch-repo rejects spoofed .PKGINFO pkgname/pkgver" "wrong error: $(cat "$tmp/out")"
fi

# Chained symlink rejection in materialize_symlink (always runs even without gpg)
arch_chain="$tmp/arch-chain-bin"
mkdir -p "$arch_chain"
cp "$arch_stub/bsdtar" "$arch_chain/bsdtar"
cat > "$arch_chain/repo-add" <<'EOF'
#!/bin/sh
set -eu
[ "${1:-}" = "-p" ] && shift
db_tar=$1
dir=$(dirname -- "$db_tar")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/totaldrop-0.3.0_beta.7-1"
printf 'x\n' > "$work/totaldrop-0.3.0_beta.7-1/desc"
(cd "$work" && tar -cf - * | gzip -6) > "$db_tar"
(cd "$work" && tar -cf - * | gzip -6) > "$dir/totaldrop.files.tar.gz"
ln -sf /etc/hosts "$dir/hop"
ln -sf hop "$dir/totaldrop.db"
ln -sf totaldrop.files.tar.gz "$dir/totaldrop.files"
EOF
chmod +x "$arch_chain/repo-add"
if PATH="$arch_chain:$PATH" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
     --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-chain" --unsigned > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects chained symlink in materialize_symlink" "unexpectedly succeeded"
elif grep -qF "symlink target is not a regular file" "$tmp/out"; then
  pass_msg "build-arch-repo rejects chained symlink in materialize_symlink"
else
  fail_msg "build-arch-repo rejects chained symlink in materialize_symlink" "wrong error: $(cat "$tmp/out")"
fi

# Full signed repo-add / bsdtar / deterministic repack / direct gpg signing
# integration test using real gpg (with `armor` forced in gpg.conf and WITHOUT
# `batch` in gpg.conf to prove build-arch-repo.sh itself enforces `--batch --yes
# --no-armor --digest-algo SHA256`), verifying both x86_64 and aarch64.
if command -v gpg >/dev/null 2>&1; then
  arch_gnupg="$gpg_tmp/arch-gnupg"
  arch_verify="$gpg_tmp/arch-verify"
  mkdir -p "$arch_gnupg" "$arch_verify"
  chmod 700 "$arch_gnupg" "$arch_verify"
  printf 'pinentry-mode loopback\narmor\n' > "$arch_gnupg/gpg.conf"
  if GNUPGHOME="$arch_gnupg" gpg --batch --passphrase '' \
       --quick-generate-key "Arch Test <arch@example.invalid>" rsa2048 sign 1d >/dev/null 2>&1; then
    arch_fpr=$(GNUPGHOME="$arch_gnupg" gpg --with-colons --list-secret-keys | awk -F: '$1=="fpr"{print $10; exit}')
    arch_signed="$tmp/arch-signed"
    if PATH="$arch_stub:$PATH" GNUPGHOME="$arch_gnupg" SOURCE_DATE_EPOCH=1700000000 \
       sh "$here/build-arch-repo.sh" --pkgs "$tmp/archpkgs" --out "$arch_signed" \
         --gpg-key "${arch_fpr}!" > "$tmp/out" 2>&1; then
      if [ -f "$arch_signed/x86_64/totaldrop.db" ] && [ ! -L "$arch_signed/x86_64/totaldrop.db" ] &&
         [ -f "$arch_signed/x86_64/totaldrop.db.sig" ] && [ ! -L "$arch_signed/x86_64/totaldrop.db.sig" ] &&
         [ -f "$arch_signed/x86_64/totaldrop.files" ] && [ ! -L "$arch_signed/x86_64/totaldrop.files" ] &&
         [ -f "$arch_signed/x86_64/totaldrop.files.sig" ] && [ ! -L "$arch_signed/x86_64/totaldrop.files.sig" ] &&
         [ -f "$arch_signed/aarch64/totaldrop.db" ] && [ ! -L "$arch_signed/aarch64/totaldrop.db" ] &&
         [ -f "$arch_signed/aarch64/totaldrop.db.sig" ] && [ ! -L "$arch_signed/aarch64/totaldrop.db.sig" ] &&
         [ -f "$arch_signed/aarch64/totaldrop.files" ] && [ ! -L "$arch_signed/aarch64/totaldrop.files" ] &&
         [ -f "$arch_signed/aarch64/totaldrop.files.sig" ] && [ ! -L "$arch_signed/aarch64/totaldrop.files.sig" ] &&
         [ ! -e "$arch_signed/x86_64/totaldrop.db.tar.gz.old" ] &&
         [ ! -e "$arch_signed/x86_64/totaldrop.db.tar.gz.old.sig" ] &&
         [ "$(stat -c %Y "$arch_signed/x86_64/totaldrop.db")" = "1700000000" ] &&
         [ "$(stat -c %Y "$arch_signed/aarch64/totaldrop.db")" = "1700000000" ] &&
         [ -s "$arch_signed/totaldrop-arch.asc" ] &&
         ! grep -qF "# NOTE: staged with --unsigned" "$arch_signed/totaldrop-pacman.conf" &&
         GNUPGHOME="$arch_verify" gpg --batch --import "$arch_signed/totaldrop-arch.asc" >/dev/null 2>&1 &&
         GNUPGHOME="$arch_verify" gpg --batch --verify "$arch_signed/x86_64/totaldrop.db.sig" "$arch_signed/x86_64/totaldrop.db" >/dev/null 2>&1 &&
         GNUPGHOME="$arch_verify" gpg --batch --verify "$arch_signed/x86_64/totaldrop.files.sig" "$arch_signed/x86_64/totaldrop.files" >/dev/null 2>&1 &&
         GNUPGHOME="$arch_verify" gpg --batch --verify "$arch_signed/x86_64/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst.sig" "$arch_signed/x86_64/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst" >/dev/null 2>&1 &&
         GNUPGHOME="$arch_verify" gpg --batch --verify "$arch_signed/aarch64/totaldrop.db.sig" "$arch_signed/aarch64/totaldrop.db" >/dev/null 2>&1 &&
         GNUPGHOME="$arch_verify" gpg --batch --verify "$arch_signed/aarch64/totaldrop.files.sig" "$arch_signed/aarch64/totaldrop.files" >/dev/null 2>&1 &&
         GNUPGHOME="$arch_verify" gpg --batch --verify "$arch_signed/aarch64/totaldrop-0.3.0_beta.7-1-aarch64.pkg.tar.zst.sig" "$arch_signed/aarch64/totaldrop-0.3.0_beta.7-1-aarch64.pkg.tar.zst" >/dev/null 2>&1; then
        pass_msg "build-arch-repo.sh signs binary .sig + repacked .db/.files across x86_64 and aarch64 and verifies against exported key"
      else
        fail_msg "build-arch-repo.sh signed integration" "missing materialized files, mtime mismatch, or gpg --verify failed"
      fi
    else
      fail_msg "build-arch-repo.sh signed integration" "command failed"
      sed 's/^/     /' "$tmp/out"
    fi

    # Atomic staging regression: failed GPG signing must leave existing $out_dir intact.
    if PATH="$arch_stub:$PATH" GNUPGHOME="$arch_gnupg" SOURCE_DATE_EPOCH=1700000000 \
       sh "$here/build-arch-repo.sh" --pkgs "$tmp/archpkgs" --out "$arch_signed" \
         --gpg-key "DEADBEEFDEADBEEFDEADBEEFDEADBEEFDEADBEEF" > "$tmp/out" 2>&1; then
      fail_msg "build-arch-repo preserves existing repo on signing failure" "unexpectedly succeeded"
    elif [ -f "$arch_signed/x86_64/totaldrop.db" ] &&
         [ -f "$arch_signed/aarch64/totaldrop.db" ] &&
         [ -s "$arch_signed/totaldrop-arch.asc" ]; then
      pass_msg "build-arch-repo preserves existing repo intact when GPG signing fails"
    else
      fail_msg "build-arch-repo preserves existing repo on signing failure" "existing repo was partially wiped"
    fi
  else
    fail_msg "build-arch-repo.sh gpg keygen" "failed to generate ephemeral test key"
  fi
fi

# Path overlap, root --out, and duplicate pkgname (downgrade) regression tests
expect_fail "build-arch-repo rejects --out /" "$here/build-arch-repo.sh" "refusing unsafe --out path" \
  --pkgs "$tmp/archpkgs" --out "/" --unsigned --no-repo-add
expect_fail "build-arch-repo rejects --out ///" "$here/build-arch-repo.sh" "refusing unsafe --out path" \
  --pkgs "$tmp/archpkgs" --out "///" --unsigned --no-repo-add
arch_overlap="$tmp/arch-overlap"
mkdir -p "$arch_overlap/x86_64"
printf 'keep-input\n' > "$arch_overlap/x86_64/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst"
ln -s "$arch_overlap/x86_64" "$tmp/arch-overlap-link"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
     --pkgs "$arch_overlap/x86_64" --out "$arch_overlap" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects overlapping --pkgs/--out/<arch>" "unexpectedly succeeded"
elif grep -qF "overlaps --out/x86_64" "$tmp/out" &&
     [ "$(cat "$arch_overlap/x86_64/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst")" = "keep-input" ]; then
  pass_msg "build-arch-repo rejects overlapping --pkgs/--out/<arch> without deleting inputs"
else
  fail_msg "build-arch-repo rejects overlapping --pkgs/--out/<arch>" "input deleted or wrong error: $(cat "$tmp/out")"
fi
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
     --pkgs "$tmp/arch-overlap-link" --out "$arch_overlap" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects symlinked overlapping --pkgs" "unexpectedly succeeded"
elif grep -qF "overlaps --out/x86_64" "$tmp/out" &&
     [ "$(cat "$arch_overlap/x86_64/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst")" = "keep-input" ]; then
  pass_msg "build-arch-repo rejects symlinked overlapping --pkgs without deleting inputs"
else
  fail_msg "build-arch-repo rejects symlinked overlapping --pkgs" "input deleted or wrong error: $(cat "$tmp/out")"
fi
mkdir -p "$tmp/archpkgs-dupver"
printf 'pkgname = totaldrop\npkgver = 1.0.0-1\narch = x86_64\n' > "$tmp/archpkgs-dupver/totaldrop-1.0.0-1-x86_64.pkg.tar.zst"
printf 'pkgname = totaldrop\npkgver = 1.0.0_beta.1-1\narch = x86_64\n' > "$tmp/archpkgs-dupver/totaldrop-1.0.0_beta.1-1-x86_64.pkg.tar.zst"
expect_fail "build-arch-repo rejects duplicate pkgname in same arch (silent downgrade guard)" "$here/build-arch-repo.sh" "duplicate package" \
  --pkgs "$tmp/archpkgs-dupver" --out "$tmp/arch-bad-dupver" --unsigned --no-repo-add

expect_fail "build-arch-repo rejects --gpg-key with --no-repo-add" "$here/build-arch-repo.sh" "cannot be combined" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-combo" \
  --gpg-key "0123456789ABCDEF0123456789ABCDEF01234567" --no-repo-add
expect_fail "build-arch-repo rejects --gpg-key with --unsigned" "$here/build-arch-repo.sh" "mutually exclusive" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-excl" \
  --gpg-key "0123456789ABCDEF0123456789ABCDEF01234567" --unsigned
expect_fail "build-arch-repo requires --gpg-key or --unsigned" "$here/build-arch-repo.sh" "specify either" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-neither" --no-repo-add
expect_fail "build-arch-repo rejects invalid --gpg-key" "$here/build-arch-repo.sh" "40-hex OpenPGP fingerprint" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-gpg" --gpg-key "-bad"
expect_fail "build-arch-repo rejects flag-like --repo-name" "$here/build-arch-repo.sh" "invalid --repo-name" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-name" --repo-name "-delete" --unsigned --no-repo-add
expect_fail "build-arch-repo rejects .. in --repo-name" "$here/build-arch-repo.sh" "invalid --repo-name" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-trav" --repo-name ".." --unsigned --no-repo-add
expect_fail "build-arch-repo rejects reserved --repo-name options" "$here/build-arch-repo.sh" "reserved pacman section" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-opt" --repo-name "options" --unsigned --no-repo-add
expect_fail "build-arch-repo rejects reserved --repo-name local" "$here/build-arch-repo.sh" "reserved pacman section" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-loc" --repo-name "local" --unsigned --no-repo-add
nl=$(printf '\nx')
nl=${nl%x}
expect_fail "build-arch-repo rejects newline in --repo-name" "$here/build-arch-repo.sh" "invalid --repo-name" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-nlname" --repo-name "totaldrop${nl}injected" --unsigned --no-repo-add
expect_fail "build-arch-repo rejects http:// base-url" "$here/build-arch-repo.sh" "must use https://" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-http" --base-url "http://example.com/arch" --unsigned --no-repo-add
expect_fail "build-arch-repo rejects newline in --base-url" "$here/build-arch-repo.sh" "unsafe or control character" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-nlurl" --base-url "https://example.com/arch${nl}SigLevel = Never" --unsigned --no-repo-add
if SOURCE_DATE_EPOCH="not-a-number" sh "$here/build-arch-repo.sh" \
     --pkgs "$tmp/archpkgs" --out "$tmp/arch-bad-epoch" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects invalid SOURCE_DATE_EPOCH" "unexpectedly succeeded"
elif grep -qF "invalid SOURCE_DATE_EPOCH" "$tmp/out"; then
  pass_msg "build-arch-repo rejects invalid SOURCE_DATE_EPOCH"
else
  fail_msg "build-arch-repo rejects invalid SOURCE_DATE_EPOCH" "wrong error: $(cat "$tmp/out")"
fi
mkdir -p "$tmp/archpkgs-dash"
: > "$tmp/archpkgs-dash/-evil-1.0-1-x86_64.pkg.tar.zst"
expect_fail "build-arch-repo rejects leading-dash package filename" "$here/build-arch-repo.sh" "unsafe .pkg.tar.zst filename" \
  --pkgs "$tmp/archpkgs-dash" --out "$tmp/arch-bad-dash" --unsigned --no-repo-add
mkdir -p "$tmp/archpkgs-dot"
: > "$tmp/archpkgs-dot/.hidden-1.0-1-x86_64.pkg.tar.zst"
expect_fail "build-arch-repo rejects dotfile package filename" "$here/build-arch-repo.sh" "unsafe .pkg.tar.zst filename" \
  --pkgs "$tmp/archpkgs-dot" --out "$tmp/arch-bad-dot" --unsigned --no-repo-add
mkdir -p "$tmp/archpkgs-short"
: > "$tmp/archpkgs-short/totaldrop-1.0.pkg.tar.zst"
expect_fail "build-arch-repo rejects malformed Arch package filename" "$here/build-arch-repo.sh" "malformed Arch package filename" \
  --pkgs "$tmp/archpkgs-short" --out "$tmp/arch-bad-short" --unsigned --no-repo-add
mkdir -p "$tmp/archpkgs-emptycomp"
: > "$tmp/archpkgs-emptycomp/a-----x86_64.pkg.tar.zst"
expect_fail "build-arch-repo rejects empty-component Arch package filename" "$here/build-arch-repo.sh" "malformed Arch package filename" \
  --pkgs "$tmp/archpkgs-emptycomp" --out "$tmp/arch-bad-emptycomp" --unsigned --no-repo-add
mkdir -p "$tmp/archpkgs-badarch"
: > "$tmp/archpkgs-badarch/totaldrop-1.0-1-mips64.pkg.tar.zst"
expect_fail "build-arch-repo rejects unsupported architecture" "$here/build-arch-repo.sh" "unsupported Arch architecture" \
  --pkgs "$tmp/archpkgs-badarch" --out "$tmp/arch-bad-arch" --unsigned --no-repo-add
mkdir -p "$tmp/archpkgs-any"
: > "$tmp/archpkgs-any/totaldrop-1.0-1-any.pkg.tar.zst"
expect_fail "build-arch-repo rejects unreachable any architecture" "$here/build-arch-repo.sh" "unsupported Arch architecture" \
  --pkgs "$tmp/archpkgs-any" --out "$tmp/arch-bad-any" --unsigned --no-repo-add
mkdir -p "$tmp/archpkgs-sym"
ln -s "$tmp/archpkgs/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst" "$tmp/archpkgs-sym/totaldrop-1.0-1-x86_64.pkg.tar.zst"
expect_fail "build-arch-repo rejects symlinked .pkg.tar.zst" "$here/build-arch-repo.sh" "refusing symlinked or non-regular" \
  --pkgs "$tmp/archpkgs-sym" --out "$tmp/arch-bad-sym" --unsigned --no-repo-add
mkdir -p "$tmp/archpkgs-nl"
: > "$tmp/archpkgs-nl/totaldrop-1.0-1-x86_64.pkg.tar.zst${nl}totaldrop-9.9-1-x86_64.pkg.tar.zst"
expect_fail "build-arch-repo rejects newline-in-filename PoC" "$here/build-arch-repo.sh" "unsafe .pkg.tar.zst filename" \
  --pkgs "$tmp/archpkgs-nl" --out "$tmp/arch-bad-nl" --unsigned --no-repo-add

# --- 4c. Pre-signing --sha256sums verification across APT, RPM, and Arch (#841) ---
sums_mixed="$tmp/mixed.SHA256SUMS"
: > "$sums_mixed"
if [ -d "$tmp/debs" ]; then
  for f in "$tmp/debs"/*.deb; do
    printf '%s  %s\n' "$(sha256sum -- "$f" | awk '{print $1}')" "$(basename -- "$f")" >> "$sums_mixed"
  done
fi
for f in "$tmp/rpms"/*.rpm; do
  printf '%s  %s\n' "$(sha256sum -- "$f" | awk '{print $1}')" "$(basename -- "$f")" >> "$sums_mixed"
done
for f in "$tmp/archpkgs"/*.pkg.tar.zst; do
  printf '%s  %s\n' "$(sha256sum -- "$f" | awk '{print $1}')" "$(basename -- "$f")" >> "$sums_mixed"
done
printf '%s  totaldrop-%s-x86_64.AppImage\n' "$src_sha256" "$ver" >> "$sums_mixed"

# Valid mixed manifest succeeds on all three builders.
if [ -d "$tmp/debs" ]; then
  if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-apt-repo.sh" \
    --debs "$tmp/debs" --out "$tmp/apt-sums-ok" --sha256sums "$sums_mixed" --unsigned > "$tmp/out" 2>&1; then
    pass_msg "build-apt-repo accepts valid mixed --sha256sums manifest"
  else
    fail_msg "build-apt-repo valid --sha256sums" "command failed: $(cat "$tmp/out")"
  fi
fi
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms" --distro fedora --out "$tmp/rpm-sums-ok" --sha256sums "$sums_mixed" --unsigned --no-createrepo > "$tmp/out" 2>&1; then
  pass_msg "build-rpm-repo accepts valid mixed --sha256sums manifest"
else
  fail_msg "build-rpm-repo valid --sha256sums" "command failed: $(cat "$tmp/out")"
fi
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-sums-ok" --sha256sums "$sums_mixed" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  pass_msg "build-arch-repo accepts valid mixed --sha256sums manifest"
else
  fail_msg "build-arch-repo valid --sha256sums" "command failed: $(cat "$tmp/out")"
fi

# Tampered package digest fails closed AND preserves pre-existing $out_dir.
if [ -d "$tmp/debs" ]; then
  mkdir -p "$tmp/debs-tampered" "$tmp/apt-preserve/dists/stable"
  cp "$tmp/debs"/*.deb "$tmp/debs-tampered/"
  printf 'tampered' >> "$tmp/debs-tampered/totaldrop_0.3.0-beta.7-1_amd64.deb"
  printf 'keep-apt' > "$tmp/apt-preserve/dists/stable/Release"
  if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-apt-repo.sh" \
    --debs "$tmp/debs-tampered" --out "$tmp/apt-preserve" --sha256sums "$sums_mixed" --unsigned > "$tmp/out" 2>&1; then
    fail_msg "build-apt-repo rejects tampered .deb" "unexpectedly succeeded"
  elif grep -qF "SHA-256 mismatch" "$tmp/out" &&
       [ "$(cat "$tmp/apt-preserve/dists/stable/Release")" = "keep-apt" ]; then
    pass_msg "build-apt-repo rejects tampered .deb and preserves existing output"
  else
    fail_msg "build-apt-repo rejects tampered .deb" "wrong error or wiped output: $(cat "$tmp/out")"
  fi

  mkdir -p "$tmp/debs-unlisted"
  cp "$tmp/debs"/*.deb "$tmp/debs-unlisted/"
  cp "$tmp/debs/totaldrop_0.3.0-beta.7-1_amd64.deb" "$tmp/debs-unlisted/totaldrop_extra_amd64.deb"
  if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-apt-repo.sh" \
    --debs "$tmp/debs-unlisted" --out "$tmp/apt-preserve" --sha256sums "$sums_mixed" --unsigned > "$tmp/out" 2>&1; then
    fail_msg "build-apt-repo rejects unlisted .deb" "unexpectedly succeeded"
  elif grep -qF "missing from --sha256sums" "$tmp/out" &&
       [ "$(cat "$tmp/apt-preserve/dists/stable/Release")" = "keep-apt" ]; then
    pass_msg "build-apt-repo rejects unlisted .deb and preserves existing output"
  else
    fail_msg "build-apt-repo rejects unlisted .deb" "wrong error or wiped output: $(cat "$tmp/out")"
  fi

  mkdir -p "$tmp/debs-sym"
  ln -s "$tmp/debs/totaldrop_0.3.0-beta.7-1_amd64.deb" "$tmp/debs-sym/totaldrop_0.3.0-beta.7-1_amd64.deb"
  if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-apt-repo.sh" \
    --debs "$tmp/debs-sym" --out "$tmp/apt-preserve" --sha256sums "$sums_mixed" --unsigned > "$tmp/out" 2>&1; then
    fail_msg "build-apt-repo rejects symlinked .deb" "unexpectedly succeeded"
  elif grep -qF "refusing symlinked or non-regular" "$tmp/out" &&
       [ "$(cat "$tmp/apt-preserve/dists/stable/Release")" = "keep-apt" ]; then
    pass_msg "build-apt-repo rejects symlinked .deb and preserves existing output"
  else
    fail_msg "build-apt-repo rejects symlinked .deb" "wrong error or wiped output: $(cat "$tmp/out")"
  fi
fi

mkdir -p "$tmp/rpms-tampered" "$tmp/rpm-preserve/fedora/x86_64"
cp "$tmp/rpms"/*.rpm "$tmp/rpms-tampered/"
printf 'tampered' >> "$tmp/rpms-tampered/totaldrop-0.3.0~beta.7-1.fc44.x86_64.rpm"
printf 'keep-rpm' > "$tmp/rpm-preserve/fedora/x86_64/sentinel.rpm"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms-tampered" --distro fedora --out "$tmp/rpm-preserve" --sha256sums "$sums_mixed" --unsigned --no-createrepo > "$tmp/out" 2>&1; then
  fail_msg "build-rpm-repo rejects tampered .rpm" "unexpectedly succeeded"
elif grep -qF "SHA-256 mismatch" "$tmp/out" &&
     [ "$(cat "$tmp/rpm-preserve/fedora/x86_64/sentinel.rpm")" = "keep-rpm" ]; then
  pass_msg "build-rpm-repo rejects tampered .rpm and preserves existing output"
else
  fail_msg "build-rpm-repo rejects tampered .rpm" "wrong error or wiped output: $(cat "$tmp/out")"
fi

mkdir -p "$tmp/rpms-unlisted"
cp "$tmp/rpms"/*.rpm "$tmp/rpms-unlisted/"
: > "$tmp/rpms-unlisted/totaldrop-extra-1.fc44.x86_64.rpm"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms-unlisted" --distro fedora --out "$tmp/rpm-preserve" --sha256sums "$sums_mixed" --unsigned --no-createrepo > "$tmp/out" 2>&1; then
  fail_msg "build-rpm-repo rejects unlisted .rpm" "unexpectedly succeeded"
elif grep -qF "missing from --sha256sums" "$tmp/out" &&
     [ "$(cat "$tmp/rpm-preserve/fedora/x86_64/sentinel.rpm")" = "keep-rpm" ]; then
  pass_msg "build-rpm-repo rejects unlisted .rpm and preserves existing output"
else
  fail_msg "build-rpm-repo rejects unlisted .rpm" "wrong error or wiped output: $(cat "$tmp/out")"
fi

mkdir -p "$tmp/rpms-sym"
ln -s "$tmp/rpms/totaldrop-0.3.0~beta.7-1.fc44.x86_64.rpm" "$tmp/rpms-sym/totaldrop-0.3.0~beta.7-1.fc44.x86_64.rpm"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms-sym" --distro fedora --out "$tmp/rpm-preserve" --sha256sums "$sums_mixed" --unsigned --no-createrepo > "$tmp/out" 2>&1; then
  fail_msg "build-rpm-repo rejects symlinked .rpm" "unexpectedly succeeded"
elif grep -qF "refusing symlinked or non-regular" "$tmp/out" &&
     [ "$(cat "$tmp/rpm-preserve/fedora/x86_64/sentinel.rpm")" = "keep-rpm" ]; then
  pass_msg "build-rpm-repo rejects symlinked .rpm and preserves existing output"
else
  fail_msg "build-rpm-repo rejects symlinked .rpm" "wrong error or wiped output: $(cat "$tmp/out")"
fi

no_stage_dirs() {
  for s in "$1"/.stage.*; do
    [ -e "$s" ] && return 1
  done
  return 0
}

mkdir -p "$tmp/archpkgs-tampered" "$tmp/arch-preserve/x86_64"
cp "$tmp/archpkgs"/*.pkg.tar.zst "$tmp/archpkgs-tampered/"
printf 'tampered' >> "$tmp/archpkgs-tampered/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst"
printf 'keep-arch' > "$tmp/arch-preserve/x86_64/sentinel.pkg.tar.zst"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
  --pkgs "$tmp/archpkgs-tampered" --out "$tmp/arch-preserve" --sha256sums "$sums_mixed" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects tampered .pkg.tar.zst" "unexpectedly succeeded"
elif grep -qF "SHA-256 mismatch" "$tmp/out" &&
     [ "$(cat "$tmp/arch-preserve/x86_64/sentinel.pkg.tar.zst")" = "keep-arch" ] &&
     no_stage_dirs "$tmp/arch-preserve"; then
  pass_msg "build-arch-repo rejects tampered .pkg.tar.zst and preserves existing output"
else
  fail_msg "build-arch-repo rejects tampered .pkg.tar.zst" "wrong error, wiped output, or leftover .stage.*: $(cat "$tmp/out")"
fi

# Verify Arch checks SHA-256 BEFORE invoking bsdtar when repo-add is enabled.
arch_spy="$tmp/arch-spy-bin"
mkdir -p "$arch_spy"
cp "$arch_stub/repo-add" "$arch_spy/repo-add"
cat > "$arch_spy/bsdtar" <<EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$tmp/bsdtar-called"
exec "$arch_stub/bsdtar" "\$@"
EOF
chmod +x "$arch_spy/bsdtar"
: > "$tmp/bsdtar-called"
if PATH="$arch_spy:$PATH" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
  --pkgs "$tmp/archpkgs-tampered" --out "$tmp/arch-preserve" --sha256sums "$sums_mixed" --unsigned > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo verifies SHA-256 before bsdtar" "unexpectedly succeeded"
elif grep -qF "SHA-256 mismatch" "$tmp/out" &&
     grep -qF "aarch64" "$tmp/bsdtar-called" &&
     ! grep -qF "x86_64" "$tmp/bsdtar-called" &&
     [ "$(cat "$tmp/arch-preserve/x86_64/sentinel.pkg.tar.zst")" = "keep-arch" ] &&
     no_stage_dirs "$tmp/arch-preserve"; then
  pass_msg "build-arch-repo verifies SHA-256 before invoking bsdtar"
else
  fail_msg "build-arch-repo verifies SHA-256 before bsdtar" "bsdtar invoked for tampered pkg or wrong error: $(cat "$tmp/out")"
fi
if PATH="$arch_stub:$PATH" SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
  --pkgs "$tmp/archpkgs" --out "$tmp/arch-sums-stub-ok" --sha256sums "$sums_mixed" --unsigned > "$tmp/out" 2>&1; then
  pass_msg "build-arch-repo accepts valid --sha256sums with bsdtar/repo-add enabled"
else
  fail_msg "build-arch-repo valid --sha256sums with repo-add" "command failed: $(cat "$tmp/out")"
fi

mkdir -p "$tmp/archpkgs-unlisted"
cp "$tmp/archpkgs"/*.pkg.tar.zst "$tmp/archpkgs-unlisted/"
: > "$tmp/archpkgs-unlisted/totaldropextra-1.0-1-x86_64.pkg.tar.zst"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
  --pkgs "$tmp/archpkgs-unlisted" --out "$tmp/arch-preserve" --sha256sums "$sums_mixed" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects unlisted .pkg.tar.zst" "unexpectedly succeeded"
elif grep -qF "missing from --sha256sums" "$tmp/out" &&
     [ "$(cat "$tmp/arch-preserve/x86_64/sentinel.pkg.tar.zst")" = "keep-arch" ] &&
     no_stage_dirs "$tmp/arch-preserve"; then
  pass_msg "build-arch-repo rejects unlisted .pkg.tar.zst and preserves existing output"
else
  fail_msg "build-arch-repo rejects unlisted .pkg.tar.zst" "wrong error, wiped output, or leftover .stage.*: $(cat "$tmp/out")"
fi

mkdir -p "$tmp/archpkgs-sym-sums"
ln -s "$tmp/archpkgs/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst" "$tmp/archpkgs-sym-sums/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-arch-repo.sh" \
  --pkgs "$tmp/archpkgs-sym-sums" --out "$tmp/arch-preserve" --sha256sums "$sums_mixed" --unsigned --no-repo-add > "$tmp/out" 2>&1; then
  fail_msg "build-arch-repo rejects symlinked .pkg.tar.zst with --sha256sums" "unexpectedly succeeded"
elif grep -qF "refusing symlinked or non-regular" "$tmp/out" &&
     [ "$(cat "$tmp/arch-preserve/x86_64/sentinel.pkg.tar.zst")" = "keep-arch" ] &&
     no_stage_dirs "$tmp/arch-preserve"; then
  pass_msg "build-arch-repo rejects symlinked .pkg.tar.zst and preserves existing output"
else
  fail_msg "build-arch-repo rejects symlinked .pkg.tar.zst with --sha256sums" "wrong error or wiped output: $(cat "$tmp/out")"
fi

# Edge-case valid manifests: '=' in path, leading '-', missing trailing newline, prefix collision.
cp "$sums_mixed" "$tmp/foo=bar.sums"
cp "$sums_mixed" "$tmp/-leading.sums"
awk 'NR > 1 { print prev } { prev = $0 } END { printf "%s", prev }' "$sums_mixed" > "$tmp/no-newline.sums"
zero_hex=$(printf '%064d' 0)
{
  printf '%s  totaldrop-0.3.0~beta.7-1.x86_64.rpm.bak\n' "$zero_hex"
  printf '%s  totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst.bak\n' "$zero_hex"
  cat "$sums_mixed"
} > "$tmp/prefix-collision.sums"

# Malformed, duplicate, empty, NUL, ANSI, missing, and symlinked --sha256sums manifests.
upper_hex=$(printf '%064d' 0 | tr '0' 'A')
printf '%s  totaldrop-0.3.0~beta.7-1.x86_64.rpm\n' "$upper_hex" > "$tmp/bad-upper.sums"
printf '%s totaldrop-0.3.0~beta.7-1.x86_64.rpm\n' "$src_sha256" > "$tmp/bad-onespace.sums"
printf '%s  sub/totaldrop-0.3.0~beta.7-1.x86_64.rpm\n' "$src_sha256" > "$tmp/bad-slash.sums"
printf '%s  totaldrop-0.3.0~beta.7-1.x86_64.rpm\r\n' "$src_sha256" > "$tmp/bad-cr.sums"
printf '%s  totaldrop-0.3.0~beta.7-1.x86_64.rpm\000extra\n' "$src_sha256" > "$tmp/bad-nul.sums"
printf '%s  totaldrop-0.3.0~beta.7-1.x86_64.rpm\n%s  totaldrop-0.3.0~beta.7-1.x86_64.rpm\n' "$src_sha256" "$src_sha256" > "$tmp/bad-dup.sums"
printf '\033[31mevil\033[0m\\033[32m\n' > "$tmp/bad-ansi.sums"
: > "$tmp/bad-empty.sums"
ln -s "$sums_mixed" "$tmp/bad-symlink.sums"

esc=$(printf '\033')
for builder in apt rpm arch; do
  case $builder in
    apt)
      [ -d "$tmp/debs" ] || continue
      script="$here/build-apt-repo.sh"
      set -- --debs "$tmp/debs" --unsigned
      ok_out="$tmp/apt-edge-ok"
      bad_out="$tmp/apt-preserve"
      sentinel="$tmp/apt-preserve/dists/stable/Release"
      sentinel_val="keep-apt"
      ;;
    rpm)
      script="$here/build-rpm-repo.sh"
      set -- --rpms "$tmp/rpms" --distro fedora --unsigned --no-createrepo
      ok_out="$tmp/rpm-edge-ok"
      bad_out="$tmp/rpm-preserve"
      sentinel="$tmp/rpm-preserve/fedora/x86_64/sentinel.rpm"
      sentinel_val="keep-rpm"
      ;;
    arch)
      script="$here/build-arch-repo.sh"
      set -- --pkgs "$tmp/archpkgs" --unsigned --no-repo-add
      ok_out="$tmp/arch-edge-ok"
      bad_out="$tmp/arch-preserve"
      sentinel="$tmp/arch-preserve/x86_64/sentinel.pkg.tar.zst"
      sentinel_val="keep-arch"
      ;;
  esac
  if SOURCE_DATE_EPOCH=1700000000 sh "$script" "$@" --out "$ok_out-eq" --sha256sums "$tmp/foo=bar.sums" > "$tmp/out" 2>&1 &&
     (cd "$tmp" && SOURCE_DATE_EPOCH=1700000000 sh "$script" "$@" --out "$ok_out-dash" --sha256sums "-leading.sums" > "$tmp/out" 2>&1) &&
     SOURCE_DATE_EPOCH=1700000000 sh "$script" "$@" --out "$ok_out-nonl" --sha256sums "$tmp/no-newline.sums" > "$tmp/out" 2>&1 &&
     SOURCE_DATE_EPOCH=1700000000 sh "$script" "$@" --out "$ok_out-pfx" --sha256sums "$tmp/prefix-collision.sums" > "$tmp/out" 2>&1; then
    pass_msg "$builder accepts =, leading-dash, no-trailing-newline, and prefix-collision manifests"
  else
    fail_msg "$builder valid --sha256sums edge cases" "failed: $(cat "$tmp/out")"
  fi
  expect_fail "$builder rejects empty --sha256sums" "$script" "requires a non-empty path" "$@" --out "$bad_out" --sha256sums ""
  expect_fail "$builder rejects uppercase hex in --sha256sums" "$script" "malformed line" "$@" --out "$bad_out" --sha256sums "$tmp/bad-upper.sums"
  expect_fail "$builder rejects single space in --sha256sums" "$script" "malformed line" "$@" --out "$bad_out" --sha256sums "$tmp/bad-onespace.sums"
  expect_fail "$builder rejects path slash in --sha256sums" "$script" "malformed line" "$@" --out "$bad_out" --sha256sums "$tmp/bad-slash.sums"
  expect_fail "$builder rejects CR in --sha256sums" "$script" "CR or NUL bytes" "$@" --out "$bad_out" --sha256sums "$tmp/bad-cr.sums"
  expect_fail "$builder rejects NUL in --sha256sums" "$script" "CR or NUL bytes" "$@" --out "$bad_out" --sha256sums "$tmp/bad-nul.sums"
  expect_fail "$builder rejects duplicate filename in --sha256sums" "$script" "duplicate filename" "$@" --out "$bad_out" --sha256sums "$tmp/bad-dup.sums"
  expect_fail "$builder rejects empty --sha256sums manifest" "$script" "manifest is empty" "$@" --out "$bad_out" --sha256sums "$tmp/bad-empty.sums"
  expect_fail "$builder rejects missing --sha256sums file" "$script" "not found or not a regular file" "$@" --out "$bad_out" --sha256sums "$tmp/does-not-exist.sums"
  expect_fail "$builder rejects symlinked --sha256sums file" "$script" "not found or not a regular file" "$@" --out "$bad_out" --sha256sums "$tmp/bad-symlink.sums"
  if SOURCE_DATE_EPOCH=1700000000 sh "$script" "$@" --out "$bad_out" --sha256sums "$tmp/bad-ansi.sums" > "$tmp/out" 2>&1; then
    fail_msg "$builder sanitizes ANSI escapes in --sha256sums errors" "unexpectedly succeeded"
  elif grep -qF "malformed line" "$tmp/out" &&
       ! grep -qF "$esc" "$tmp/out" &&
       [ "$(cat "$sentinel")" = "$sentinel_val" ] &&
       { [ "$builder" != "arch" ] || no_stage_dirs "$bad_out"; }; then
    pass_msg "$builder sanitizes ANSI escapes and preserves existing output on malformed manifest"
  else
    fail_msg "$builder sanitizes ANSI escapes and preserves existing output" "ESC leaked, output wiped, or leftover .stage.*: $(cat "$tmp/out")"
  fi
done

# --- 5. Fedora COPR & openSUSE OBS ---
co_out="$tmp/copr-obs"
if sh "$here/prepare-copr-obs.sh" --tag "linux-v$ver" --source-sha256 "$src_sha256" --out "$co_out" > "$tmp/out" 2>&1; then
  if grep -qF "TARBALL_SHA256 := $src_sha256" "$co_out/copr/.copr/Makefile" &&
     grep -qF "sha256sum -c -" "$co_out/copr/.copr/Makefile" &&
     grep -qF "<param name=\"checksum\">$src_sha256</param>" "$co_out/obs/_service" &&
     [ -s "$co_out/copr/totaldrop.spec" ] &&
     [ -s "$co_out/obs/totaldrop.spec" ] &&
     cmp -s "$root/packaging/rpm/totaldrop-opensuse.spec" "$co_out/obs/totaldrop.spec" &&
     [ ! -e "$co_out/obs/README.md" ]; then
    pass_msg "prepare-copr-obs.sh stages SHA-256 verified COPR Makefile and openSUSE OBS spec"
  else
    fail_msg "prepare-copr-obs.sh" "unexpected output"
  fi
else
  fail_msg "prepare-copr-obs.sh" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

expect_fail "prepare-copr-obs rejects version mismatch" "$here/prepare-copr-obs.sh" "version mismatch" \
  --tag "linux-v9.9.9" --source-sha256 "$src_sha256" --out "$tmp/co-bad1"

# --- 6. Community stores (Nixpkgs, Alpine aports, AppImageHub/AM, Snap Store) ---
cs_out="$tmp/community"
sri="sha256-BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB="
if sh "$here/prepare-community-stores.sh" --tag "linux-v$ver" \
  --source-sha256 "$src_sha256" --source-sha512 "$src_sha512" \
  --source-sri "$sri" --cargo-hash "$sri" --out "$cs_out" > "$tmp/out" 2> "$tmp/err"; then
  if [ ! -s "$tmp/err" ] &&
     grep -qxF "  stdenv," "$cs_out/nixpkgs/pkgs/by-name/to/totaldrop/package.nix" &&
     grep -qF 'qtBuildEnv = qt6.env' "$cs_out/nixpkgs/pkgs/by-name/to/totaldrop/package.nix" &&
     grep -qF "tag = \"linux-v$ver\";" "$cs_out/nixpkgs/pkgs/by-name/to/totaldrop/package.nix" &&
     grep -qF "hash = \"$sri\";" "$cs_out/nixpkgs/pkgs/by-name/to/totaldrop/package.nix" &&
     grep -qF "$src_sha512  totaldrop-$ver.tar.gz" "$cs_out/aports/testing/totaldrop/APKBUILD" &&
     grep -qF "https://github.com/totaldrop-app/totaldrop/releases/download/linux-v$ver/totaldrop-$ver-x86_64.AppImage" "$cs_out/appimagehub/data/TotalDrop" &&
     grep -qF "\"release_tag\": \"linux-v$ver\"" "$cs_out/am-appman/totaldrop.json" &&
     grep -qF '(`packaging/snap/snapcraft.yaml`)' "$cs_out/snap-store/RELEASE_NOTES.md" &&
     grep -qF "SNAPCRAFT_STORE_CREDENTIALS" "$cs_out/snap-store/RELEASE_NOTES.md"; then
    pass_msg "prepare-community-stores.sh stages Nixpkgs (with stdenv/qt6.env), aports, AppImageHub data/, AM, and Snap Store with empty stderr"
  else
    fail_msg "prepare-community-stores.sh" "missing expected staged lines or non-empty stderr"
    sed 's/^/     /' "$tmp/err"
  fi
else
  fail_msg "prepare-community-stores.sh" "command failed"
  sed 's/^/     /' "$tmp/out"
  sed 's/^/     /' "$tmp/err"
fi

# Verify lib.fakeHash TODO sentinel when SRI hashes are omitted.
cs_default="$tmp/community-default"
if sh "$here/prepare-community-stores.sh" --tag "linux-v$ver" \
  --source-sha256 "$src_sha256" --source-sha512 "$src_sha512" --out "$cs_default" > "$tmp/out" 2> "$tmp/err" &&
   [ ! -s "$tmp/err" ] &&
   grep -qF "hash = lib.fakeHash; # TODO:" "$cs_default/nixpkgs/pkgs/by-name/to/totaldrop/package.nix" &&
   grep -qF "cargoHash = lib.fakeHash; # TODO:" "$cs_default/nixpkgs/pkgs/by-name/to/totaldrop/package.nix"; then
  pass_msg "prepare-community-stores.sh uses lib.fakeHash + TODO sentinel when hashes omitted"
else
  fail_msg "prepare-community-stores.sh default hashes" "expected lib.fakeHash TODO sentinel and empty stderr"
fi

expect_fail "prepare-community-stores rejects version mismatch" "$here/prepare-community-stores.sh" "version mismatch" \
  --tag "linux-v9.9.9" --source-sha256 "$src_sha256" --source-sha512 "$src_sha512" --out "$tmp/cs-bad-ver"
expect_fail "prepare-community-stores rejects bad sha512" "$here/prepare-community-stores.sh" "128 lowercase hex" \
  --tag "linux-v$ver" --source-sha256 "$src_sha256" --source-sha512 "deadbeef" --out "$tmp/cs-bad1"
expect_fail "prepare-community-stores rejects bad SRI hash" "$here/prepare-community-stores.sh" "Nix SRI format" \
  --tag "linux-v$ver" --source-sha256 "$src_sha256" --source-sha512 "$src_sha512" --source-sri "bad" --out "$tmp/cs-bad2"

exit "$failed"

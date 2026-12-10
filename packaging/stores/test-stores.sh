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
trap 'rm -rf "$tmp"' EXIT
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
    gnupg_home="$tmp/gnupg"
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
mkdir -p "$tmp/rpms"
: > "$tmp/rpms/totaldrop-0.3.0~beta.7-1.x86_64.rpm"
: > "$tmp/rpms/totaldrop-0.3.0~beta.7-1.aarch64.rpm"
rpm_out="$tmp/rpm-fedora"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms" --distro fedora --out "$rpm_out" --unsigned --no-createrepo > "$tmp/out" 2>&1; then
  if [ -f "$rpm_out/fedora/x86_64/totaldrop-0.3.0~beta.7-1.x86_64.rpm" ] &&
     [ -f "$rpm_out/fedora/aarch64/totaldrop-0.3.0~beta.7-1.aarch64.rpm" ] &&
     grep -qF "# NOTE: staged with --unsigned" "$rpm_out/totaldrop-fedora.repo" &&
     grep -qxF "gpgcheck=1" "$rpm_out/totaldrop-fedora.repo" &&
     grep -qxF "repo_gpgcheck=1" "$rpm_out/totaldrop-fedora.repo"; then
    pass_msg "build-rpm-repo.sh stages multi-arch Fedora repo and hardened .repo config"
  else
    fail_msg "build-rpm-repo.sh (fedora)" "missing expected files or gpgcheck flags"
  fi
else
  fail_msg "build-rpm-repo.sh (fedora)" "command failed"
  sed 's/^/     /' "$tmp/out"
fi

rpm_suse="$tmp/rpm-opensuse"
if SOURCE_DATE_EPOCH=1700000000 sh "$here/build-rpm-repo.sh" \
  --rpms "$tmp/rpms" --distro opensuse --out "$rpm_suse" --unsigned --no-createrepo > "$tmp/out" 2>&1 &&
   grep -qxF "autorefresh=1" "$rpm_suse/totaldrop-opensuse.repo"; then
  pass_msg "build-rpm-repo.sh stages multi-arch openSUSE repo config"
else
  fail_msg "build-rpm-repo.sh (opensuse)" "failed"
fi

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

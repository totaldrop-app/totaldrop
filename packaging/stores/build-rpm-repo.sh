#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build a deterministic, GPG-signable multi-arch RPM repository from CI-built
# .rpm packages for Fedora or openSUSE (ADR 0003 & ADR 0015 Option 3:
# pkg.totaldrop.app/rpm/<distro>/$basearch/, #789).
#
#   packaging/stores/build-rpm-repo.sh \
#     --rpms <dir-with-rpm-files> \
#     --distro fedora|opensuse \
#     --out <repo-dir> \
#     [--base-url https://pkg.totaldrop.app/rpm] \
#     [--sha256sums <SHA256SUMS>] \
#     [--gpg-key <40-hex-fpr>[!] | --unsigned] \
#     [--no-createrepo]
#
# Signing behavior (fail-closed):
#   - With --gpg-key <fpr>: signs every staged .rpm with `rpmsign` (or verifies
#     an existing valid signature) BEFORE running `createrepo_c`, then signs
#     `repodata/repomd.xml` (`repomd.xml.asc`) and exports `RPM-GPG-KEY-totaldrop`
#     with `--export-options export-minimal`, emitting `gpgcheck=1` and
#     `repo_gpgcheck=1`. Cannot be combined with `--no-createrepo`.
#   - With --unsigned: stages an unsigned test/dry-run repository (no GPG key
#     exported; emitted `.repo` still records production `gpgcheck=1` and
#     `repo_gpgcheck=1` templates with a clear comment when unsigned).
set -eu
export LC_ALL=C

usage() {
  cat >&2 <<EOF
Usage: $0 --rpms <dir> --distro fedora|opensuse --out <dir> \\
         [--base-url <https-url>] [--sha256sums <file>] \\
         [--gpg-key <40-hex-fpr>[!] | --unsigned] [--no-createrepo]
EOF
  exit 2
}

sanitize_err() {
  printf '%s' "$1" | LC_ALL=C tr -cd ' -~'
}

die() {
  printf 'build-rpm-repo.sh: %s\n' "$(sanitize_err "$1")" >&2
  exit 1
}

rpms_dir=
distro=
out_dir=
base_url=https://pkg.totaldrop.app/rpm
sha256sums_file=
gpg_key=
unsigned=0
no_createrepo=0

while [ $# -gt 0 ]; do
  case $1 in
  --rpms)
    [ $# -ge 2 ] || usage
    rpms_dir=$2; shift 2 ;;
  --distro)
    [ $# -ge 2 ] || usage
    distro=$2; shift 2 ;;
  --out)
    [ $# -ge 2 ] || usage
    out_dir=$2; shift 2 ;;
  --base-url)
    [ $# -ge 2 ] || usage
    base_url=$2; shift 2 ;;
  --sha256sums)
    [ $# -ge 2 ] || usage
    [ -n "$2" ] || die "--sha256sums requires a non-empty path"
    sha256sums_file=$2; shift 2 ;;
  --gpg-key)
    [ $# -ge 2 ] || usage
    gpg_key=$2; shift 2 ;;
  --unsigned)
    unsigned=1; shift ;;
  --no-createrepo)
    no_createrepo=1; shift ;;
  -h|--help)
    usage ;;
  *)
    die "unknown option: $1" ;;
  esac
done

[ -n "$rpms_dir" ] || die "--rpms is required"
[ -n "$distro" ] || die "--distro is required"
[ -n "$out_dir" ] || die "--out is required"
[ -d "$rpms_dir" ] || die "--rpms directory not found: $rpms_dir"

case $distro in
fedora|opensuse) ;;
*) die "unsupported --distro '$distro' (expected fedora or opensuse)" ;;
esac

if [ -n "$gpg_key" ] && [ "$unsigned" -eq 1 ]; then
  die "--gpg-key and --unsigned are mutually exclusive"
fi
if [ -z "$gpg_key" ] && [ "$unsigned" -eq 0 ]; then
  die "specify either --gpg-key <40-hex-fpr> or --unsigned"
fi
if [ -n "$gpg_key" ] && [ "$no_createrepo" -eq 1 ]; then
  die "--gpg-key cannot be combined with --no-createrepo"
fi

# Strict single-line HTTPS URL validation (no CR/LF, whitespace, or control chars).
case $base_url in
https://?*) ;;
*) die "--base-url must use https://" ;;
esac
case $base_url in
https:///*|*[!A-Za-z0-9._~:/-]*)
  die "invalid --base-url: unsafe or control character not allowed" ;;
esac
base_url=${base_url%/}

if [ -n "$gpg_key" ]; then
  case $gpg_key in
  *[!0-9A-Fa-f!]*) die "invalid --gpg-key: expected 40-hex OpenPGP fingerprint (optional trailing '!')" ;;
  esac
  if ! printf '%s\n' "$gpg_key" | grep -Eq '^[0-9A-Fa-f]{40}!?$'; then
    die "invalid --gpg-key: expected 40-hex OpenPGP fingerprint (optional trailing '!')"
  fi
fi

SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(date +%s)}
case $SOURCE_DATE_EPOCH in
""|*[!0-9]*) die "invalid SOURCE_DATE_EPOCH: $SOURCE_DATE_EPOCH" ;;
esac
export SOURCE_DATE_EPOCH

# Guard leading-dash directory arguments before passing to find/rm/cp/createrepo_c.
case $rpms_dir in -*) rpms_dir="./$rpms_dir" ;; esac
case $out_dir in -*) out_dir="./$out_dir" ;; esac

if [ -n "$sha256sums_file" ]; then
  command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required when --sha256sums is set"
  case $sha256sums_file in -*) sha256sums_file="./$sha256sums_file" ;; esac
  [ -f "$sha256sums_file" ] && [ ! -L "$sha256sums_file" ] || \
    die "--sha256sums file not found or not a regular file: $sha256sums_file"
fi

if [ "$no_createrepo" -eq 0 ]; then
  command -v createrepo_c >/dev/null 2>&1 || \
    die "createrepo_c is required (install createrepo-c or pass --no-createrepo for staging-only mode)"
fi
if [ -n "$gpg_key" ]; then
  command -v gpg >/dev/null 2>&1 || die "gpg is required when --gpg-key is set"
  command -v rpmsign >/dev/null 2>&1 || \
    die "rpmsign is required when --gpg-key is set so .rpm payloads satisfy gpgcheck=1"
fi

tmp=
cleanup() {
  [ -n "$tmp" ] && rm -rf -- "$tmp"
}
trap 'cleanup' EXIT
trap 'cleanup; trap - INT; kill -INT $$' INT
trap 'cleanup; trap - TERM; kill -TERM $$' TERM
trap 'cleanup; trap - HUP; kill -HUP $$' HUP
tmp=$(mktemp -d)

validate_sha256sums_manifest() {
  [ -n "$sha256sums_file" ] || return 0
  # Snapshot once into $tmp so later validation and lookups never reopen a live path.
  cp -P -- "$sha256sums_file" "$tmp/SHA256SUMS"
  [ -f "$tmp/SHA256SUMS" ] && [ ! -L "$tmp/SHA256SUMS" ] || \
    die "--sha256sums file not found or not a regular file: $sha256sums_file"
  [ "$(LC_ALL=C tr -cd '\r\000' < "$tmp/SHA256SUMS" | wc -c | tr -d ' ')" = "0" ] || \
    die "malformed --sha256sums manifest: CR or NUL bytes are not allowed"
  : > "$tmp/sha256-names"
  while IFS= read -r line || [ -n "$line" ]; do
    if ! printf '%s\n' "$line" | LC_ALL=C grep -Eq '^[0-9a-f]{64}  [A-Za-z0-9][A-Za-z0-9._+~-]*$'; then
      die "malformed line in --sha256sums manifest: $line"
    fi
    fname=${line#*  }
    if grep -qxF -- "$fname" "$tmp/sha256-names"; then
      die "duplicate filename in --sha256sums manifest: $fname"
    fi
    printf '%s\n' "$fname" >> "$tmp/sha256-names"
  done < "$tmp/SHA256SUMS"
  [ -s "$tmp/sha256-names" ] || die "--sha256sums manifest is empty"
}

verify_pkg_sha256() {
  [ -n "$sha256sums_file" ] || return 0
  pkg_path=$1
  pkg_base=$2
  expected=$(TARGET="$pkg_base" LC_ALL=C awk 'BEGIN { t = ENVIRON["TARGET"] } index($0, "  ") == 65 && substr($0, 67) == t { print substr($0, 1, 64); exit }' < "$tmp/SHA256SUMS")
  [ -n "$expected" ] || die "package missing from --sha256sums manifest: $pkg_base"
  actual=$(sha256sum < "$pkg_path" | awk '{print $1}')
  [ "$actual" = "$expected" ] || die "SHA-256 mismatch for $pkg_base (expected $expected, got $actual)"
}

validate_sha256sums_manifest

# Stage and validate matching .rpm files for $distro in $tmp via shell globbing
# (never newline-delimited find/read) BEFORE touching $out_dir/$distro, because
# merged release directories contain both Fedora (.fc*) and openSUSE (.opensuse.*)
# RPMs and rpmvercmp sorts .opensuse > .fc44.
found=0
matched=0
arches=
for rpm_path in "$rpms_dir"/*.rpm "$rpms_dir"/.*.rpm; do
  [ -e "$rpm_path" ] || [ -L "$rpm_path" ] || continue
  found=1
  base=${rpm_path##*/}
  case $base in
  ""|.*|-*|*[!A-Za-z0-9._+~-]*) die "unsafe .rpm filename: $base" ;;
  esac
  if [ -L "$rpm_path" ] || [ ! -f "$rpm_path" ]; then
    die "refusing symlinked or non-regular .rpm file: $base"
  fi
  # Require <name>.<arch>.rpm (at least one dot before .<arch>.rpm).
  case $base in
  ?*.*.rpm) ;;
  *) die "malformed .rpm filename (expected <name>-<ver>-<rel>.<arch>.rpm): $base" ;;
  esac
  stem=${base%.rpm}
  arch=${stem##*.}
  without_arch=${stem%.*}
  # Skip the other distro's RPMs before the architecture allowlist, so an
  # architecture only the other distro ships never aborts this build.
  case "$distro:$without_arch" in
  fedora:*.opensuse|fedora:*.opensuse.*) continue ;;
  fedora:*.fc[0-9]*) ;;
  opensuse:*.fc[0-9]*) continue ;;
  opensuse:*.opensuse|opensuse:*.opensuse.*) ;;
  *) die "RPM filename '$base' does not carry a recognized $distro release tag" ;;
  esac
  case $arch in
  x86_64|aarch64|armv7hl|ppc64le|riscv64|s390x|noarch) ;;
  *) die "unsupported RPM architecture '$arch' in $base" ;;
  esac
  mkdir -p -- "$tmp/staged/$arch"
  staged="$tmp/staged/$arch/$base"
  cp -P -- "$rpm_path" "$staged"
  [ -f "$staged" ] && [ ! -L "$staged" ] || \
    die "refusing symlinked or non-regular .rpm file: $base"
  verify_pkg_sha256 "$staged" "$base"
  if [ "$no_createrepo" -eq 0 ] && command -v rpm >/dev/null 2>&1; then
    hdr_arch=$(rpm -qp --qf '%{ARCH}' -- "$staged" 2>/dev/null || true)
    [ "$hdr_arch" = "$arch" ] || \
      die "RPM header architecture '$hdr_arch' does not match filename architecture '$arch' for $base"
    hdr_rel=$(rpm -qp --qf '%{RELEASE}' -- "$staged" 2>/dev/null || true)
    case "$distro:$hdr_rel" in
    fedora:*.fc[0-9]*) ;;
    opensuse:*.opensuse|opensuse:*.opensuse.*) ;;
    *) die "RPM header release '$hdr_rel' does not match --distro $distro for $base" ;;
    esac
  fi
  touch -d "@$SOURCE_DATE_EPOCH" -- "$staged"
  matched=1
  case " $arches " in
  *" $arch "*) ;;
  *) arches="${arches:+$arches }$arch" ;;
  esac
done
[ "$found" -eq 1 ] || die "no .rpm files found in $rpms_dir"
[ "$matched" -eq 1 ] || die "no $distro .rpm files found in $rpms_dir"

arches=$(printf '%s\n' $arches | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')

# Clear previous distro outputs only after all matching inputs passed validation.
rm -rf -- "$out_dir/$distro"
mkdir -p -- "$out_dir/$distro"
for arch in $arches; do
  mkdir -p -- "$out_dir/$distro/$arch"
  cp -P -- "$tmp/staged/$arch/"*.rpm "$out_dir/$distro/$arch/"
  touch -d "@$SOURCE_DATE_EPOCH" -- "$out_dir/$distro/$arch/"*.rpm
done

for arch in $arches; do
  arch_dir="$out_dir/$distro/$arch"
  if [ -n "$gpg_key" ]; then
    # Sign every staged .rpm payload BEFORE createrepo_c computes repodata checksums.
    find "$arch_dir" -maxdepth 1 -type f -name '*.rpm' | LC_ALL=C sort > "$tmp/sign-list"
    while IFS= read -r pkg; do
      rpmsign --define "_gpg_name $gpg_key" --addsign -- "$pkg" >/dev/null
      touch -d "@$SOURCE_DATE_EPOCH" -- "$pkg"
    done < "$tmp/sign-list"
  fi
  if [ "$no_createrepo" -eq 0 ]; then
    createrepo_c --general-compress-type=gz --no-database \
      --revision "$SOURCE_DATE_EPOCH" -- "$arch_dir" >/dev/null
    if [ -n "$gpg_key" ]; then
      gpg --batch --yes --digest-algo SHA256 --local-user "$gpg_key" \
        --armor --detach-sign --output "$arch_dir/repodata/repomd.xml.asc" \
        -- "$arch_dir/repodata/repomd.xml"
    fi
  fi
done

if [ -n "$gpg_key" ]; then
  gpg --batch --yes --export-options export-minimal --armor --export -- "$gpg_key" \
    > "$out_dir/RPM-GPG-KEY-totaldrop"
  [ -s "$out_dir/RPM-GPG-KEY-totaldrop" ] || die "exported empty RPM GPG key for $gpg_key"
  repo_notice=""
else
  rm -f -- "$out_dir/RPM-GPG-KEY-totaldrop"
  repo_notice="# NOTE: staged with --unsigned (dry-run/test); sign with --gpg-key before publishing.
"
fi

case $distro in
fedora)
  printf '%s' "$repo_notice" > "$out_dir/totaldrop-fedora.repo"
  cat >> "$out_dir/totaldrop-fedora.repo" <<EOF
[totaldrop]
name=TotalDrop for Fedora
baseurl=$base_url/fedora/\$basearch/
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$base_url/RPM-GPG-KEY-totaldrop
EOF
  ;;
opensuse)
  printf '%s' "$repo_notice" > "$out_dir/totaldrop-opensuse.repo"
  cat >> "$out_dir/totaldrop-opensuse.repo" <<EOF
[totaldrop]
name=TotalDrop for openSUSE
baseurl=$base_url/opensuse/\$basearch/
enabled=1
autorefresh=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$base_url/RPM-GPG-KEY-totaldrop
EOF
  ;;
esac

echo "built RPM repository in $out_dir (distro=$distro, arches=$arches)"

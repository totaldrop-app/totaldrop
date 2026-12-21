#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build a deterministic, GPG-signable multi-arch APT repository from CI-built
# .deb packages (ADR 0003 & ADR 0015 Option 3: pkg.totaldrop.app/apt, #789).
#
#   packaging/stores/build-apt-repo.sh \
#     --debs <dir-with-deb-files> \
#     --out <repo-dir> \
#     [--suite stable] \
#     [--component main] \
#     [--origin TotalDrop] \
#     [--base-url https://pkg.totaldrop.app/apt] \
#     [--sha256sums <SHA256SUMS>] \
#     [--gpg-key <40-hex-fpr>[!] | --unsigned]
#
# Output layout:
#   <out>/pool/<component>/t/totaldrop/*.deb
#   <out>/dists/<suite>/<component>/binary-<arch>/Packages
#   <out>/dists/<suite>/<component>/binary-<arch>/Packages.gz
#   <out>/dists/<suite>/Release
#   <out>/dists/<suite>/Release.gpg          (when --gpg-key is set)
#   <out>/dists/<suite>/InRelease            (when --gpg-key is set)
#   <out>/totaldrop-archive-keyring.gpg      (minimal OpenPGP keyring, when --gpg-key is set)
#   <out>/totaldrop.sources                  (DEB822 /etc/apt/sources.list.d/ snippet)
set -eu
export LC_ALL=C

usage() {
  cat >&2 <<EOF
Usage: $0 --debs <dir> --out <dir> [--suite <name>] [--component <name>] \\
         [--origin <name>] [--base-url <https-url>] [--sha256sums <file>] \\
         [--gpg-key <40-hex-fpr>[!] | --unsigned]
EOF
  exit 2
}

sanitize_err() {
  printf '%s' "$1" | LC_ALL=C tr -cd ' -~'
}

die() {
  printf 'build-apt-repo.sh: %s\n' "$(sanitize_err "$1")" >&2
  exit 1
}

debs_dir=
out_dir=
suite=stable
component=main
origin=TotalDrop
base_url=https://pkg.totaldrop.app/apt
sha256sums_file=
gpg_key=
unsigned=0

while [ $# -gt 0 ]; do
  case $1 in
  --debs)
    [ $# -ge 2 ] || usage
    debs_dir=$2; shift 2 ;;
  --out)
    [ $# -ge 2 ] || usage
    out_dir=$2; shift 2 ;;
  --suite)
    [ $# -ge 2 ] || usage
    suite=$2; shift 2 ;;
  --component)
    [ $# -ge 2 ] || usage
    component=$2; shift 2 ;;
  --origin)
    [ $# -ge 2 ] || usage
    origin=$2; shift 2 ;;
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
  -h|--help)
    usage ;;
  *)
    die "unknown option: $1" ;;
  esac
done

[ -n "$debs_dir" ] || die "--debs is required"
[ -n "$out_dir" ] || die "--out is required"
[ -d "$debs_dir" ] || die "--debs directory not found: $debs_dir"

if [ -n "$gpg_key" ] && [ "$unsigned" -eq 1 ]; then
  die "--gpg-key and --unsigned are mutually exclusive"
fi
if [ -z "$gpg_key" ] && [ "$unsigned" -eq 0 ]; then
  die "specify either --gpg-key <40-hex-fpr> or --unsigned"
fi

# Strict POSIX case token validation: requires leading ASCII alphanumeric
# (rejecting leading '-', '_', '.', newlines, control chars, and '/').
validate_token() {
  val=$1 label=$2
  case $val in
  ""|[!A-Za-z0-9]*|*[!A-Za-z0-9._-]*)
    die "invalid $label: must match ^[A-Za-z0-9][A-Za-z0-9._-]*$" ;;
  esac
}
validate_token "$suite" "--suite"
validate_token "$component" "--component"
validate_token "$origin" "--origin"

# Guard leading-dash directory arguments before passing to find/rm/cp.
case $debs_dir in -*) debs_dir="./$debs_dir" ;; esac
case $out_dir in -*) out_dir="./$out_dir" ;; esac

if [ -n "$sha256sums_file" ]; then
  case $sha256sums_file in -*) sha256sums_file="./$sha256sums_file" ;; esac
  [ -f "$sha256sums_file" ] && [ ! -L "$sha256sums_file" ] || \
    die "--sha256sums file not found or not a regular file: $sha256sums_file"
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

command -v dpkg-deb >/dev/null 2>&1 || die "dpkg-deb is required"
command -v md5sum >/dev/null 2>&1 || die "md5sum is required"
command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required"
command -v sha512sum >/dev/null 2>&1 || die "sha512sum is required"
command -v gzip >/dev/null 2>&1 || die "gzip is required"

SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(date +%s)}
case $SOURCE_DATE_EPOCH in
""|*[!0-9]*) die "invalid SOURCE_DATE_EPOCH: $SOURCE_DATE_EPOCH" ;;
esac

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

# Collect, stage, and validate all .deb files in $tmp via shell globbing (never
# newline-delimited find/read) BEFORE touching $out_dir so any tampered,
# unlisted, or invalid input preserves existing repo outputs.
pool_rel="pool/$component/t/totaldrop"
mkdir -p -- "$tmp/pool"

found=0
arches=
for deb in "$debs_dir"/*.deb "$debs_dir"/.*.deb; do
  [ -e "$deb" ] || [ -L "$deb" ] || continue
  found=1
  base=${deb##*/}
  case $base in
  ""|.*|-*|*[!A-Za-z0-9._+~-]*) die "unsafe .deb filename: $base" ;;
  esac
  if [ -L "$deb" ] || [ ! -f "$deb" ]; then
    die "refusing symlinked or non-regular .deb file: $base"
  fi
  staged="$tmp/pool/$base"
  cp -P -- "$deb" "$staged"
  [ -f "$staged" ] && [ ! -L "$staged" ] || \
    die "refusing symlinked or non-regular .deb file: $base"
  verify_pkg_sha256 "$staged" "$base"
  arch=$(dpkg-deb -f -- "$staged" Architecture)
  case $arch in
  amd64|arm64|armhf|ppc64el|riscv64|s390x|i386|all) ;;
  *) die "unsupported Debian architecture '$arch' in $base" ;;
  esac
  case " $arches " in
  *" $arch "*) ;;
  *) arches="${arches:+$arches }$arch" ;;
  esac
done
[ "$found" -eq 1 ] || die "no .deb files found in $debs_dir"

# Clear previous suite/pool outputs only after all inputs passed validation.
rm -rf -- "$out_dir/$pool_rel" "$out_dir/dists/$suite"
mkdir -p -- "$out_dir/$pool_rel"
cp -P -- "$tmp/pool/"*.deb "$out_dir/$pool_rel/"

# Sort architectures canonically.
arches=$(printf '%s\n' $arches | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')

# Generate per-architecture Packages and deterministic Packages.gz.
find "$out_dir/$pool_rel" -maxdepth 1 -type f -name '*.deb' | LC_ALL=C sort > "$tmp/pool-list"
for arch in $arches; do
  bdir="$out_dir/dists/$suite/$component/binary-$arch"
  mkdir -p -- "$bdir"
  pkg_file="$bdir/Packages"
  : > "$pkg_file"
  while IFS= read -r deb; do
    d_arch=$(dpkg-deb -f -- "$deb" Architecture)
    if [ "$d_arch" != "$arch" ] && [ "$d_arch" != "all" ]; then
      continue
    fi
    base=$(basename -- "$deb")
    size=$(wc -c < "$deb" | tr -d ' ')
    md5=$(md5sum -- "$deb" | awk '{print $1}')
    sha256=$(sha256sum -- "$deb" | awk '{print $1}')
    sha512=$(sha512sum -- "$deb" | awk '{print $1}')
    # Strip trailing blank lines and guarantee a single newline before Filename:.
    dpkg-deb -f -- "$deb" | awk '
      { lines[NR] = $0 }
      END {
        last = NR
        while (last > 0 && lines[last] ~ /^[[:space:]]*$/) last--
        for (i = 1; i <= last; i++) print lines[i]
      }
    ' >> "$pkg_file"
    printf 'Filename: %s/%s\nSize: %s\nMD5sum: %s\nSHA256: %s\nSHA512: %s\n\n' \
      "$pool_rel" "$base" "$size" "$md5" "$sha256" "$sha512" >> "$pkg_file"
  done < "$tmp/pool-list"
  gzip -9 -n -c -- "$pkg_file" > "$bdir/Packages.gz"
done

# Generate Release file with RFC 2822 UTC date derived from SOURCE_DATE_EPOCH.
rel_date=$(LC_ALL=C date -u -d "@$SOURCE_DATE_EPOCH" '+%a, %d %b %Y %H:%M:%S UTC')
rel_file="$out_dir/dists/$suite/Release"

{
  printf 'Origin: %s\n' "$origin"
  printf 'Label: %s\n' "$origin"
  printf 'Suite: %s\n' "$suite"
  printf 'Codename: %s\n' "$suite"
  printf 'Date: %s\n' "$rel_date"
  printf 'Architectures: %s\n' "$arches"
  printf 'Components: %s\n' "$component"
  printf 'Description: Official TotalDrop APT repository\n'

  (
    cd -- "$out_dir/dists/$suite"
    files=$(find "./$component" -type f \( -name 'Packages' -o -name 'Packages.gz' \) | sed 's|^\./||' | LC_ALL=C sort)
    printf 'MD5Sum:\n'
    for f in $files; do
      sz=$(wc -c < "$f" | tr -d ' ')
      h=$(md5sum -- "$f" | awk '{print $1}')
      printf ' %s %16s %s\n' "$h" "$sz" "$f"
    done
    printf 'SHA256:\n'
    for f in $files; do
      sz=$(wc -c < "$f" | tr -d ' ')
      h=$(sha256sum -- "$f" | awk '{print $1}')
      printf ' %s %16s %s\n' "$h" "$sz" "$f"
    done
    printf 'SHA512:\n'
    for f in $files; do
      sz=$(wc -c < "$f" | tr -d ' ')
      h=$(sha512sum -- "$f" | awk '{print $1}')
      printf ' %s %16s %s\n' "$h" "$sz" "$f"
    done
  )
} > "$rel_file"

if [ -n "$gpg_key" ]; then
  command -v gpg >/dev/null 2>&1 || die "gpg is required when --gpg-key is set"
  gpg --batch --yes --digest-algo SHA256 --local-user "$gpg_key" \
    --armor --detach-sign --output "$out_dir/dists/$suite/Release.gpg" -- "$rel_file"
  gpg --batch --yes --digest-algo SHA256 --local-user "$gpg_key" \
    --clearsign --output "$out_dir/dists/$suite/InRelease" -- "$rel_file"
  gpg --batch --yes --export-options export-minimal --export -- "$gpg_key" \
    > "$out_dir/totaldrop-archive-keyring.gpg"
  [ -s "$out_dir/totaldrop-archive-keyring.gpg" ] || die "exported empty keyring for $gpg_key"
else
  rm -f -- "$out_dir/totaldrop-archive-keyring.gpg"
fi

# Emit modern DEB822 .sources snippet (never deprecated apt-key).
cat > "$out_dir/totaldrop.sources" <<EOF
Types: deb
URIs: $base_url
Suites: $suite
Components: $component
Signed-By: /usr/share/keyrings/totaldrop-archive-keyring.gpg
EOF

echo "built APT repository in $out_dir (suite=$suite, arches=$arches)"

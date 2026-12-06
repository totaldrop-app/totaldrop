#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Stage the Homebrew / Linuxbrew tap formula (totaldrop-app/homebrew-tap ->
# Formula/totaldrop-cli.rb) from a CLI release tag and its SHA256SUMS
# (ADR 0015, #789).
#
#   packaging/stores/prepare-homebrew.sh \
#     --tag cli-vX.Y.Z[-pre] \
#     --sha256sums <SHA256SUMS> \
#     --out <dir>
#
# Installs the CI-built static musl Linux binaries (x86_64, aarch64) and
# optional universal macOS archive directly from GitHub Releases (Option 3:
# zero third-party build farm; identical bytes to SHA256SUMS and Sigstore
# provenance).
set -eu

usage() {
  cat >&2 <<EOF
Usage: $0 --tag <cli-vX.Y.Z[-pre]> --sha256sums <SHA256SUMS> --out <dir>
EOF
  exit 2
}

die() {
  echo "prepare-homebrew.sh: $1" >&2
  exit 1
}

tag=
sha256sums_file=
out_dir=

while [ $# -gt 0 ]; do
  case $1 in
  --tag)
    [ $# -ge 2 ] || usage
    tag=$2; shift 2 ;;
  --sha256sums)
    [ $# -ge 2 ] || usage
    sha256sums_file=$2; shift 2 ;;
  --out)
    [ $# -ge 2 ] || usage
    out_dir=$2; shift 2 ;;
  -h|--help)
    usage ;;
  *)
    die "unknown option: $1" ;;
  esac
done

[ -n "$tag" ] || die "--tag is required"
[ -n "$sha256sums_file" ] || die "--sha256sums is required"
[ -n "$out_dir" ] || die "--out is required"
[ -f "$sha256sums_file" ] || die "SHA256SUMS not found: $sha256sums_file"

case $tag in
*'
'*) die "invalid --tag: must be a single line" ;;
cli-v*) ver=${tag#cli-v} ;;
*) die "invalid --tag: must start with 'cli-v'" ;;
esac

semver_re='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*))*)?$'
if ! printf '%s\n' "$ver" | grep -Eq "$semver_re"; then
  die "invalid version in --tag: expected cli-vX.Y.Z[-pre]"
fi

root=$(cd "$(dirname "$0")/../.." && pwd)
if [ -f "$root/Cargo.toml" ]; then
  cargo_ver=$(awk '
    /^\[workspace\.package\][[:space:]]*$/ { in_wp = 1; next }
    /^\[/ { in_wp = 0 }
    in_wp && /^version[[:space:]]*=[[:space:]]*"/ {
      sub(/^version[[:space:]]*=[[:space:]]*"/, "")
      sub(/".*/, "")
      print
      exit
    }
  ' "$root/Cargo.toml")
  if [ -n "$cargo_ver" ] && [ "$cargo_ver" != "$ver" ]; then
    die "version mismatch: --tag says '$ver', Cargo.toml [workspace.package] says '$cargo_ver'"
  fi
fi

linux_x64_name="totaldrop-cli-${ver}-x86_64-unknown-linux-musl.tar.gz"
linux_arm64_name="totaldrop-cli-${ver}-aarch64-unknown-linux-musl.tar.gz"
macos_uni_name="totaldrop-cli-${ver}-universal-apple-darwin.tar.gz"

parsed=$(awk \
  -v lx64="$linux_x64_name" \
  -v larm="$linux_arm64_name" \
  -v muni="$macos_uni_name" '
  { sub(/\r$/, "") }
  $0 == "" { next }
  /[\001-\037\177]/ {
    print "ERROR: control character in SHA256SUMS line " NR > "/dev/stderr"
    exit 1
  }
  $0 !~ /^[0-9a-f]{64} [ *][^[:space:]\/\\]+$/ {
    print "ERROR: malformed SHA256SUMS line " NR > "/dev/stderr"
    exit 1
  }
  {
    sum = substr($0, 1, 64)
    name = substr($0, 67)
    if (seen[name]++) {
      print "ERROR: duplicate entry in SHA256SUMS: " name > "/dev/stderr"
      exit 1
    }
    if (name == lx64) s_lx64 = sum
    else if (name == larm) s_larm = sum
    else if (name == muni) s_muni = sum
  }
  END {
    if (s_lx64 == "") { print "ERROR: missing " lx64 " in SHA256SUMS" > "/dev/stderr"; exit 1 }
    if (s_larm == "") { print "ERROR: missing " larm " in SHA256SUMS" > "/dev/stderr"; exit 1 }
    print "LX64 " s_lx64
    print "LARM " s_larm
    if (s_muni != "") print "MUNI " s_muni
  }
' "$sha256sums_file") || die "failed to parse $sha256sums_file"

sha_lx64=
sha_larm=
sha_muni=
while IFS=' ' read -r k v; do
  case $k in
  LX64) sha_lx64=$v ;;
  LARM) sha_larm=$v ;;
  MUNI) sha_muni=$v ;;
  esac
done <<EOF
$parsed
EOF

mkdir -p "$out_dir/Formula"
formula="$out_dir/Formula/totaldrop-cli.rb"
base_url="https://github.com/totaldrop-app/totaldrop/releases/download/$tag"

{
  cat <<EOF
# typed: false
# frozen_string_literal: true

# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

class TotaldropCli < Formula
  desc "Send files straight to another device, end-to-end encrypted (CLI)"
  homepage "https://totaldrop.app"
  version "$ver"
  license "GPL-3.0-or-later"

EOF
  if [ -n "$sha_muni" ]; then
    cat <<EOF
  on_macos do
    url "$base_url/$macos_uni_name"
    sha256 "$sha_muni"
  end

EOF
  fi
  cat <<EOF
  on_linux do
    on_intel do
      url "$base_url/$linux_x64_name"
      sha256 "$sha_lx64"
    end
    on_arm do
      url "$base_url/$linux_arm64_name"
      sha256 "$sha_larm"
    end
  end

  def install
    bin.install "totaldrop"
  end

  test do
    assert_match "totaldrop #{version}", shell_output("#{bin}/totaldrop --version")
  end
end
EOF
} > "$formula"

echo "staged Homebrew/Linuxbrew formula in $formula"

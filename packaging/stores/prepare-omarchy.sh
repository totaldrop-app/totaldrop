#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Stage an Omarchy Package Repository submission (omacom/omarchy-pkgs ->
# https://pkgs.omarchy.org/<channel>/<arch>, surfaced under Omarchy's
# Install > Package menu / `omarchy pkg add totaldrop`) (#789).
#
#   packaging/stores/prepare-omarchy.sh \
#     --tag linux-vX.Y.Z[-pre] \
#     --source-sha256 <64-hex> \
#     --out <dir> \
#     [--pkgbuild <path>] \
#     [--docker | --no-check]
#
# Output layout (matching omacom/omarchy-pkgs conventions):
#   <out>/pkgbuilds/totaldrop/PKGBUILD
#   <out>/pkgbuilds/totaldrop/.omarchy/package.json
#   <out>/PR_INSTRUCTIONS.md
#
# Key omacom/omarchy-pkgs invariants enforced here:
#   - arch=('x86_64' 'aarch64') (Omarchy's two published architectures)
#   - Pinned release tag tarball with unique prefix (totaldrop-$_ver.tar.gz::)
#     and real 64-hex sha256sums (never 'SKIP', never moving branch URLs)
#   - No $startdir references
#   - `.omarchy/package.json` uses `"source": "local"`, `"min_release_age": "24h"`,
#     `"rebuild_on": ["qt6-base"]`, and intentionally omits `"release_ring": "fast"`
#     because Qt 6 C++ binaries must stay ABI-locked to each channel's Qt snapshot.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
default_pkgbuild=$root/packaging/arch/PKGBUILD
check_namcap=$root/packaging/arch/check-namcap.sh

usage() {
  cat >&2 <<EOF
Usage: $0 --tag <linux-vX.Y.Z[-pre]> --source-sha256 <64-hex> --out <dir> \\
         [--pkgbuild <path>] [--docker | --no-check]
EOF
  exit 2
}

die() {
  echo "prepare-omarchy.sh: $1" >&2
  exit 1
}

tag=
source_sha256=
out_dir=
pkgbuild=$default_pkgbuild
use_docker=0
no_check=0

while [ $# -gt 0 ]; do
  case $1 in
  --tag)
    [ $# -ge 2 ] || usage
    tag=$2; shift 2 ;;
  --source-sha256)
    [ $# -ge 2 ] || usage
    source_sha256=$2; shift 2 ;;
  --out)
    [ $# -ge 2 ] || usage
    out_dir=$2; shift 2 ;;
  --pkgbuild)
    [ $# -ge 2 ] || usage
    pkgbuild=$2; shift 2 ;;
  --docker)
    use_docker=1; shift ;;
  --no-check)
    no_check=1; shift ;;
  -h|--help)
    usage ;;
  *)
    die "unknown option: $1" ;;
  esac
done

[ -n "$tag" ] || die "--tag is required"
[ -n "$source_sha256" ] || die "--source-sha256 is required"
[ -n "$out_dir" ] || die "--out is required"
[ -f "$pkgbuild" ] || die "PKGBUILD not found: $pkgbuild"
if [ "$use_docker" -eq 1 ] && [ "$no_check" -eq 1 ]; then
  die "--docker and --no-check are mutually exclusive"
fi

validate_single_line() {
  val=$1 label=$2
  case $val in
  *'
'*) die "invalid $label: must be a single line" ;;
  esac
}

validate_single_line "$tag" "--tag"
validate_single_line "$source_sha256" "--source-sha256"

case $tag in
linux-v*) ver=${tag#linux-v} ;;
*) die "invalid --tag: must start with 'linux-v'" ;;
esac

semver_re='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*))*)?$'
if ! printf '%s\n' "$ver" | grep -Eq "$semver_re"; then
  die "invalid version in --tag: expected linux-vX.Y.Z[-pre]"
fi

if [ "$source_sha256" = SKIP ] || [ "$source_sha256" = skip ]; then
  die "invalid --source-sha256: Omarchy forbids 'SKIP' checksums"
fi
if ! printf '%s\n' "$source_sha256" | grep -Eq '^[0-9a-f]{64}$'; then
  die "invalid --source-sha256: expected 64 lowercase hex characters"
fi

pb_ver=$(awk '/^_ver=/{ n++; v = substr($0, 6) } END { if (n != 1) exit 1; print v }' "$pkgbuild") || \
  die "$pkgbuild: expected exactly one _ver= line"
[ "$pb_ver" = "$ver" ] || \
  die "version mismatch: --tag says '$ver', $pkgbuild says '_ver=$pb_ver'"

pkg_dir="$out_dir/pkgbuilds/totaldrop"
mkdir -p "$pkg_dir/.omarchy"

# Generate Omarchy PKGBUILD from our canonical Arch PKGBUILD:
#  1. Restrict arch=() to Omarchy's supported architectures ('x86_64' 'aarch64').
#  2. Stamp the real 64-hex sha256sums for the tagged GitHub archive.
#  3. Use explicit pkgver so omacom/omarchy-pkgs upstream-watch can update
#     pkgver and _ver deterministically without bash substitution surprises.
pkgver=$(printf '%s' "$ver" | LC_ALL=C tr '-' '_')
awk -v sum="$source_sha256" -v pv="$pkgver" '
  /^pkgver=/ {
    n_pv++
    print "pkgver=" pv
    next
  }
  /^arch=\(/ {
    n_arch++
    print "arch=(\047x86_64\047 \047aarch64\047)"
    next
  }
  /^sha256sums=\(\047SKIP\047\)$/ {
    n_sum++
    print "sha256sums=(\047" sum "\047)"
    next
  }
  { print }
  END {
    if (n_pv != 1 || n_arch != 1 || n_sum != 1) exit 1
  }
' "$pkgbuild" > "$pkg_dir/PKGBUILD" || \
  die "$pkgbuild: expected exactly one pkgver=, arch=(...), and sha256sums=('SKIP') line"

# Enforce omacom/omarchy-pkgs recipe-hygiene invariants locally.
if grep -Eq "^sha256sums=.*SKIP" "$pkg_dir/PKGBUILD"; then
  die "generated PKGBUILD still contains SKIP"
fi
if grep -Eq '\$(\{startdir([^A-Za-z0-9_]|$)|startdir([^A-Za-z0-9_]|$))' "$pkg_dir/PKGBUILD"; then
  die "generated PKGBUILD contains forbidden \$startdir reference"
fi
if ! grep -Eq '(\$pkgname|totaldrop)-\$_ver\.tar\.gz::https://github\.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v\$_ver\.tar\.gz' "$pkg_dir/PKGBUILD"; then
  die "generated PKGBUILD must pin a unique-prefixed tagged GitHub release tarball"
fi

# Generate .omarchy/package.json with anchored upstream GitHub release watch.
# Prerelease tags (e.g., linux-v0.3.0-beta.7) set allow_prerelease: true and
# map the hyphen to Arch's underscore in pkgver while updating _ver.
case $ver in
*-*)
  cat > "$pkg_dir/.omarchy/package.json" <<'EOF'
{
  "source": "local",
  "min_release_age": "24h",
  "rebuild_on": [
    "qt6-base"
  ],
  "upstream": {
    "watch": {
      "github": "totaldrop-app/totaldrop",
      "allow_prerelease": true,
      "pattern": "^linux-v(?P<version>[0-9]+\\.[0-9]+\\.[0-9]+)-(?P<pre>[A-Za-z0-9.]+)$",
      "version": "{version}_{pre}",
      "variables": {
        "_ver": "{version}-{pre}"
      }
    }
  }
}
EOF
  ;;
*)
  cat > "$pkg_dir/.omarchy/package.json" <<'EOF'
{
  "source": "local",
  "min_release_age": "24h",
  "rebuild_on": [
    "qt6-base"
  ],
  "upstream": {
    "watch": {
      "github": "totaldrop-app/totaldrop",
      "pattern": "^linux-v(?P<version>[0-9]+\\.[0-9]+\\.[0-9]+)$",
      "variables": {
        "_ver": "{version}"
      }
    }
  }
}
EOF
  ;;
esac

cat > "$out_dir/PR_INSTRUCTIONS.md" <<EOF
# Omarchy Package Repository Submission (\`omacom/omarchy-pkgs\`)

Staged for release \`$tag\` (\`pkgver=$pkgver\`, \`arch=('x86_64' 'aarch64')\`).

## Steps to submit \`totaldrop\` to \`omacom/omarchy-pkgs\`

1. Fork \`https://github.com/omacom/omarchy-pkgs\` and create a branch off \`master\`:
   \`\`\`sh
   git checkout -b add-totaldrop
   \`\`\`
2. Copy \`pkgbuilds/totaldrop/\` into the repository root.
3. Update \`release/owners.json\` (on Arch Linux, or copy the lines printed by CI's \`self-tests\`):
   \`\`\`sh
   bin/release-owners totaldrop
   \`\`\`
4. Verify the upstream watch and pinned sources locally:
   \`\`\`sh
   python helpers/upstream-watch.py check pkgbuilds/totaldrop
   tests/pinned-sources.sh
   tests/package-metadata.sh
   python tests/recipe-hygiene.py
   \`\`\`
5. Build locally for \`x86_64\` (Omarchy CI builds \`aarch64\` natively on \`ubuntu-24.04-arm\`):
   \`\`\`sh
   bin/build --package totaldrop
   \`\`\`
6. Open a pull request against \`omacom/omarchy-pkgs\` \`master\` with only \`pkgbuilds/totaldrop/\` and \`release/owners.json\`.
   - Note: \`totaldrop\` is intentionally kept off \`release_ring: "fast"\` and declares \`"rebuild_on": ["qt6-base"]\` so its Qt 6 binary stays ABI-aligned across \`edge -> rc -> stable\`.
   - Beta-to-stable transition: prerelease builds track \`^linux-v...-<pre>$\` with \`allow_prerelease: true\`. When TotalDrop cuts its first stable \`linux-vX.Y.Z\` release, re-run \`prepare-omarchy.sh --tag linux-vX.Y.Z\` and open a PR updating \`.omarchy/package.json\` to the stable pattern without \`allow_prerelease\`.
   - Once merged and promoted, Omarchy users install TotalDrop directly from **Install > Package** or \`omarchy pkg add totaldrop\`.
EOF

if [ "$no_check" -eq 1 ]; then
  echo "staged Omarchy package in $pkg_dir (skipped makepkg/namcap checks)"
  exit 0
fi

# Validate JSON structure and upstream-watch regex against --tag when python3 is available.
if command -v python3 >/dev/null 2>&1; then
  python3 -I - "$pkg_dir/.omarchy/package.json" "$tag" "$pkgver" "$ver" <<'PY'
import json, re, sys
meta_path, tag, want_pkgver, want_ver = sys.argv[1:5]
with open(meta_path, "r", encoding="utf-8") as fh:
    data = json.load(fh)
assert data.get("source") == "local", "source must be local"
assert "release_ring" not in data, "Qt 6 package must not set release_ring: fast"
assert "channels" not in data, "retired channels key must not be present"
assert data.get("rebuild_on") == ["qt6-base"], "rebuild_on must track qt6-base"
watch = data["upstream"]["watch"]
assert watch.get("github") == "totaldrop-app/totaldrop"
m = re.fullmatch(watch["pattern"], tag)
assert m is not None, f"watch pattern {watch['pattern']!r} did not match {tag!r}"
groups = m.groupdict()
got_ver = watch["variables"]["_ver"].format(**groups)
assert got_ver == want_ver, f"_ver formatted to {got_ver!r}, expected {want_ver!r}"
got_pkgver = watch.get("version", "{version}").format(**groups)
assert got_pkgver == want_pkgver, f"pkgver formatted to {got_pkgver!r}, expected {want_pkgver!r}"
PY
fi

if [ "$use_docker" -eq 1 ]; then
  if ! docker image inspect totaldrop-build-arch >/dev/null 2>&1; then
    die "Docker image 'totaldrop-build-arch' not found"
  fi
  "$check_namcap" "$pkg_dir/PKGBUILD"
fi

echo "staged Omarchy package in $pkg_dir"

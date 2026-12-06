#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Stage a Flathub submission bundle (app.totaldrop.TotalDrop) for a tagged
# Linux release (ADR 0014, #789):
#   - <out>/app.totaldrop.TotalDrop.yml  (replaces local `type: dir` source
#                                         with immutable tagged GitHub archive
#                                         + verified 64-hex SHA-256)
#   - <out>/flathub.json                 (only-arches: x86_64, aarch64)
#   - <out>/lint-exceptions.json         (documented read-only theme paths)
#   - <out>/cargo-sources.json           (generated from Cargo.lock via
#                                         tools/flatpak-cargo-sources.mjs)
#   - <out>/SUBMISSION_CHECKLIST.md      (Flathub PR + domain verification)
#
#   packaging/stores/prepare-flathub.sh \
#     --tag linux-vX.Y.Z[-pre] \
#     --source-sha256 <64-hex> \
#     --out <dir> \
#     [--skip-cargo-sources]
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
manifest_src=$root/packaging/flatpak/app.totaldrop.TotalDrop.yml
flathub_json=$root/packaging/flatpak/flathub.json
lint_exc=$root/packaging/flatpak/lint-exceptions.json
metainfo=$root/packaging/linux/app.totaldrop.TotalDrop.metainfo.xml
cargo_gen=$root/tools/flatpak-cargo-sources.mjs

usage() {
  cat >&2 <<EOF
Usage: $0 --tag <linux-vX.Y.Z[-pre]> --source-sha256 <64-hex> --out <dir> \\
         [--skip-cargo-sources]
EOF
  exit 2
}

die() {
  echo "prepare-flathub.sh: $1" >&2
  exit 1
}

tag=
source_sha256=
out_dir=
skip_cargo=0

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
  --skip-cargo-sources)
    skip_cargo=1; shift ;;
  -h|--help)
    usage ;;
  *)
    die "unknown option: $1" ;;
  esac
done

[ -n "$tag" ] || die "--tag is required"
[ -n "$source_sha256" ] || die "--source-sha256 is required"
[ -n "$out_dir" ] || die "--out is required"
[ -f "$manifest_src" ] || die "Flatpak manifest not found: $manifest_src"
[ -f "$flathub_json" ] || die "flathub.json not found: $flathub_json"
[ -f "$lint_exc" ] || die "lint-exceptions.json not found: $lint_exc"
[ -f "$metainfo" ] || die "metainfo.xml not found: $metainfo"

case $tag in
*'
'*) die "invalid --tag: must be a single line" ;;
linux-v*) ver=${tag#linux-v} ;;
*) die "invalid --tag: must start with 'linux-v'" ;;
esac

semver_re='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*))*)?$'
if ! printf '%s\n' "$ver" | grep -Eq "$semver_re"; then
  die "invalid version in --tag: expected linux-vX.Y.Z[-pre]"
fi

case $source_sha256 in
*'
'*) die "invalid --source-sha256: must be a single line" ;;
esac
if ! printf '%s\n' "$source_sha256" | grep -Eq '^[0-9a-f]{64}$'; then
  die "invalid --source-sha256: expected 64 lowercase hex characters"
fi

# Verify --tag agrees with linux/Cargo.toml in the checkout (P2-3).
if [ -f "$root/linux/Cargo.toml" ]; then
  cargo_ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/linux/Cargo.toml" | head -n 1)
  [ "$cargo_ver" = "$ver" ] || \
    die "version mismatch: --tag says '$ver', linux/Cargo.toml says '$cargo_ver'"
fi

# Verify AppStream metainfo has required Flathub fields (screenshot, branding,
# OARS content rating, developer id, desktop launchable).
for req in '<id>app.totaldrop.TotalDrop</id>' '<screenshots>' '<content_rating type="oars-1.1"/>' '<launchable type="desktop-id">app.totaldrop.TotalDrop.desktop</launchable>'; do
  grep -qF "$req" "$metainfo" || die "$metainfo missing required Flathub AppStream tag: $req"
done

mkdir -p "$out_dir"
out_manifest="$out_dir/app.totaldrop.TotalDrop.yml"

# Rewrite the local `type: dir` working-tree source (including its indented
# `path:` and `skip:` sub-keys/lists) into an immutable GitHub release archive
# with verified SHA-256 while preserving every other line.
awk -v tag="$tag" -v sha="$source_sha256" '
  function indent_of(s) {
    match(s, /^[[:space:]]*/)
    return RLENGTH
  }
  !replaced && /^[[:space:]]*- type: dir[[:space:]]*$/ {
    dir_indent = indent_of($0)
    pad = substr($0, 1, dir_indent)
    in_dir = 1
    replaced = 1
    print pad "- type: archive"
    print pad "  url: https://github.com/totaldrop-app/totaldrop/archive/refs/tags/" tag ".tar.gz"
    print pad "  sha256: " sha
    next
  }
  in_dir {
    if ($0 ~ /^[[:space:]]*$/) {
      next
    }
    if (indent_of($0) > dir_indent) {
      next
    }
    in_dir = 0
  }
  { print }
  END {
    if (!replaced) exit 1
  }
' "$manifest_src" > "$out_manifest" || \
  die "could not locate '- type: dir' source block in $manifest_src"

if grep -qE '^[[:space:]]*- type: dir([[:space:]]|$)' "$out_manifest"; then
  die "generated manifest still contains local 'type: dir' source"
fi
if grep -qE '^[[:space:]]*(skip:|- \.git)([[:space:]]|$)' "$out_manifest"; then
  die "generated manifest still contains leftover dir-source skip entries"
fi
grep -qF "url: https://github.com/totaldrop-app/totaldrop/archive/refs/tags/$tag.tar.gz" "$out_manifest" || \
  die "generated manifest missing release archive URL"
grep -qF "sha256: $source_sha256" "$out_manifest" || \
  die "generated manifest missing release archive SHA-256"

# Parse-validate generated YAML when ruby is available.
if command -v ruby >/dev/null 2>&1; then
  ruby -ryaml -e 'YAML.safe_load(File.read(ARGV[0]))' "$out_manifest" || \
    die "generated Flathub manifest failed YAML syntax validation"
fi

cp "$flathub_json" "$out_dir/flathub.json"
cp "$lint_exc" "$out_dir/lint-exceptions.json"

if [ "$skip_cargo" -eq 0 ]; then
  command -v node >/dev/null 2>&1 || die "node is required to generate cargo-sources.json (or pass --skip-cargo-sources)"
  TD_MOD="$cargo_gen" TD_LOCK="$root/Cargo.lock" TD_OUT="$out_dir/cargo-sources.json" \
    node --input-type=module - <<'JS'
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
const { packages, sources } = await import(pathToFileURL(process.env.TD_MOD).href);
const out = JSON.stringify(sources(packages(readFileSync(process.env.TD_LOCK, "utf8"))), null, 4) + "\n";
writeFileSync(process.env.TD_OUT, out);
JS
fi

cat > "$out_dir/SUBMISSION_CHECKLIST.md" <<EOF
# Flathub Submission Checklist (\`app.totaldrop.TotalDrop\`)

Staged for release \`$tag\` (\`x86_64\` and \`aarch64\`).

## 1. Initial Flathub Submission PR
1. Fork \`https://github.com/flathub/flathub\` and create branch \`app.totaldrop.TotalDrop\` off \`new-pr\`.
2. Add the staged files:
   - \`app.totaldrop.TotalDrop.yml\`
   - \`flathub.json\`
   - \`cargo-sources.json\`
3. Request inclusion of \`lint-exceptions.json\` rationale in the Flathub review thread (read-only theme files for Qt theme matching per \`docs/tasarim.md\`).
4. Run \`flatpak-builder-lint --exceptions --user-exceptions lint-exceptions.json manifest app.totaldrop.TotalDrop.yml\` and \`flatpak-builder-lint appstream\` before opening the PR.

## 2. Flathub Verified App Badge (\`totaldrop.app\`)
Once accepted onto Flathub, verify domain ownership for \`app.totaldrop.TotalDrop\`:
1. Copy the verification UUID from Flathub Developer Portal -> App Settings -> Verification.
2. Publish it at \`https://totaldrop.app/.well-known/org.flathub.VerifiedApps.txt\` via a PR adding \`site/public/.well-known/org.flathub.VerifiedApps.txt\`.
3. Click Verify on Flathub so GNOME Software, KDE Discover, Steam Deck Discover, COSMIC Store, and Linux Mint Software Manager show the **Verified** checkmark.
EOF

echo "staged Flathub submission in $out_dir"

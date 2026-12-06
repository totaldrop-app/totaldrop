#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Stage Fedora COPR (.copr/Makefile + pinned totaldrop.spec) and openSUSE
# Build Service (OBS _service + pinned totaldrop.spec) submission inputs
# (ADR 0015 named build-farm exceptions, #789).
#
#   packaging/stores/prepare-copr-obs.sh \
#     --tag linux-vX.Y.Z[-pre] \
#     --source-sha256 <64-hex> \
#     --out <dir>
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
spec_src=$root/packaging/rpm/totaldrop.spec

usage() {
  cat >&2 <<EOF
Usage: $0 --tag <linux-vX.Y.Z[-pre]> --source-sha256 <64-hex> --out <dir>
EOF
  exit 2
}

die() {
  echo "prepare-copr-obs.sh: $1" >&2
  exit 1
}

tag=
source_sha256=
out_dir=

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
  -h|--help)
    usage ;;
  *)
    die "unknown option: $1" ;;
  esac
done

[ -n "$tag" ] || die "--tag is required"
[ -n "$source_sha256" ] || die "--source-sha256 is required"
[ -n "$out_dir" ] || die "--out is required"
[ -f "$spec_src" ] || die "RPM spec not found: $spec_src"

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

spec_ver=$(sed -n 's/^%global upstream_version //p' "$spec_src" | head -n 1)
[ "$spec_ver" = "$ver" ] || \
  die "version mismatch: --tag says '$ver', $spec_src says 'upstream_version $spec_ver'"

tarball="totaldrop-linux-v${ver}.tar.gz"
tarball_url="https://github.com/totaldrop-app/totaldrop/archive/refs/tags/${tag}.tar.gz"

# --- Fedora COPR ---
mkdir -p "$out_dir/copr/.copr"
cp "$spec_src" "$out_dir/copr/totaldrop.spec"
cat > "$out_dir/copr/.copr/Makefile" <<EOF
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Fedora COPR Make-SRPM build entry point for TotalDrop $tag.
# Verifies the pinned release tarball SHA-256 before building the SRPM.
#
# Note: COPR mock chroots build offline without network access. Before
# enabling automated COPR binary builds, vendor Cargo crates into Source1
# (e.g., via \`cargo vendor\`) and ensure the chroot provides Rust >=
# rust-toolchain.toml.

TARBALL := $tarball
TARBALL_URL := $tarball_url
TARBALL_SHA256 := $source_sha256

.PHONY: srpm
srpm:
	mkdir -p "\$(outdir)"
	curl -fsSL --proto '=https' --tlsv1.2 -o "\$(outdir)/\$(TARBALL)" "\$(TARBALL_URL)"
	printf '%s  %s\n' "\$(TARBALL_SHA256)" "\$(outdir)/\$(TARBALL)" | sha256sum -c -
	rpmbuild -bs --define "_sourcedir \$(outdir)" --define "_srcrpmdir \$(outdir)" totaldrop.spec
	rm -f "\$(outdir)/\$(TARBALL)"
EOF

# --- openSUSE Build Service (OBS) ---
mkdir -p "$out_dir/obs"
cat > "$out_dir/obs/_service" <<EOF
<services>
  <service name="download_url" mode="manual">
    <param name="protocol">https</param>
    <param name="host">github.com</param>
    <param name="path">/totaldrop-app/totaldrop/archive/refs/tags/$tag.tar.gz</param>
    <param name="filename">$tarball</param>
  </service>
  <service name="verify_file" mode="manual">
    <param name="file">$tarball</param>
    <param name="verifier">sha256</param>
    <param name="checksum">$source_sha256</param>
  </service>
</services>
EOF

obs_spec=
if [ -f "$root/packaging/rpm/totaldrop-opensuse.spec" ]; then
  obs_spec="$root/packaging/rpm/totaldrop-opensuse.spec"
elif [ -f "$root/packaging/opensuse/totaldrop.spec" ]; then
  obs_spec="$root/packaging/opensuse/totaldrop.spec"
fi

if [ -n "$obs_spec" ]; then
  obs_ver=$(sed -n 's/^%global upstream_version //p' "$obs_spec" | head -n 1)
  [ "$obs_ver" = "$ver" ] || \
    die "version mismatch: --tag says '$ver', $obs_spec says 'upstream_version $obs_ver'"
  cp -- "$obs_spec" "$out_dir/obs/totaldrop.spec"
else
  cat > "$out_dir/obs/README.md" <<EOF
# openSUSE OBS Staging Notice

\`packaging/rpm/totaldrop-opensuse.spec\` is not present on this branch yet
(tracked in #758 / PR #760). Fedora's \`packaging/rpm/totaldrop.spec\` uses
Fedora Qt 6 package names and is intentionally NOT copied here.

Once \`packaging/rpm/totaldrop-opensuse.spec\` lands, re-run
\`prepare-copr-obs.sh\` to stage \`obs/totaldrop.spec\` alongside
\`obs/_service\` (with offline \`cargo vendor\` crates for OBS chroots).
EOF
fi

echo "staged COPR and OBS submissions in $out_dir"

#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Stage Nixpkgs (RFC 140 pkgs/by-name/to/totaldrop/package.nix), Alpine aports
# (testing/totaldrop/APKBUILD), AppImageHub (AppImage/appimage.github.io ->
# data/TotalDrop + AM/AppMan metadata), and Snap Store submission metadata for
# a tagged Linux release (#789).
#
#   packaging/stores/prepare-community-stores.sh \
#     --tag linux-vX.Y.Z[-pre] \
#     --source-sha256 <64-hex> \
#     --source-sha512 <128-hex> \
#     --out <dir> \
#     [--source-sri <sha256-...>] \
#     [--cargo-hash <sha256-...>]
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)

usage() {
  cat >&2 <<EOF
Usage: $0 --tag <linux-vX.Y.Z[-pre]> --source-sha256 <64-hex> \\
         --source-sha512 <128-hex> --out <dir> \\
         [--source-sri <sha256-...>] [--cargo-hash <sha256-...>]
EOF
  exit 2
}

die() {
  echo "prepare-community-stores.sh: $1" >&2
  exit 1
}

tag=
source_sha256=
source_sha512=
source_sri=
cargo_hash=
out_dir=

while [ $# -gt 0 ]; do
  case $1 in
  --tag)
    [ $# -ge 2 ] || usage
    tag=$2; shift 2 ;;
  --source-sha256)
    [ $# -ge 2 ] || usage
    source_sha256=$2; shift 2 ;;
  --source-sha512)
    [ $# -ge 2 ] || usage
    source_sha512=$2; shift 2 ;;
  --source-sri)
    [ $# -ge 2 ] || usage
    source_sri=$2; shift 2 ;;
  --cargo-hash)
    [ $# -ge 2 ] || usage
    cargo_hash=$2; shift 2 ;;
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
[ -n "$source_sha512" ] || die "--source-sha512 is required"
[ -n "$out_dir" ] || die "--out is required"

validate_single_line() {
  val=$1 label=$2
  case $val in
  *'
'*) die "invalid $label: must be a single line" ;;
  esac
}

validate_single_line "$tag" "--tag"
validate_single_line "$source_sha256" "--source-sha256"
validate_single_line "$source_sha512" "--source-sha512"

case $tag in
linux-v*) ver=${tag#linux-v} ;;
*) die "invalid --tag: must start with 'linux-v'" ;;
esac

semver_re='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*))*)?$'
if ! printf '%s\n' "$ver" | grep -Eq "$semver_re"; then
  die "invalid version in --tag: expected linux-vX.Y.Z[-pre]"
fi

# Verify --tag agrees with linux/Cargo.toml in the checkout (P2-3).
if [ -f "$root/linux/Cargo.toml" ]; then
  cargo_ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/linux/Cargo.toml" | head -n 1)
  [ "$cargo_ver" = "$ver" ] || \
    die "version mismatch: --tag says '$ver', linux/Cargo.toml says '$cargo_ver'"
fi

printf '%s\n' "$source_sha256" | grep -Eq '^[0-9a-f]{64}$' || \
  die "invalid --source-sha256: expected 64 lowercase hex characters"
printf '%s\n' "$source_sha512" | grep -Eq '^[0-9a-f]{128}$' || \
  die "invalid --source-sha512: expected 128 lowercase hex characters"

if [ -n "$source_sri" ]; then
  validate_single_line "$source_sri" "--source-sri"
  printf '%s\n' "$source_sri" | grep -Eq '^sha256-[A-Za-z0-9+/]{43}=$' || \
    die "invalid --source-sri: expected Nix SRI format sha256-<43-base64>="
  nix_src_hash="\"$source_sri\";"
else
  nix_src_hash="lib.fakeHash; # TODO: compute via nix-prefetch-github before opening nixpkgs PR"
fi

if [ -n "$cargo_hash" ]; then
  validate_single_line "$cargo_hash" "--cargo-hash"
  printf '%s\n' "$cargo_hash" | grep -Eq '^sha256-[A-Za-z0-9+/]{43}=$' || \
    die "invalid --cargo-hash: expected Nix SRI format sha256-<43-base64>="
  nix_cargo_hash="\"$cargo_hash\";"
else
  nix_cargo_hash="lib.fakeHash; # TODO: compute via nix build before opening nixpkgs PR"
fi

# 1. Nixpkgs RFC-140 pkgs/by-name/to/totaldrop/package.nix
mkdir -p "$out_dir/nixpkgs/pkgs/by-name/to/totaldrop"
cat > "$out_dir/nixpkgs/pkgs/by-name/to/totaldrop/package.nix" <<EOF
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
{
  lib,
  stdenv,
  rustPlatform,
  fetchFromGitHub,
  pkg-config,
  qt6,
  clang,
  wayland,
  wayland-protocols,
  wayland-scanner,
  libxcb,
}:

let
  qtBuildEnv = qt6.env "totaldrop-qt6-env" [ qt6.qtdeclarative ];
in
rustPlatform.buildRustPackage (finalAttrs: {
  pname = "totaldrop";
  version = "$ver";

  src = fetchFromGitHub {
    owner = "totaldrop-app";
    repo = "totaldrop";
    tag = "$tag";
    hash = $nix_src_hash
  };

  cargoHash = $nix_cargo_hash

  nativeBuildInputs = [
    pkg-config
    clang
    wayland-scanner
    wayland-protocols
    qt6.wrapQtAppsHook
    qt6.qttools
  ];

  buildInputs = [
    wayland
    libxcb
    qt6.qtbase
    qt6.qtdeclarative
    qt6.qtsvg
    qt6.qtwayland
  ];

  cargoBuildFlags = [
    "-p"
    "totaldrop-linux"
    "-p"
    "totaldrop-cli"
  ];

  # Keep Qt resource timestamps out of binaries for reproducibility (#252).
  CXX_QT_AUTORCC_OPTIONS = "--format-version:1:--no-zstd";

  # CXX-Qt requires a unified Qt prefix containing both qtbase and qtdeclarative.
  preConfigure = ''
    export QMAKE="\${qtBuildEnv}/bin/qmake"
  '';

  # Unit tests run without a graphical display.
  QT_QPA_PLATFORM = "offscreen";
  doCheck = false;

  installPhase = ''
    runHook preInstall
    sh packaging/linux/install.sh "" "\$out" "target/\${stdenv.hostPlatform.rust.rustcTargetSpec}/release"
    install -Dm644 -t "\$out/share/licenses/totaldrop" \
      LICENSES/GPL-3.0-or-later.txt \
      LICENSES/MIT.txt \
      LICENSES/Apache-2.0.txt \
      LICENSING.md
    runHook postInstall
  '';

  # Wrap only the Qt desktop binary; keep the pure-Rust CLI unwrapped.
  dontWrapQtApps = true;
  postFixup = ''
    wrapQtApp "\$out/bin/totaldrop-desktop"
  '';

  meta = {
    description = "Send files straight to another device, end-to-end encrypted";
    homepage = "https://totaldrop.app";
    changelog = "https://github.com/totaldrop-app/totaldrop/blob/$tag/CHANGELOG.md";
    license = with lib.licenses; [
      gpl3Plus
      mit
      asl20
    ];
    mainProgram = "totaldrop-desktop";
    platforms = lib.platforms.linux;
  };
})
EOF

# 2. Alpine Linux aports (testing/totaldrop/APKBUILD)
apk_ver=$(printf '%s' "$ver" | sed -E 's/-([a-zA-Z]+)\.([0-9]+)$/_\1\2/; s/-/_/g')
mkdir -p "$out_dir/aports/testing/totaldrop"
cat > "$out_dir/aports/testing/totaldrop/APKBUILD" <<EOF
# Contributor: TotalDrop <hello@totaldrop.app>
# Maintainer: TotalDrop <hello@totaldrop.app>
pkgname=totaldrop
_ver=$ver
pkgver=$apk_ver
pkgrel=0
pkgdesc="Send files straight to another device, end-to-end encrypted"
url="https://totaldrop.app"
arch="x86_64 aarch64 armv7 ppc64le riscv64 loongarch64"
license="GPL-3.0-or-later AND (MIT OR Apache-2.0)"
depends="
	hicolor-icon-theme
	qt6-qtbase
	qt6-qtdeclarative
	qt6-qtsvg
	qt6-qtwayland
	xdg-desktop-portal
	"
makedepends="
	cargo
	cargo-auditable
	clang
	libxcb-dev
	lld
	pkgconf
	qt6-qtbase-dev
	qt6-qtbase-private-dev
	qt6-qtdeclarative-dev
	qt6-qtsvg-dev
	qt6-qtwayland-dev
	wayland-dev
	wayland-protocols
	"
checkdepends="dbus"
options="net"
source="\$pkgname-\$_ver.tar.gz::https://github.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v\$_ver.tar.gz"
builddir="\$srcdir/totaldrop-linux-v\$_ver"

prepare() {
	default_prepare
	cargo fetch --target="\$CTARGET" --locked
}

build() {
	export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd
	cargo auditable build --release --frozen -p totaldrop-linux -p totaldrop-cli
}

check() {
	export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd
	cargo test --release --frozen -p totaldrop-linux -p totaldrop-proto
}

package() {
	packaging/linux/install.sh "\$pkgdir" /usr target/release
	install -Dm644 LICENSES/GPL-3.0-or-later.txt "\$pkgdir/usr/share/licenses/\$pkgname/GPL-3.0-or-later.txt"
	install -Dm644 LICENSES/MIT.txt "\$pkgdir/usr/share/licenses/\$pkgname/MIT.txt"
	install -Dm644 LICENSES/Apache-2.0.txt "\$pkgdir/usr/share/licenses/\$pkgname/Apache-2.0.txt"
	install -Dm644 LICENSING.md "\$pkgdir/usr/share/licenses/\$pkgname/LICENSING.md"
}

sha512sums="
$source_sha512  totaldrop-$ver.tar.gz
"
EOF

# 3. AppImageHub (AppImage/appimage.github.io -> data/TotalDrop) & AM/AppMan
# AppImageHub indexes prebuilt GitHub Release AppImages via a single-line URL
# entry under data/<AppName> pointing to the release's direct .AppImage asset
# (once the .AppImage release assets from #761/#764 are published).
mkdir -p "$out_dir/appimagehub/data" "$out_dir/am-appman"
cat > "$out_dir/appimagehub/data/TotalDrop" <<EOF
https://github.com/totaldrop-app/totaldrop/releases/download/$tag/totaldrop-$ver-x86_64.AppImage
EOF

cat > "$out_dir/am-appman/totaldrop.json" <<EOF
{
  "name": "totaldrop",
  "description": "Send files straight to another device, end-to-end encrypted",
  "homepage": "https://totaldrop.app",
  "repository": "https://github.com/totaldrop-app/totaldrop",
  "release_tag": "$tag",
  "assets_note": "Published once #761 (.AppImage release workflow) lands in a linux-v* release.",
  "assets": {
    "x86_64": "https://github.com/totaldrop-app/totaldrop/releases/download/$tag/totaldrop-$ver-x86_64.AppImage",
    "aarch64": "https://github.com/totaldrop-app/totaldrop/releases/download/$tag/totaldrop-$ver-aarch64.AppImage",
    "armhf": "https://github.com/totaldrop-app/totaldrop/releases/download/$tag/totaldrop-$ver-armhf.AppImage"
  },
  "checksums_url": "https://github.com/totaldrop-app/totaldrop/releases/download/$tag/SHA256SUMS",
  "provenance_url": "https://github.com/totaldrop-app/totaldrop/releases/download/$tag/totaldrop-linux-$ver.sigstore.json"
}
EOF

# 4. Snap Store submission metadata & channel-release checklist
mkdir -p "$out_dir/snap-store"
cat > "$out_dir/snap-store/RELEASE_NOTES.md" <<EOF
# Snap Store Submission (\`snapcraft.io/totaldrop\`)

Staged for release \`$tag\` (\`version=$ver\`).

> Prerequisite: attach CI-built \`.snap\` release artifacts via #762 (\`packaging/snap/snapcraft.yaml\`) before uploading.

## Store Listing Metadata
- **Snap Name:** \`totaldrop\` (register exclusively under the official TotalDrop publisher account per ADR 0012)
- **Title:** TotalDrop
- **Summary:** Send files straight to another device
- **License:** \`GPL-3.0-or-later AND (MIT OR Apache-2.0)\`
- **Website:** https://totaldrop.app
- **Source:** https://github.com/totaldrop-app/totaldrop
- **Issues:** https://github.com/totaldrop-app/totaldrop/issues
- **Confinement:** \`strict\` (\`base: core24\`, \`kde-neon-6\` extension)

## Automated Upload Command (protected \`linux-release\` environment)
\`\`\`sh
# Export credential once via: snapcraft export-login --snaps=totaldrop --acls=package_upload,package_release snapcraft.login
# Store in GitHub environment secret SNAPCRAFT_STORE_CREDENTIALS (never commit).
snapcraft upload --release=beta "totaldrop_${ver}_amd64.snap"
\`\`\`
EOF

echo "staged Nixpkgs, Alpine aports, AppImageHub/AM, and Snap Store bundles in $out_dir"

#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Stage AUR submission files (PKGBUILD and .SRCINFO) for a Linux release
# tag (ADR 0015, #34):
#   - <out>/totaldrop/:     source PKGBUILD from packaging/arch/PKGBUILD with
#                           the tag tarball's real SHA-256 (never 'SKIP')
#   - <out>/totaldrop-bin/: binary PKGBUILD derived from packaging/arch/PKGBUILD
#                           metadata, unpacking the CI-built .pkg.tar.zst
#                           archives (x86_64 and optional aarch64/armv7h/riscv64)
#                           verified against their release SHA-256 checksums
#
#   packaging/arch/prepare-aur.sh \
#     --tag linux-vX.Y.Z[-pre] \
#     --source-sha256 <64-hex> \
#     --out <dir> \
#     [--sha256sums <SHA256SUMS> | --bin-sha256 <64-hex>] \
#     [--pkgbuild <path>] \
#     [--docker | --no-srcinfo] \
#     [--verify-bin-pkg <totaldrop-*.pkg.tar.zst>]
#
# By default, .SRCINFO is generated with makepkg --printsrcinfo and each
# generated PKGBUILD is linted with packaging/arch/check-namcap.sh (using
# local makepkg/namcap on an Arch host, or the totaldrop-build-arch container
# built by packaging/build.sh arch). Pass --no-srcinfo to write only the
# PKGBUILD files without running makepkg or namcap (used by unit tests).
set -eu

here=$(cd "$(dirname "$0")" && pwd)
check_namcap=$here/check-namcap.sh
default_pkgbuild=$here/PKGBUILD

usage() {
  cat >&2 <<EOF
Usage: $0 --tag <linux-vX.Y.Z[-pre]> --source-sha256 <64-hex> --out <dir> \\
         [--sha256sums <SHA256SUMS> | --bin-sha256 <64-hex>] \\
         [--pkgbuild <path>] [--docker | --no-srcinfo] \\
         [--verify-bin-pkg <totaldrop-*.pkg.tar.zst>]
EOF
  exit 2
}

die() {
  echo "prepare-aur.sh: $1" >&2
  exit 1
}

tag=
source_sha256=
bin_sha256=
sha256sums_file=
out_dir=
pkgbuild=$default_pkgbuild
use_docker=0
no_srcinfo=0
verify_bin_pkg=

while [ $# -gt 0 ]; do
  case $1 in
  --tag)
    [ $# -ge 2 ] || usage
    tag=$2; shift 2 ;;
  --source-sha256)
    [ $# -ge 2 ] || usage
    source_sha256=$2; shift 2 ;;
  --bin-sha256)
    [ $# -ge 2 ] || usage
    bin_sha256=$2; shift 2 ;;
  --sha256sums)
    [ $# -ge 2 ] || usage
    sha256sums_file=$2; shift 2 ;;
  --out)
    [ $# -ge 2 ] || usage
    out_dir=$2; shift 2 ;;
  --pkgbuild)
    [ $# -ge 2 ] || usage
    pkgbuild=$2; shift 2 ;;
  --docker)
    use_docker=1; shift ;;
  --no-srcinfo)
    no_srcinfo=1; shift ;;
  --verify-bin-pkg)
    [ $# -ge 2 ] || usage
    verify_bin_pkg=$2; shift 2 ;;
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

if [ -n "$bin_sha256" ] && [ -n "$sha256sums_file" ]; then
  die "--bin-sha256 and --sha256sums are mutually exclusive"
fi
if [ "$use_docker" -eq 1 ] && [ "$no_srcinfo" -eq 1 ]; then
  die "--docker and --no-srcinfo are mutually exclusive"
fi
if [ -n "$verify_bin_pkg" ]; then
  [ "$no_srcinfo" -eq 0 ] || die "--verify-bin-pkg cannot be combined with --no-srcinfo"
  [ -n "$bin_sha256" ] || [ -n "$sha256sums_file" ] || \
    die "--verify-bin-pkg requires --bin-sha256 or --sha256sums"
  [ -f "$verify_bin_pkg" ] || die "binary package not found: $verify_bin_pkg"
fi

# Strict single-line validation (rejects embedded newlines and shell chars).
validate_single_line() {
  val=$1 label=$2
  case $val in
  *'
'*) die "invalid $label: must be a single line" ;;
  esac
}

validate_sha256() {
  val=$1 label=$2
  validate_single_line "$val" "$label"
  if [ "$val" = SKIP ] || [ "$val" = skip ]; then
    die "invalid $label: AUR forbids 'SKIP' for release archives"
  fi
  if ! printf '%s\n' "$val" | grep -Eq '^[0-9a-f]{64}$'; then
    die "invalid $label: expected 64 lowercase hex characters"
  fi
}

validate_single_line "$tag" "--tag"
case $tag in
linux-v*) ver=${tag#linux-v} ;;
*) die "invalid --tag: must start with 'linux-v'" ;;
esac
semver_re='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z][0-9A-Za-z]*))*)?$'
if ! printf '%s\n' "$ver" | grep -Eq "$semver_re"; then
  die "invalid version in --tag: expected linux-vX.Y.Z[-pre]"
fi

validate_sha256 "$source_sha256" "--source-sha256"
if [ -n "$bin_sha256" ]; then
  validate_sha256 "$bin_sha256" "--bin-sha256"
fi

# Extract single-line assignments and verify _ver matches --tag.
pb_ver=$(awk '/^_ver=/{ n++; v = substr($0, 6) } END { if (n != 1) exit 1; print v }' "$pkgbuild") || \
  die "$pkgbuild: expected exactly one _ver= line"
[ "$pb_ver" = "$ver" ] || \
  die "version mismatch: --tag says '$ver', $pkgbuild says '_ver=$pb_ver'"

pkgrel=$(awk '/^pkgrel=[1-9][0-9]*$/{ n++; v = substr($0, 8) } END { if (n != 1) exit 1; print v }' "$pkgbuild") || \
  die "$pkgbuild: expected exactly one integer pkgrel= line"

maintainer=$(awk '/^# Maintainer: /{ print; found = 1; exit } END { if (!found) exit 1 }' "$pkgbuild") || \
  die "$pkgbuild: missing '# Maintainer: ' header"

pkgdesc_line=$(awk '/^pkgdesc=/{ n++; line = $0 } END { if (n != 1) exit 1; print line }' "$pkgbuild") || \
  die "$pkgbuild: expected exactly one pkgdesc= line"

url_line=$(awk '/^url=/{ n++; line = $0 } END { if (n != 1) exit 1; print line }' "$pkgbuild") || \
  die "$pkgbuild: expected exactly one url= line"

# Extract a bash array assignment (single- or multi-line), respecting single
# and double quotes so ')' inside a quoted string does not end the array early.
extract_array() {
  file=$1 name=$2
  awk -v name="$name" '
    function scan(s,   i, ch) {
      for (i = 1; i <= length(s); i++) {
        ch = substr(s, i, 1)
        if (in_sq) {
          if (ch == "\047") in_sq = 0
        } else if (in_dq) {
          if (ch == "\\" && i < length(s)) { i++; continue }
          if (ch == "\"") in_dq = 0
        } else {
          if (ch == "\047") in_sq = 1
          else if (ch == "\"") in_dq = 1
          else if (ch == "#") break
          else if (ch == "(") depth++
          else if (ch == ")") {
            depth--
            if (depth == 0) return 1
          }
        }
      }
      return 0
    }
    !active && index($0, name "=(") == 1 {
      count++
      active = 1; depth = 0; in_sq = 0; in_dq = 0
      print
      if (scan(substr($0, length(name) + 2))) active = 0
      next
    }
    active {
      print
      if (scan($0)) active = 0
    }
    END {
      if (count != 1 || active) exit 1
    }
  ' "$file"
}

license_block=$(extract_array "$pkgbuild" license) || die "$pkgbuild: expected exactly one license=(...) array"
depends_block=$(extract_array "$pkgbuild" depends) || die "$pkgbuild: expected exactly one depends=(...) array"
optdepends_block=$(extract_array "$pkgbuild" optdepends) || die "$pkgbuild: expected exactly one optdepends=(...) array"

pkgver=$(printf '%s' "$ver" | LC_ALL=C tr '-' '_')
upstream_rel=$pkgrel
want_bin=0
bin_arches=
bin_sha_x86_64=
bin_sha_aarch64=
bin_sha_armv7h=
bin_sha_riscv64=

if [ -n "$bin_sha256" ]; then
  want_bin=1
  bin_arches="x86_64"
  bin_sha_x86_64=$bin_sha256
elif [ -n "$sha256sums_file" ]; then
  [ -f "$sha256sums_file" ] || die "SHA256SUMS file not found: $sha256sums_file"
  want_bin=1
  prefix="totaldrop-${pkgver}-"
  parsed=$(awk -v prefix="$prefix" '
    BEGIN {
      valid["x86_64"] = 1; valid["aarch64"] = 1
      valid["armv7h"] = 1; valid["riscv64"] = 1
      order[1] = "x86_64"; order[2] = "aarch64"
      order[3] = "armv7h"; order[4] = "riscv64"
    }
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
      plen = length(prefix); nlen = length(name)
      ext = ".pkg.tar.zst"
      elen = length(ext)
      if (nlen > plen + elen && substr(name, 1, plen) == prefix && substr(name, nlen - elen + 1) == ext) {
        mid = substr(name, plen + 1, nlen - plen - elen)
        dash = index(mid, "-")
        if (dash > 1) {
          rel = substr(mid, 1, dash - 1)
          arch = substr(mid, dash + 1)
          if (rel ~ /^[1-9][0-9]*$/ && valid[arch]) {
            if (arch_seen[arch]++) {
              print "ERROR: multiple " arch " Arch packages found in SHA256SUMS" > "/dev/stderr"
              exit 1
            }
            if (common_rel == "") {
              common_rel = rel
            } else if (rel != common_rel) {
              print "ERROR: mismatched Arch pkgrel in SHA256SUMS (" common_rel " vs " rel " for " arch ")" > "/dev/stderr"
              exit 1
            }
            arch_sum[arch] = sum
          }
        }
      }
    }
    END {
      if (!arch_seen["x86_64"]) {
        print "ERROR: no x86_64 Arch package found in SHA256SUMS for " prefix "<pkgrel>-x86_64.pkg.tar.zst" > "/dev/stderr"
        exit 1
      }
      print "REL " common_rel
      for (i = 1; i <= 4; i++) {
        a = order[i]
        if (arch_seen[a]) {
          print "ARCH " a " " arch_sum[a]
        }
      }
    }
  ' "$sha256sums_file") || die "failed to parse $sha256sums_file"

  while IFS=' ' read -r kind f1 f2; do
    case $kind in
    REL)
      upstream_rel=$f1 ;;
    ARCH)
      validate_sha256 "$f2" "SHA256SUMS $f1 Arch package checksum"
      bin_arches="${bin_arches:+$bin_arches }$f1"
      case $f1 in
      x86_64)  bin_sha_x86_64=$f2 ;;
      aarch64) bin_sha_aarch64=$f2 ;;
      armv7h)  bin_sha_armv7h=$f2 ;;
      riscv64) bin_sha_riscv64=$f2 ;;
      esac ;;
    esac
  done <<EOF
$parsed
EOF
  bin_sha256=$bin_sha_x86_64
fi

mkdir -p "$out_dir/totaldrop"
src_out="$out_dir/totaldrop/PKGBUILD"

# Stamp real source tarball SHA-256 into totaldrop/PKGBUILD.
awk -v sum="$source_sha256" '
  /^sha256sums=\(\047SKIP\047\)$/ {
    n++
    print "sha256sums=(\047" sum "\047)"
    next
  }
  { print }
  END { if (n != 1) exit 1 }
' "$pkgbuild" > "$src_out" || die "$pkgbuild: expected exactly one sha256sums=('SKIP') line"

if grep -Eq "^sha256sums=.*SKIP" "$src_out"; then
  die "generated $src_out still contains SKIP"
fi

if [ "$want_bin" -eq 1 ]; then
  mkdir -p "$out_dir/totaldrop-bin"
  bin_out="$out_dir/totaldrop-bin/PKGBUILD"

  arch_list=
  for a in $bin_arches; do
    arch_list="${arch_list:+$arch_list }'$a'"
  done

  {
    printf '%s\n' "$maintainer"
    cat <<EOF
#
# Prebuilt Arch Linux package for TotalDrop (the Qt 6 desktop app and the CLI),
# unpacked from the CI-built package in the GitHub release (ADR 0015).

pkgname=totaldrop-bin
_ver=$ver
pkgver=\${_ver//-/_}
pkgrel=$pkgrel
_upstream_rel=$upstream_rel
$pkgdesc_line
arch=($arch_list)
$url_line
$license_block
$depends_block
$optdepends_block
provides=('totaldrop')
conflicts=('totaldrop')
options=('!strip' '!debug')
EOF
    for a in $bin_arches; do
      if [ "$a" = x86_64 ]; then
        printf 'source_x86_64=("https://github.com/totaldrop-app/totaldrop/releases/download/linux-v$_ver/totaldrop-$pkgver-$_upstream_rel-${arch[0]}.pkg.tar.zst")\n'
      else
        printf 'source_%s=("https://github.com/totaldrop-app/totaldrop/releases/download/linux-v$_ver/totaldrop-$pkgver-$_upstream_rel-%s.pkg.tar.zst")\n' "$a" "$a"
      fi
    done
    printf 'noextract=("totaldrop-$pkgver-$_upstream_rel-$CARCH.pkg.tar.zst")\n'
    for a in $bin_arches; do
      case $a in
      x86_64)  s=$bin_sha_x86_64 ;;
      aarch64) s=$bin_sha_aarch64 ;;
      armv7h)  s=$bin_sha_armv7h ;;
      riscv64) s=$bin_sha_riscv64 ;;
      esac
      printf "sha256sums_%s=('%s')\n" "$a" "$s"
    done
    cat <<'EOF'

package() {
  bsdtar --no-same-owner --exclude='.BUILDINFO' --exclude='.INSTALL' --exclude='.MTREE' --exclude='.PKGINFO' \
    -xf "$srcdir/totaldrop-$pkgver-$_upstream_rel-$CARCH.pkg.tar.zst" -C "$pkgdir"
  mv "$pkgdir/usr/share/licenses/totaldrop" "$pkgdir/usr/share/licenses/$pkgname"
}
EOF
  } > "$bin_out"
fi

if [ "$no_srcinfo" -eq 1 ]; then
  echo "staged PKGBUILD(s) in $out_dir (skipped .SRCINFO and namcap)"
  exit 0
fi

# Decide whether to run makepkg/namcap locally or inside totaldrop-build-arch.
run_mode=docker
if [ "$use_docker" -eq 0 ] && [ "$(id -u)" -ne 0 ] && \
  command -v makepkg >/dev/null 2>&1 && command -v namcap >/dev/null 2>&1; then
  run_mode=local
fi

if [ "$run_mode" = docker ]; then
  if ! docker image inspect totaldrop-build-arch >/dev/null 2>&1; then
    die "Docker image 'totaldrop-build-arch' not found; build it first with: docker build -t totaldrop-build-arch -f packaging/containers/arch.Dockerfile packaging/containers"
  fi
fi

generate_srcinfo() {
  pkgdir_host=$1
  abs_dir=$(realpath "$pkgdir_host")
  if [ "$run_mode" = local ]; then
    (cd "$abs_dir" && CARCH=x86_64 makepkg --printsrcinfo) > "$abs_dir/.SRCINFO"
    "$check_namcap" --local "$abs_dir/PKGBUILD"
  else
    # Run makepkg as unprivileged builder on a temporary copy inside the
    # container so the host directory stays owned by the caller.
    docker run --rm --pull=never \
      --mount "type=bind,src=$abs_dir,dst=/in,readonly" \
      totaldrop-build-arch sh -ec '
        mkdir -p /tmp/aur
        cp /in/PKGBUILD /tmp/aur/PKGBUILD
        chown -R builder /tmp/aur
        su - builder -c "cd /tmp/aur && CARCH=x86_64 makepkg --printsrcinfo"
      ' > "$abs_dir/.SRCINFO"
    "$check_namcap" "$abs_dir/PKGBUILD"
  fi
}

verify_srcinfo() {
  file=$1 want_base=$2 want_key=$3 want_sum=$4 want_src_key=${5:-} want_src_suffix=${6:-}
  [ -s "$file" ] || die "empty .SRCINFO: $file"
  grep -qxF "pkgbase = $want_base" "$file" || die "$file: missing 'pkgbase = $want_base'"
  grep -qxF "	pkgver = $pkgver" "$file" || die "$file: missing 'pkgver = $pkgver'"
  grep -qxF "	$want_key = $want_sum" "$file" || die "$file: missing expected $want_key '$want_sum'"
  if [ -n "$want_src_key" ]; then
    src_line=$(grep -F -- "	$want_src_key = " "$file" | head -n 1 || true)
    [ -n "$src_line" ] || die "$file: missing expected $want_src_key"
    case $src_line in
    *"$want_src_suffix") ;;
    *) die "$file: $want_src_key missing expected suffix '$want_src_suffix'" ;;
    esac
  fi
  if grep -qE 'sha256sums.* = SKIP$' "$file"; then
    die "$file: contains forbidden SKIP checksum"
  fi
}

generate_srcinfo "$out_dir/totaldrop"
verify_srcinfo "$out_dir/totaldrop/.SRCINFO" totaldrop sha256sums "$source_sha256"

if [ "$want_bin" -eq 1 ]; then
  generate_srcinfo "$out_dir/totaldrop-bin"
  for a in $bin_arches; do
    case $a in
    x86_64)  s=$bin_sha_x86_64 ;;
    aarch64) s=$bin_sha_aarch64 ;;
    armv7h)  s=$bin_sha_armv7h ;;
    riscv64) s=$bin_sha_riscv64 ;;
    esac
    verify_srcinfo "$out_dir/totaldrop-bin/.SRCINFO" totaldrop-bin \
      "sha256sums_$a" "$s" "source_$a" "-${a}.pkg.tar.zst"
  done
fi

if [ -n "$verify_bin_pkg" ]; then
  abs_pkg=$(realpath "$verify_bin_pkg")
  abs_bin_dir=$(realpath "$out_dir/totaldrop-bin")
  expected_name="totaldrop-${pkgver}-${upstream_rel}-x86_64.pkg.tar.zst"
  tmp_verify=$(mktemp -d)
  trap 'rm -rf "$tmp_verify"' EXIT
  if [ "$run_mode" = local ]; then
    cp "$abs_bin_dir/PKGBUILD" "$tmp_verify/PKGBUILD"
    cp "$abs_pkg" "$tmp_verify/$expected_name"
    (cd "$tmp_verify" && makepkg -df --noconfirm >/dev/null)
    "$check_namcap" --local "$tmp_verify"/totaldrop-bin-*.pkg.tar.zst
  else
    # Build totaldrop-bin in a temporary container directory and copy the
    # resulting package back out to lint with check-namcap.sh.
    # shellcheck disable=SC2016
    docker run --rm --pull=never \
      --mount "type=bind,src=$abs_bin_dir,dst=/in,readonly" \
      --mount "type=bind,src=$abs_pkg,dst=/pkg/$expected_name,readonly" \
      --mount "type=bind,src=$tmp_verify,dst=/out" \
      totaldrop-build-arch sh -ec '
        mkdir -p /tmp/binbuild
        cp /in/PKGBUILD /tmp/binbuild/PKGBUILD
        cp "/pkg/$1" "/tmp/binbuild/$1"
        chown -R builder /tmp/binbuild
        su - builder -c "cd /tmp/binbuild && makepkg -df --noconfirm"
        cp /tmp/binbuild/totaldrop-bin-*.pkg.tar.zst /out/
        chown -R "$2:$3" /out
      ' sh "$expected_name" "$(id -u)" "$(id -g)" >/dev/null
    "$check_namcap" "$tmp_verify"/totaldrop-bin-*.pkg.tar.zst
    "$here/../check-package-contents.sh" "$tmp_verify"/totaldrop-bin-*.pkg.tar.zst
  fi
  echo "verified totaldrop-bin package build against $verify_bin_pkg"
fi

echo "staged AUR package(s) in $out_dir"

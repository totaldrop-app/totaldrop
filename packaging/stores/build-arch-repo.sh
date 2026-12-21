#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build a deterministic, GPG-signable multi-arch Arch Linux pacman repository
# from CI-built .pkg.tar.zst packages (ADR 0003 & ADR 0015 Option 3:
# pkg.totaldrop.app/arch/$arch/, #789, #810).
#
#   packaging/stores/build-arch-repo.sh \
#     --pkgs <dir-with-pkg-tar-zst-files> \
#     --out <repo-dir> \
#     [--repo-name totaldrop] \
#     [--base-url https://pkg.totaldrop.app/arch] \
#     [--sha256sums <SHA256SUMS>] \
#     [--gpg-key <40-hex-fpr>[!] | --unsigned] \
#     [--no-repo-add]
#
# Signing behavior (fail-closed):
#   - With --gpg-key <fpr>: detached-signs every staged .pkg.tar.zst (.sig,
#     unarmored binary, SHA-256) BEFORE running `repo-add -p` (unsigned),
#     deterministically repacks <repo>.db.tar.gz and <repo>.files.tar.gz under
#     SOURCE_DATE_EPOCH using GNU tar + `gzip -9 -n`, materializes symlinked
#     <repo>.db / <repo>.files as regular files for static HTTP/R2/S3 hosting,
#     detached-signs the repacked databases directly with explicit
#     `gpg --batch --yes --no-armor --digest-algo SHA256`, exports
#     `totaldrop-arch.asc` with `--export-options export-minimal`, and emits
#     `SigLevel = Required DatabaseRequired TrustedOnly`. Cannot be combined
#     with `--no-repo-add`.
#   - With --unsigned: stages an unsigned dry-run/test repository (removes any
#     stale `totaldrop-arch.asc` and annotates `totaldrop-pacman.conf`).
set -eu
export LC_ALL=C

usage() {
  cat >&2 <<EOF
Usage: $0 --pkgs <dir> --out <dir> [--repo-name <name>] \\
         [--base-url <https-url>] [--sha256sums <file>] \\
         [--gpg-key <40-hex-fpr>[!] | --unsigned] [--no-repo-add]
EOF
  exit 2
}

sanitize_err() {
  printf '%s' "$1" | LC_ALL=C tr -cd ' -~'
}

die() {
  printf 'build-arch-repo.sh: %s\n' "$(sanitize_err "$1")" >&2
  exit 1
}

strip_trailing_slashes() {
  p=$1
  while :; do
    case $p in
    /|"" ) break ;;
    */) p=${p%/} ;;
    *) break ;;
    esac
  done
  [ -n "$p" ] || p=/
  printf '%s' "$p"
}

canonicalize_path() {
  target=$1
  case $target in
  /*) cur=$target ;;
  *) cur="$(pwd -P)/$target" ;;
  esac
  cur=$(strip_trailing_slashes "$cur")
  suffix=
  while [ ! -d "$cur" ]; do
    base=${cur##*/}
    parent=${cur%/*}
    [ -n "$parent" ] || parent=/
    [ "$parent" = "$cur" ] && break
    suffix="/$base$suffix"
    cur=$parent
  done
  real_parent=$(cd -- "$cur" && pwd -P)
  if [ "$real_parent" = "/" ]; then
    printf '%s' "${suffix:-/}"
  else
    printf '%s' "$real_parent$suffix"
  fi
}

pkgs_dir=
out_dir=
repo_name=totaldrop
base_url=https://pkg.totaldrop.app/arch
sha256sums_file=
gpg_key=
unsigned=0
no_repo_add=0

while [ $# -gt 0 ]; do
  case $1 in
  --pkgs)
    [ $# -ge 2 ] || usage
    pkgs_dir=$2; shift 2 ;;
  --out)
    [ $# -ge 2 ] || usage
    out_dir=$2; shift 2 ;;
  --repo-name)
    [ $# -ge 2 ] || usage
    repo_name=$2; shift 2 ;;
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
  --no-repo-add)
    no_repo_add=1; shift ;;
  -h|--help)
    usage ;;
  *)
    die "unknown option: $1" ;;
  esac
done

[ -n "$pkgs_dir" ] || die "--pkgs is required"
[ -n "$out_dir" ] || die "--out is required"
[ -d "$pkgs_dir" ] || die "--pkgs directory not found: $pkgs_dir"

if [ -n "$gpg_key" ] && [ "$unsigned" -eq 1 ]; then
  die "--gpg-key and --unsigned are mutually exclusive"
fi
if [ -z "$gpg_key" ] && [ "$unsigned" -eq 0 ]; then
  die "specify either --gpg-key <40-hex-fpr> or --unsigned"
fi
if [ -n "$gpg_key" ] && [ "$no_repo_add" -eq 1 ]; then
  die "--gpg-key cannot be combined with --no-repo-add"
fi

# Strict POSIX case token validation: requires leading ASCII alphanumeric
# (rejecting leading '-', '_', '.', newlines, control chars, '/') and rejects
# reserved pacman.conf section names (`options`, `local`).
case $repo_name in
""|[!A-Za-z0-9]*|*[!A-Za-z0-9._-]*)
  die "invalid --repo-name: must match ^[A-Za-z0-9][A-Za-z0-9._-]*$" ;;
options|local)
  die "invalid --repo-name: '$repo_name' is a reserved pacman section name" ;;
esac

# Guard leading-dash directory arguments and strip repeated trailing slashes.
case $pkgs_dir in -*) pkgs_dir="./$pkgs_dir" ;; esac
case $out_dir in -*) out_dir="./$out_dir" ;; esac
pkgs_dir=$(strip_trailing_slashes "$pkgs_dir")
out_dir=$(strip_trailing_slashes "$out_dir")

# Canonicalize paths before touching $out_dir so `--out /` (or `///`) and
# overlapping `--pkgs`/`--out/<arch>` (including via symlinks) fail closed
# without deleting input packages.
pkgs_real=$(cd -- "$pkgs_dir" && pwd -P)
out_real=$(canonicalize_path "$out_dir")
case $out_real in
/|*'/..'|*'/..'/*)
  die "refusing unsafe --out path: $out_dir" ;;
esac
if [ "$pkgs_real" = "$out_real" ]; then
  die "--pkgs ($pkgs_real) must not equal --out ($out_real)"
fi
for check_arch in x86_64 aarch64 armv7h riscv64; do
  case $pkgs_real in
  "$out_real/$check_arch"|"$out_real/$check_arch"/*)
    die "--pkgs ($pkgs_real) overlaps --out/$check_arch ($out_real/$check_arch); refusing to overwrite input packages" ;;
  esac
done

# Strict single-line HTTPS URL validation (no CR/LF, whitespace, or control chars).
case $base_url in
https://?*) ;;
*) die "--base-url must use https://" ;;
esac
case $base_url in
https:///*|*[!A-Za-z0-9._~:/-]*)
  die "invalid --base-url: unsafe or control character not allowed" ;;
esac
base_url=$(strip_trailing_slashes "$base_url")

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

if [ "$no_repo_add" -eq 0 ]; then
  command -v repo-add >/dev/null 2>&1 || \
    die "repo-add is required (run on Arch Linux or inside totaldrop-build-arch, or pass --no-repo-add for staging-only mode)"
  command -v bsdtar >/dev/null 2>&1 || \
    die "bsdtar (libarchive) is required when repo-add is enabled to verify .PKGINFO metadata"
  command -v tar >/dev/null 2>&1 && tar --version 2>/dev/null | grep -qi 'GNU tar' || \
    die "GNU tar is required when repo-add is enabled for deterministic .db/.files repacking"
  command -v gzip >/dev/null 2>&1 || \
    die "gzip is required when repo-add is enabled for deterministic .db/.files repacking"
fi
if [ -n "$sha256sums_file" ]; then
  command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required when --sha256sums is set"
  case $sha256sums_file in -*) sha256sums_file="./$sha256sums_file" ;; esac
  [ -f "$sha256sums_file" ] && [ ! -L "$sha256sums_file" ] || \
    die "--sha256sums file not found or not a regular file: $sha256sums_file"
fi
if [ -n "$gpg_key" ]; then
  command -v gpg >/dev/null 2>&1 || die "gpg is required when --gpg-key is set"
fi

tmp=
stage_dir=
out_created=0
cleanup() {
  [ -n "$tmp" ] && rm -rf -- "$tmp"
  [ -n "$stage_dir" ] && rm -rf -- "$stage_dir"
  if [ "$out_created" -eq 1 ]; then
    rmdir -- "$out_dir" 2>/dev/null || true
  fi
}
trap 'cleanup' EXIT
trap 'cleanup; trap - INT; kill -INT $$' INT
trap 'cleanup; trap - TERM; kill -TERM $$' TERM
trap 'cleanup; trap - HUP; kill -HUP $$' HUP

tmp=$(mktemp -d)
: > "$tmp/seen-pkgs"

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

# Stage and validate all candidate .pkg.tar.zst entries in a single pass inside
# $tmp/staged using C-locale shell globbing (never newline-delimited find/read,
# which embedded newlines could split). Verify SHA-256 on the staged copy BEFORE
# parsing .PKGINFO with bsdtar, and defer creating $out_dir/.stage.XXXXXX until
# every package passes validation so failures leave $out_dir completely untouched.
found=0
arches=
for pkg_path in "$pkgs_dir"/*.pkg.tar.zst "$pkgs_dir"/.*.pkg.tar.zst; do
  [ -e "$pkg_path" ] || [ -L "$pkg_path" ] || continue
  found=1
  base=${pkg_path##*/}
  case $base in
  ""|.*|-*|*[!A-Za-z0-9._+~-]*) die "unsafe .pkg.tar.zst filename: $base" ;;
  esac
  if [ -L "$pkg_path" ] || [ ! -f "$pkg_path" ]; then
    die "refusing symlinked or non-regular package file: $base"
  fi
  case $base in
  ?*-?*-?*-?*.pkg.tar.zst) ;;
  *) die "malformed Arch package filename (expected <name>-<ver>-<rel>-<arch>.pkg.tar.zst): $base" ;;
  esac
  stem=${base%.pkg.tar.zst}
  arch=${stem##*-}
  case $arch in
  x86_64|aarch64|armv7h|riscv64) ;;
  *) die "unsupported Arch architecture '$arch' in $base" ;;
  esac
  name_ver_rel=${stem%-*}
  pkgrel_part=${name_ver_rel##*-}
  name_ver=${name_ver_rel%-*}
  pkgver_part=${name_ver##*-}
  pkgname_part=${name_ver%-*}
  case $pkgname_part in
  ""|[!A-Za-z0-9]*|*[!A-Za-z0-9@._+-]*)
    die "malformed Arch package filename (invalid pkgname): $base" ;;
  esac
  case $pkgver_part in
  ""|[!A-Za-z0-9]*|*[!A-Za-z0-9._+~]*)
    die "malformed Arch package filename (invalid pkgver): $base" ;;
  esac
  case $pkgrel_part in
  ""|[!0-9]*|*[!0-9.]*)
    die "malformed Arch package filename (invalid pkgrel): $base" ;;
  esac

  mkdir -p -- "$tmp/staged/$arch"
  staged="$tmp/staged/$arch/$base"
  cp -P -- "$pkg_path" "$staged"
  [ -f "$staged" ] && [ ! -L "$staged" ] || \
    die "refusing symlinked or non-regular package file: $base"
  verify_pkg_sha256 "$staged" "$base"

  if [ "$no_repo_add" -eq 0 ]; then
    # Use -q (stop at first .PKGINFO member) to match repo-add's bsdtar -xOqf,
    # and parse only the already-staged, SHA-256-verified copy.
    bsdtar -xOqf "$staged" .PKGINFO > "$tmp/pkginfo" 2>/dev/null || \
      die "failed to extract .PKGINFO from $base"
    arch_lines=$(grep -Ec '^arch[[:space:]]*=' "$tmp/pkginfo" || true)
    pkg_arch=$(sed -n 's/^arch = //p' "$tmp/pkginfo")
    [ "$arch_lines" = "1" ] && [ "$pkg_arch" = "$arch" ] || \
      die ".PKGINFO architecture '$pkg_arch' does not match filename architecture '$arch' for $base"
    name_lines=$(grep -Ec '^pkgname[[:space:]]*=' "$tmp/pkginfo" || true)
    pkg_name=$(sed -n 's/^pkgname = //p' "$tmp/pkginfo")
    ver_lines=$(grep -Ec '^pkgver[[:space:]]*=' "$tmp/pkginfo" || true)
    pkg_ver=$(sed -n 's/^pkgver = //p' "$tmp/pkginfo")
    [ "$name_lines" = "1" ] && [ "$ver_lines" = "1" ] && \
      [ "${pkg_name}-${pkg_ver}-${pkg_arch}.pkg.tar.zst" = "$base" ] || \
      die ".PKGINFO pkgname/pkgver ('${pkg_name}-${pkg_ver}') does not match filename $base"
    seen_key="${arch}:${pkg_name}"
  else
    seen_key="${arch}:${pkgname_part}"
  fi

  # Refuse multiple versions of the same pkgname in one architecture so C-locale
  # ASCII glob ordering (e.g. 1.0.0-1 before 1.0.0_beta.1-1) can never produce
  # a silent signed downgrade in repo-add.
  if grep -qxF -- "$seen_key" "$tmp/seen-pkgs"; then
    die "duplicate package '${seen_key#*:}' for architecture '$arch' in $pkgs_dir"
  fi
  printf '%s\n' "$seen_key" >> "$tmp/seen-pkgs"
  touch -d "@$SOURCE_DATE_EPOCH" -- "$staged"
  case " $arches " in
  *" $arch "*) ;;
  *) arches="${arches:+$arches }$arch" ;;
  esac
done
[ "$found" -eq 1 ] || die "no .pkg.tar.zst files found in $pkgs_dir"

arches=$(printf '%s\n' $arches | sort | tr '\n' ' ' | sed 's/ $//')
[ -n "$arches" ] || die "no packages staged from $pkgs_dir"

# Stage all outputs inside $out_dir/.stage.XXXXXX (same filesystem for mv) so
# any signing, repo-add, or repacking error leaves pre-existing $out_dir intact.
if [ ! -d "$out_dir" ]; then
  mkdir -p -- "$out_dir"
  out_created=1
fi
stage_dir=$(mktemp -d "$out_dir/.stage.XXXXXX")
for arch in $arches; do
  mkdir -p -- "$stage_dir/$arch"
  cp -P -- "$tmp/staged/$arch/"*.pkg.tar.zst "$stage_dir/$arch/"
  touch -d "@$SOURCE_DATE_EPOCH" -- "$stage_dir/$arch/"*.pkg.tar.zst
done

materialize_symlink() {
  link=$1
  if [ -L "$link" ]; then
    target=$(readlink -- "$link")
    case $target in
    ""|*/*|.*|-*) die "unsafe symlink target for $link: $target" ;;
    esac
    dir=$(dirname -- "$link")
    # Refuse chained symlinks or non-regular targets (never follow via cp -L).
    [ -f "$dir/$target" ] && [ ! -L "$dir/$target" ] || \
      die "symlink target is not a regular file for $link: $target"
    tmp_copy="$tmp/mat-$(basename -- "$link")"
    cp -P -- "$dir/$target" "$tmp_copy"
    rm -f -- "$link"
    mv -- "$tmp_copy" "$link"
    touch -d "@$SOURCE_DATE_EPOCH" -- "$link"
  fi
}

repack_tar_gz() {
  archive=$1
  repack_dir="$tmp/repack"
  rm -rf -- "$repack_dir"
  mkdir -p -- "$repack_dir"
  # Read via stdin so paths containing ':' never trigger GNU tar remote syntax.
  tar -xzf - -C "$repack_dir" < "$archive" || die "failed to extract $archive for deterministic repacking"
  # Pack explicit top-level entries (never '.', whose './' prefix breaks libalpm).
  (
    cd -- "$repack_dir"
    set --
    for entry in *; do
      [ -e "$entry" ] || [ -L "$entry" ] || continue
      set -- "$@" "$entry"
    done
    [ $# -gt 0 ] || exit 1
    tar --sort=name --mtime="@$SOURCE_DATE_EPOCH" \
      --owner=0 --group=0 --numeric-owner --mode=u+rwX,go=rX \
      -cf - -- "$@" | gzip -9 -n
  ) > "$tmp/repacked.tar.gz" || die "failed to deterministically repack $archive"
  rm -f -- "$archive"
  mv -- "$tmp/repacked.tar.gz" "$archive"
  touch -d "@$SOURCE_DATE_EPOCH" -- "$archive"
  rm -rf -- "$repack_dir"
}

for arch in $arches; do
  arch_dir="$stage_dir/$arch"
  if [ -n "$gpg_key" ]; then
    # Detached-sign (unarmored binary, SHA-256) every staged package BEFORE
    # repo-add (embeds %PGPSIG% on legacy pacman 6.0 and provides the sidecar
    # .sig required by pacman 6.1+ / 7+).
    for pkg in "$arch_dir"/*.pkg.tar.zst; do
      [ -e "$pkg" ] || [ -L "$pkg" ] || continue
      [ -f "$pkg" ] && [ ! -L "$pkg" ] || die "expected regular staged package: $pkg"
      gpg --batch --yes --no-armor --digest-algo SHA256 --local-user "$gpg_key" \
        --detach-sign --output "${pkg}.sig" -- "$pkg"
      touch -d "@$SOURCE_DATE_EPOCH" -- "${pkg}.sig"
    done
  fi
  if [ "$no_repo_add" -eq 0 ]; then
    db_file="$arch_dir/${repo_name}.db.tar.gz"
    # Run repo-add unsigned with -p (--prevent-downgrade) as defense in depth;
    # we deterministically repack and sign the databases directly below so
    # --batch --yes --no-armor --digest-algo SHA256 are never dropped.
    repo-add -p "$db_file" "$arch_dir"/*.pkg.tar.zst >/dev/null
    # Remove .old backup files created by repo-add if any.
    rm -f -- "$arch_dir"/*.old "$arch_dir"/*.old.sig
    # Repack both sync archives deterministically BEFORE materializing symlinks
    # and BEFORE signing so .db/.db.tar.gz and .files/.files.tar.gz are byte-identical.
    for f in \
      "$arch_dir/${repo_name}.db.tar.gz" \
      "$arch_dir/${repo_name}.files.tar.gz"; do
      [ -f "$f" ] && [ ! -L "$f" ] || die "expected regular repository archive: $f"
      repack_tar_gz "$f"
    done
    # Materialize symlinks (totaldrop.db, totaldrop.files) as regular files so
    # static HTTP / Cloudflare R2 / S3 mirrors serve them directly.
    for f in \
      "$arch_dir/${repo_name}.db" \
      "$arch_dir/${repo_name}.files"; do
      materialize_symlink "$f"
    done
    for f in \
      "$arch_dir/${repo_name}.db" \
      "$arch_dir/${repo_name}.db.tar.gz" \
      "$arch_dir/${repo_name}.files" \
      "$arch_dir/${repo_name}.files.tar.gz"; do
      [ -f "$f" ] && [ ! -L "$f" ] || die "expected regular repository file: $f"
      touch -d "@$SOURCE_DATE_EPOCH" -- "$f"
    done
    if [ -n "$gpg_key" ]; then
      for base_db in "${repo_name}.db" "${repo_name}.files"; do
        tar_db="$arch_dir/${base_db}.tar.gz"
        gpg --batch --yes --no-armor --digest-algo SHA256 --local-user "$gpg_key" \
          --detach-sign --output "${tar_db}.sig" -- "$tar_db"
        touch -d "@$SOURCE_DATE_EPOCH" -- "${tar_db}.sig"
        cp -P -- "${tar_db}.sig" "$arch_dir/${base_db}.sig"
        touch -d "@$SOURCE_DATE_EPOCH" -- "$arch_dir/${base_db}.sig"
      done
      for f in \
        "$arch_dir/${repo_name}.db.sig" \
        "$arch_dir/${repo_name}.db.tar.gz.sig" \
        "$arch_dir/${repo_name}.files.sig" \
        "$arch_dir/${repo_name}.files.tar.gz.sig"; do
        [ -f "$f" ] && [ ! -L "$f" ] || die "expected regular repository signature file: $f"
        touch -d "@$SOURCE_DATE_EPOCH" -- "$f"
      done
    fi
  fi
done

if [ -n "$gpg_key" ]; then
  gpg --batch --yes --export-options export-minimal --armor --export -- "$gpg_key" \
    > "$stage_dir/totaldrop-arch.asc"
  [ -s "$stage_dir/totaldrop-arch.asc" ] || die "exported empty Arch GPG key for $gpg_key"
  touch -d "@$SOURCE_DATE_EPOCH" -- "$stage_dir/totaldrop-arch.asc"
  conf_notice=""
else
  conf_notice="# NOTE: staged with --unsigned (dry-run/test); sign with --gpg-key before publishing.
"
fi

printf '%s' "$conf_notice" > "$stage_dir/totaldrop-pacman.conf"
cat >> "$stage_dir/totaldrop-pacman.conf" <<EOF
[$repo_name]
SigLevel = Required DatabaseRequired TrustedOnly
Server = $base_url/\$arch
EOF
touch -d "@$SOURCE_DATE_EPOCH" -- "$stage_dir/totaldrop-pacman.conf"

# Commit staged outputs into $out_dir only after all validations and signatures succeeded.
for commit_arch in x86_64 aarch64 armv7h riscv64; do
  rm -rf -- "$out_dir/$commit_arch"
  if [ -d "$stage_dir/$commit_arch" ]; then
    mv -- "$stage_dir/$commit_arch" "$out_dir/$commit_arch"
  fi
done
rm -f -- "$out_dir/totaldrop-arch.asc"
if [ -f "$stage_dir/totaldrop-arch.asc" ]; then
  mv -- "$stage_dir/totaldrop-arch.asc" "$out_dir/totaldrop-arch.asc"
fi
rm -f -- "$out_dir/totaldrop-pacman.conf"
mv -- "$stage_dir/totaldrop-pacman.conf" "$out_dir/totaldrop-pacman.conf"
rmdir -- "$stage_dir"
stage_dir=
out_created=0

echo "built Arch pacman repository in $out_dir (repo=$repo_name, arches=$arches)"

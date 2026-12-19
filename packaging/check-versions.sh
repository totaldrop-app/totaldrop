#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Check that every place naming a version names the same one.
#
# The Linux app: linux/Cargo.toml, the Arch PKGBUILD, the RPM spec, the
# Debian changelog, the Snap recipe, the newest release in the AppStream
# metainfo, and the Nix flake (which reads Cargo.toml directly). RPM, Debian and AppStream
# must write a pre-release with "~" (0.1.0~beta.4), so that it sorts before
# the final release. With a tag (linux-v0.1.0-beta.5), the tag must match
# too, and the command line the packages ship must have a version higher
# than any released one, or the highest with the same code
# (check-cli-version.sh; it needs the full history, which the release
# workflow fetches).
#
# The tools: every pinned Rust version (the Flatpak's and Snap's too, along
# with their archive SHA-256 checksums) equals rust-toolchain.toml, every
# pinned Flutter version is the same, every Node in the workflows and
# @types/node have the same major, the Arch check container and the Flatpak
# build container use the same digest-pinned images as
# packaging/containers/{arch,flatpak}.Dockerfile (which Dependabot updates)
# with the Flatpak image's kde-<version> tag matching the manifest's
# runtime-version, and no workflow runs npm install scripts.
#
# The recipes: every Linux package recipe, the Flatpak, the Snap and the Nix flake
# keep build times out of the Qt resources in the same way, and the
# AppStream metainfo and Snap recipe name the same license as the RPM spec and the
# PKGBUILD.
#
#   packaging/check-versions.sh [linux-vX.Y.Z[-pre]]
set -eu
export LC_ALL=C
root=$(cd "$(dirname "$0")/.." && pwd)
status=0
fail() {
  echo "$1" >&2
  status=1
}
same() {
  [ "$2" = "$3" ] || fail "mismatch: $1 says '$2', expected '$3'"
}

cargo=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/linux/Cargo.toml" | head -1)
[ -n "$cargo" ] || { echo "no version in linux/Cargo.toml" >&2; exit 1; }
tilde=$(printf %s "$cargo" | sed 's/-/~/')
apk_ver=$(printf %s "$cargo" | sed -E 's/-([A-Za-z]+)\.([0-9]+)$/_\1\2/; s/-/_/g')

same packaging/arch/PKGBUILD "$(sed -n 's/^_ver=\(.*\)$/\1/p' "$root/packaging/arch/PKGBUILD" | head -1)" "$cargo"
same "packaging/alpine/APKBUILD (_ver)" "$(sed -n 's/^_ver=\(.*\)$/\1/p' "$root/packaging/alpine/APKBUILD" | head -1)" "$cargo"
same "packaging/alpine/APKBUILD (pkgver)" "$(sed -n 's/^pkgver=\(.*\)$/\1/p' "$root/packaging/alpine/APKBUILD" | head -1)" "$apk_ver"
same "packaging/rpm/totaldrop.spec (Version)" \
  "$(sed -n 's/^Version:[[:space:]]*\(.*\)$/\1/p' "$root/packaging/rpm/totaldrop.spec" | head -1)" "$tilde"
same "packaging/rpm/totaldrop.spec (upstream_version)" \
  "$(sed -n 's/^%global upstream_version[[:space:]]*\(.*\)$/\1/p' "$root/packaging/rpm/totaldrop.spec" | head -1)" "$cargo"
same "packaging/rpm/totaldrop-opensuse.spec (Version)" \
  "$(sed -n 's/^Version:[[:space:]]*\(.*\)$/\1/p' "$root/packaging/rpm/totaldrop-opensuse.spec" | head -1)" "$tilde"
same "packaging/rpm/totaldrop-opensuse.spec (upstream_version)" \
  "$(sed -n 's/^%global upstream_version[[:space:]]*\(.*\)$/\1/p' "$root/packaging/rpm/totaldrop-opensuse.spec" | head -1)" "$cargo"
same packaging/debian/changelog \
  "$(sed -n '1s/^[^(]*(\([^)]*\)).*/\1/p' "$root/packaging/debian/changelog" | sed 's/-[0-9][0-9]*$//')" "$tilde"
same packaging/linux/app.totaldrop.TotalDrop.metainfo.xml \
  "$(sed -n 's/.*<release version="\([^"]*\)".*/\1/p' "$root/packaging/linux/app.totaldrop.TotalDrop.metainfo.xml" | head -1)" "$tilde"
# strip_nix_code FILE: strip Nix # line comments and /* ... */ block
# comments, and mask string literal bodies ("..." -> "", ''...'' -> '''')
# so readFile and hardcoded-version checks only inspect real Nix code.
strip_nix_code() {
  awk -v q="'" '
    BEGIN { st = 0; qq = q q }
    {
      line = $0; n = length(line); out = ""; i = 1
      while (i <= n) {
        if (st == 1) {
          if (substr(line, i, 2) == "*/") {
            st = 0; out = out " "; i += 2
          } else {
            i++
          }
        } else if (st == 2) {
          c = substr(line, i, 1)
          if (c == "\\" && i < n) {
            i += 2
          } else if (c == "\"") {
            st = 0; out = out "\""; i++
          } else {
            i++
          }
        } else if (st == 3) {
          if (substr(line, i, 2) == qq) {
            c3 = substr(line, i + 2, 1)
            if (c3 == q || c3 == "$") {
              i += 3
            } else if (c3 == "\\" && i + 3 <= n) {
              i += 4
            } else {
              st = 0; out = out qq; i += 2
            }
          } else {
            i++
          }
        } else {
          c = substr(line, i, 1)
          c2 = substr(line, i, 2)
          if (c == "#") {
            break
          } else if (c2 == "/*") {
            st = 1; out = out " "; i += 2
          } else if (c2 == qq) {
            st = 3; out = out qq; i += 2
          } else if (c == "\"") {
            st = 2; out = out "\""; i++
          } else {
            out = out c; i++
          }
        }
      }
      print out
    }
  ' "$1"
}
flake=flake.nix
if [ ! -f "$root/$flake" ]; then
  fail "$flake: missing"
else
  flake_code=$(strip_nix_code "$root/$flake" | tr '\n' ' ' | sed 's/[[:space:]][[:space:]]*/ /g')
  for src_toml in ./linux/Cargo.toml ./Cargo.toml ./rust-toolchain.toml; do
    printf '%s\n' "$flake_code" | grep -qF "builtins.readFile $src_toml" ||
      fail "$flake: must read version and toolchain from $src_toml"
  done
  if printf '%s\n' "$flake_code" | grep -Eq '(^|[[:space:];{])(version|desktopVersion|cliVersion)[[:space:]]*=[[:space:]]*("|'\'''\'')'; then
    fail "$flake: version must be read from Cargo.toml, not hardcoded"
  fi
fi

# yaml_top_scalar KEY FILE: read a single top-level YAML scalar (rejecting
# duplicate keys, mismatched quotes, and trailing non-comment text).
yaml_top_scalar() {
  awk -v key="$1" -v q="'" '
    $0 ~ "^" key ":([[:space:]]|$)" {
      count++
      v = $0
      sub("^" key ":[[:space:]]*", "", v)
      c1 = substr(v, 1, 1)
      if (c1 == "\"") {
        out = ""; closed = 0; i = 2; n = length(v)
        while (i <= n) {
          c = substr(v, i, 1)
          if (c == "\\" && i < n) {
            out = out substr(v, i, 2); i += 2
          } else if (c == "\"") {
            closed = 1; i++; break
          } else {
            out = out c; i++
          }
        }
        rest = substr(v, i)
        if (!closed || (rest !~ /^[[:space:]]*$/ && rest !~ /^[[:space:]]+#/)) {
          err = "malformed quoted value"
        } else {
          val = out
        }
      } else if (c1 == q) {
        out = ""; closed = 0; i = 2; n = length(v)
        while (i <= n) {
          if (substr(v, i, 2) == q q) {
            out = out q; i += 2
          } else if (substr(v, i, 1) == q) {
            closed = 1; i++; break
          } else {
            out = out substr(v, i, 1); i++
          }
        }
        rest = substr(v, i)
        if (!closed || (rest !~ /^[[:space:]]*$/ && rest !~ /^[[:space:]]+#/)) {
          err = "malformed quoted value"
        } else {
          val = out
        }
      } else {
        sub(/[[:space:]]+#.*$/, "", v)
        sub(/[[:space:]]+$/, "", v)
        val = v
      }
    }
    END {
      if (count == 0) { print "missing key"; exit 1 }
      if (count > 1) { print "duplicate key"; exit 1 }
      if (err != "") { print err; exit 1 }
      print val
    }
  ' "$2"
}
snap=packaging/snap/snapcraft.yaml
if [ -f "$root/$snap" ]; then
  if snap_ver=$(yaml_top_scalar version "$root/$snap"); then
    same "$snap (version)" "$snap_ver" "$cargo"
  else
    fail "$snap (version): $snap_ver"
  fi
  want_grade=devel
  case "$cargo" in
    *-* | 0.*) want_grade=devel ;;
    [1-9]*) want_grade=stable ;;
  esac
  if snap_grade=$(yaml_top_scalar grade "$root/$snap"); then
    same "$snap (grade)" "$snap_grade" "$want_grade"
  else
    fail "$snap (grade): $snap_grade"
  fi
else
  fail "$snap: missing"
fi
if [ $# -ge 1 ]; then
  same "tag $1" "${1#linux-v}" "$cargo"
  "$root/packaging/check-cli-version.sh" || status=1
fi

rust=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml" | head -1)
[ -n "$rust" ] || fail "no channel in rust-toolchain.toml"
for f in .github/workflows/core.yml .github/workflows/linux.yml packaging/build.sh \
  packaging/cli/build-linux-cli.sh \
  packaging/containers/arch.Dockerfile packaging/containers/arch-cross.Dockerfile \
  packaging/containers/alpine.Dockerfile packaging/containers/alpine-cross.Dockerfile \
  packaging/containers/debian.Dockerfile packaging/containers/debian-cross.Dockerfile \
  packaging/containers/cli-linux.Dockerfile packaging/containers/fedora.Dockerfile \
  packaging/containers/fedora-cross.Dockerfile packaging/containers/opensuse.Dockerfile \
  packaging/containers/opensuse-cross.Dockerfile \
  packaging/containers/appimage.Dockerfile; do
  [ -f "$root/$f" ] || { fail "$f: missing"; continue; }
  # A file on this list with no pin left is a pin that was lost.
  vs=$(grep -oE "(RUSTUP_TOOLCHAIN[=:] *[\"']?|TOTALDROP_RUST=|rust-version: *[\"']?|--default-toolchain |toolchain install )[0-9]+\.[0-9]+\.[0-9]+" "$root/$f" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+$' || true)
  [ -n "$vs" ] || fail "$f: no Rust pin found"
  for v in $vs; do
    same "$f (Rust)" "$v" "$rust"
  done
done

# The Flatpak builds the same Rust from its release archive.
fp_rust=$(grep -oE 'static\.rust-lang\.org/dist/rust-[0-9]+\.[0-9]+\.[0-9]+-' "$root/packaging/flatpak/app.totaldrop.TotalDrop.yml" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | sort -u || true)
[ -n "$fp_rust" ] || fail "packaging/flatpak/app.totaldrop.TotalDrop.yml: no Rust pin found"
for v in $fp_rust; do
  same "packaging/flatpak/app.totaldrop.TotalDrop.yml (Rust)" "$v" "$rust"
done

# The Snap builds the same Rust archive and SHA-256 checksums as the Flatpak.
if [ -f "$root/$snap" ]; then
  fp_rust_sha() {
    awk -v arch="$1" -v q="'" '
      $0 ~ "static\\.rust-lang\\.org/dist/rust-[0-9]+\\.[0-9]+\\.[0-9]+-" arch "-unknown-linux-gnu\\.tar\\.xz" { want = 1; next }
      want && /^[[:space:]]*sha256:[[:space:]]*/ {
        v = $0; sub(/^[[:space:]]*sha256:[[:space:]]*/, "", v)
        c1 = substr(v, 1, 1)
        if (c1 == "\"" || c1 == q) {
          v = substr(v, 2); p = index(v, c1)
          if (p > 0) {
            rest = substr(v, p + 1)
            if (rest ~ /^[[:space:]]*$/ || rest ~ /^[[:space:]]+#/) {
              print substr(v, 1, p - 1); exit
            }
          }
          exit
        }
        sub(/[[:space:]]+#.*$/, "", v); sub(/[[:space:]]+$/, "", v); print v; exit
      }
    ' "$root/packaging/flatpak/app.totaldrop.TotalDrop.yml"
  }
  snap_rust_scan() {
    awk -v q="'" '
      function parse_sh_rhs(v,    c1, i, n, out, closed, rest) {
        c1 = substr(v, 1, 1)
        if (c1 == "\"" || c1 == q) {
          out = ""; closed = 0; i = 2; n = length(v)
          while (i <= n) {
            if (c1 == "\"" && substr(v, i, 1) == "\\" && i < n) {
              out = out substr(v, i, 2); i += 2
            } else if (substr(v, i, 1) == c1) {
              closed = 1; i++; break
            } else {
              out = out substr(v, i, 1); i++
            }
          }
          rest = substr(v, i)
          if (!closed || (rest !~ /^[[:space:]]*$/ && rest !~ /^[[:space:]]+#/) || out ~ /[[:space:]]/) return "<invalid>"
          return out
        }
        sub(/[[:space:]]+#.*$/, "", v)
        sub(/[[:space:]]+$/, "", v)
        if (v == "" || index(v, q) > 0 || v ~ /[[:space:];&|"`]/ || v ~ /\$\(/) return "<invalid>"
        return v
      }
      /^[[:space:]]*(#.*)?$/ { next }
      /^parts:[[:space:]]*(#.*)?$/ { inparts = 1; pind = -1; part = ""; in_case = 0; arm = ""; next }
      /^[^[:space:]]/ { inparts = 0; pind = -1; part = ""; in_case = 0; arm = "" }
      !inparts { next }
      {
        match($0, /^ */); ind = RLENGTH
        if (pind < 0) pind = ind
        if (ind == pind && $0 ~ "^ *[\"" q "]?[A-Za-z0-9_-]+[\"" q "]?:[[:space:]]*(#.*)?$") {
          part = $0
          sub(/^ */, "", part); sub(/:.*$/, "", part); gsub("[\"" q "]", "", part)
          in_case = 0; arm = ""
          next
        }
      }
      part != "rust" { next }
      /^[[:space:]]*case[[:space:]]/ { in_case = 1; arm = "other"; next }
      /^[[:space:]]*esac([[:space:];#]|$)/ { in_case = 0; arm = ""; next }
      in_case && /^[[:space:]]*x86_64\)[[:space:]]*(#.*)?$/ { arm = "x86_64"; next }
      in_case && /^[[:space:]]*aarch64\)[[:space:]]*(#.*)?$/ { arm = "aarch64"; next }
      in_case && /^[[:space:]]*[^[:space:])]+\)[[:space:]]*(#.*)?$/ { arm = "other"; next }
      in_case && /^[[:space:]]*;;([[:space:]#]|$)/ { arm = "other"; next }
      /(^|[^A-Za-z0-9_])rust_ver=/ {
        if ($0 ~ /^[[:space:]]*(export[[:space:]]+)?rust_ver=/) {
          v = $0; sub(/^[[:space:]]*(export[[:space:]]+)?rust_ver=/, "", v)
          print "R " parse_sh_rhs(v)
        } else {
          print "R <invalid>"
        }
      }
      /(^|[^A-Za-z0-9_])sum=/ {
        bucket = (arm == "x86_64" || arm == "aarch64") ? arm : "other"
        if ($0 ~ /^[[:space:]]*(export[[:space:]]+)?sum=/) {
          v = $0; sub(/^[[:space:]]*(export[[:space:]]+)?sum=/, "", v)
          print "S " bucket " " parse_sh_rhs(v)
        } else {
          print "S " bucket " <invalid>"
        }
      }
    ' "$root/$snap"
  }
  snap_rust_scan_out=$(snap_rust_scan)
  snap_rust_cnt=0
  snap_sha_x86_64_cnt=0 snap_sha_x86_64=
  snap_sha_aarch64_cnt=0 snap_sha_aarch64=
  snap_sha_other_cnt=0
  while IFS=" " read -r kind a b; do
    case $kind in
      R)
        snap_rust_cnt=$((snap_rust_cnt + 1))
        same "$snap (Rust)" "${a}${b:+ $b}" "$rust"
        ;;
      S)
        case $a in
          x86_64)
            snap_sha_x86_64_cnt=$((snap_sha_x86_64_cnt + 1))
            snap_sha_x86_64=$b
            ;;
          aarch64)
            snap_sha_aarch64_cnt=$((snap_sha_aarch64_cnt + 1))
            snap_sha_aarch64=$b
            ;;
          *)
            snap_sha_other_cnt=$((snap_sha_other_cnt + 1))
            ;;
        esac
        ;;
    esac
  done <<EOF
$snap_rust_scan_out
EOF
  [ "$snap_rust_cnt" -ge 1 ] || fail "$snap: no Rust pin found"
  for arch in x86_64 aarch64; do
    fp_sha=$(fp_rust_sha "$arch")
    [ -n "$fp_sha" ] || { fail "packaging/flatpak/app.totaldrop.TotalDrop.yml: no Rust $arch sha256 found"; continue; }
    if [ "$arch" = x86_64 ]; then
      cnt=$snap_sha_x86_64_cnt val=$snap_sha_x86_64
    else
      cnt=$snap_sha_aarch64_cnt val=$snap_sha_aarch64
    fi
    if [ "$cnt" -ne 1 ]; then
      fail "$snap (Rust $arch sha256): expected 1 sum= assignment, found $cnt"
    else
      same "$snap (Rust $arch sha256)" "$val" "$fp_sha"
    fi
  done
  if [ "$snap_sha_other_cnt" -ne 0 ]; then
    fail "$snap (Rust sha256): unexpected sum= assignment outside x86_64/aarch64 arms"
  fi
fi

flutter=$(grep -hoE "flutter-version: *[\"']?[0-9.]+" "$root"/.github/workflows/*.yml | grep -oE '[0-9.]+$' | sort -u || true)
[ "$(printf '%s\n' "$flutter" | grep -c . || true)" -eq 1 ] || fail "Flutter must be pinned to exactly one version, found: '$(echo $flutter)'"

# Node (docs/surec.md, "Node"). In the workflows: every setup-node step
# names its version, each one a fixed major ("24") or release ("24.11.1"),
# never a moving one (lts/*, 24.x), all with the same major; and every job
# that runs node, npm or npx has a setup-node step, so none runs whatever
# Node the runner image ships. The one exception is the Flatpak job, which
# runs the Node in Flathub's image, pinned by digest. For @types/node:
# every tracked package.json that names it pins that major, and its
# package-lock.json installs that major.
#
# One pass over a workflow prints "V value" for each node-version,
# "M line" for a setup-node step with none, and "J job" for a job that runs
# Node with no setup-node step. A step ends at the next list item. A job
# ends at the next key under jobs: with the first job's indent; Node run
# before any job key counts as a job named "?". A line runs Node when it
# names node, npm or npx as a word, or node_modules/.bin/; step names do
# not count.
node_scan() {
  awk -v q="'" '
    function endstep() { if (pending) print "M " pline; pending = 0 }
    function endjob() {
      endstep()
      if (runs && !setup) print "J " (job == "" ? "?" : job)
      job = ""; runs = 0; setup = 0
    }
    /^[[:space:]]*(#.*)?$/ { next }
    /^jobs:[[:space:]]*(#.*)?$/ { injobs = 1; jind = -1; next }
    /^[^[:space:]]/ { if (injobs) { endjob(); injobs = 0 } }
    injobs {
      match($0, /^ */); ind = RLENGTH
      if (jind < 0) jind = ind
      if (ind == jind && $0 ~ "^ *[\"" q "]?[A-Za-z0-9_-]+[\"" q "]?:[[:space:]]*(#.*)?$") {
        endjob(); job = $0
        sub(/^ */, "", job); sub(/:.*$/, "", job); gsub("[\"" q "]", "", job)
        next
      }
    }
    /^[[:space:]]*-[[:space:]]/ { endstep() }
    $0 ~ "^[[:space:]]*(-[[:space:]]+)?uses:[[:space:]]*[\"" q "]?actions/setup-node@" {
      pending = 1; pline = NR; setup = 1; next
    }
    /^[[:space:]]*node-version:/ {
      v = $0
      sub(/^[[:space:]]*node-version:[[:space:]]*/, "", v)
      sub(/[[:space:]]+#.*$/, "", v)
      sub(/[[:space:]]+$/, "", v)
      if (v ~ "^[\"" q "]") v = substr(v, 2)
      if (v ~ "[\"" q "]$") v = substr(v, 1, length(v) - 1)
      print "V " v; pending = 0; next
    }
    /^[[:space:]]*(-[[:space:]]+)?name:/ { next }
    /(^|[^A-Za-z0-9_.\/-])(node|npm|npx)([^A-Za-z0-9_.-]|$)/ || /node_modules\/\.bin\// { runs = 1 }
    END { endjob() }
  ' "$1"
}
node_majors=
for f in "$root"/.github/workflows/*.yml "$root"/.github/workflows/*.yaml; do
  [ -f "$f" ] || continue
  rel=${f#"$root"/}
  # Read line by line, so a value like lts/* is never expanded as a glob.
  while IFS=" " read -r kind v; do
    case $kind in
      V)
        if printf '%s' "$v" | grep -qE '^[0-9]+(\.[0-9]+\.[0-9]+)?$'; then
          node_majors="$node_majors ${v%%.*}"
        else
          fail "$rel: node-version '$v' is not a fixed Node major or release"
        fi ;;
      M) fail "$rel:$v: setup-node step with no node-version" ;;
      J) [ "$rel $v" = ".github/workflows/linux.yml flatpak" ] ||
        fail "$rel: job '$v' runs Node with no setup-node step" ;;
    esac
  done <<EOF
$(node_scan "$f")
EOF
done
# No package install script runs in CI (#450): every npm command that
# installs packages (ci, install, i, it, add, install-test, rebuild, …), in
# any argument order, takes --ignore-scripts. The deploy job installs
# wrangler in the same runner that then gets the Cloudflare token; an
# install script could change what that step runs. esbuild and workerd
# work without theirs: their binaries come in platform packages. Comment
# lines do not count. Only npm is used here; pnpm and yarn are refused
# outright, so a new one has to come with its own rule.
npm_scan() {
  awk -v rel="$2" '
    /^[[:space:]]*#/ { next }
    {
      line = $0
      sub(/[[:space:]]#.*$/, "", line)
      if (line ~ /(^|[^A-Za-z0-9_.\/-])(pnpm|yarn)([^A-Za-z0-9_.-]|$)/) {
        print rel ":" NR ": pnpm and yarn are not used here"; next
      }
      if (line !~ /(^|[^A-Za-z0-9_.\/-])npm([^A-Za-z0-9_.-]|$)/) next
      if (line !~ /(^|[[:space:];&|])(ci|install|i|it|add|install-test|install-ci-test|rebuild)([[:space:];&|]|$)/) next
      if (line ~ /(^|[[:space:]])--ignore-scripts([[:space:];&|]|$)/) next
      print rel ":" NR ": npm installs without --ignore-scripts"
    }
  ' "$1"
}
npm_bad=$(for f in "$root"/.github/workflows/*.yml "$root"/.github/workflows/*.yaml; do
  [ -f "$f" ] || continue
  npm_scan "$f" "${f#"$root"/}"
done)
while IFS= read -r line; do
  [ -n "$line" ] && fail "$line"
done <<NPM
$npm_bad
NPM
node=$(printf '%s\n' $node_majors | sort -u | grep . || true)
if [ "$(printf '%s\n' "$node" | grep -c . || true)" -ne 1 ]; then
  fail "Node must be pinned to exactly one major, found: '$(echo $node)'"
  node=
fi
# With no single major there is nothing to compare @types/node with. Only
# tracked files count; a copy with no .git (a source archive) is searched.
packages=
if [ -n "$node" ]; then
  # git can refuse a checkout owned by another user (a container); then
  # the search is the fallback too.
  if ! { [ -e "$root/.git" ] && packages=$(git -C "$root" ls-files -- package.json '*/package.json' 2>/dev/null); }; then
    packages=$(cd "$root" && find . \( -name node_modules -o -name .git -o -name target -o -name build -o -name .dart_tool \) -prune -o -type f -name package.json -print | sed 's|^\./||')
  fi
fi
while IFS= read -r pkg; do
  [ -n "$pkg" ] || continue
  grep -q '"@types/node"' "$root/$pkg" || continue
  t=$(sed -nE 's/.*"@types\/node"[[:space:]]*:[[:space:]]*"([^"]*)".*/\1/p' "$root/$pkg" | head -1)
  if printf '%s' "$t" | grep -qE '^[~^]?[0-9]+(\.[0-9]+){0,2}$'; then
    t=${t#[~^]}
    same "$pkg (@types/node major)" "${t%%.*}" "$node"
  else
    fail "$pkg: @types/node '$t' does not pin one major"
  fi
  lock=$(dirname "$pkg")/package-lock.json
  if [ -f "$root/$lock" ]; then
    l=$(awk '/"node_modules\/@types\/node":[[:space:]]*\{/ { f = 1; next }
      f && /"version":/ { sub(/.*"version":[[:space:]]*"/, ""); sub(/".*/, ""); print; exit }' "$root/$lock")
    same "$lock (@types/node major)" "${l%%.*}" "$node"
  else
    fail "$pkg: names @types/node but has no package-lock.json"
  fi
done <<EOF
$packages
EOF

base=$(sed -n 's/^FROM \(archlinux:[^ ]*\).*/\1/p' "$root/packaging/containers/arch.Dockerfile" | head -1)
check=$(sed -n 's/^ *container: *\(archlinux:[^ ]*\).*/\1/p' "$root/.github/workflows/linux.yml" | head -1)
if [ -z "$base" ]; then
  fail "no archlinux FROM in packaging/containers/arch.Dockerfile"
else
  printf '%s' "$base" | grep -qE '@sha256:[0-9a-f]{64}$' ||
    fail "packaging/containers/arch.Dockerfile: image '$base' must pin a @sha256 digest"
  same ".github/workflows/linux.yml (container)" "$check" "$base"
  arch_cross_base=
  if [ -f "$root/packaging/containers/arch-cross.Dockerfile" ]; then
    arch_cross_base=$(sed -n 's/^FROM \(archlinux:[^ ]*\).*/\1/p' "$root/packaging/containers/arch-cross.Dockerfile" | head -1)
  fi
  same "packaging/containers/arch-cross.Dockerfile (base)" "$arch_cross_base" "$base"
fi

# The Flatpak job's container image (#601): Dependabot updates its @sha256
# digest in flatpak.Dockerfile, linux.yml uses the exact same image, and its
# kde-<version> tag matches runtime-version in the Flatpak manifest.
fp_df=packaging/containers/flatpak.Dockerfile
fp_manifest=packaging/flatpak/app.totaldrop.TotalDrop.yml
fp_base=
if [ -f "$root/$fp_df" ]; then
  fp_base=$(sed -n 's/^FROM \(ghcr\.io\/flathub-infra\/flatpak-github-actions:[^[:space:]#]*\).*/\1/p' "$root/$fp_df" | head -1)
fi
fp_runtime=$(sed -n 's/^runtime-version:[[:space:]]*//p' "$root/$fp_manifest" | head -1 |
  sed "s/[[:space:]]*#.*$//; s/[[:space:]]*$//; s/^[\"']//; s/[\"']$//")
[ -n "$fp_runtime" ] || fail "no runtime-version in $fp_manifest"
fp_job=$(awk -v q="'" '
  /^[[:space:]]*(#.*)?$/ { next }
  /^jobs:[[:space:]]*(#.*)?$/ { injobs = 1; jind = -1; next }
  /^[^[:space:]]/ { injobs = 0; in_fp = 0; cind = -1 }
  injobs {
    match($0, /^ */); ind = RLENGTH
    if (jind < 0) jind = ind
    if (ind == jind && $0 ~ "^ *[\"" q "]?[A-Za-z0-9_-]+[\"" q "]?:[[:space:]]*(#.*)?$") {
      in_fp = ($0 ~ "^ *[\"" q "]?flatpak[\"" q "]?:[[:space:]]*(#.*)?$")
      cind = -1
      next
    }
  }
  in_fp {
    if (cind >= 0 && ind <= cind) cind = -1
    if (ind == jind + 2 && /^ +container:([[:space:]]|$)/) {
      v = $0
      sub(/[[:space:]]+#.*$/, "", v)
      sub(/^ +container:[[:space:]]*/, "", v)
      sub(/[[:space:]]+$/, "", v)
      if (v != "") {
        gsub("[\"" q "]", "", v)
        print v; exit
      }
      cind = ind; cchild = -1; next
    }
    if (cind >= 0 && cchild < 0) cchild = ind
    if (cind >= 0 && ind == cchild && /^ +image:([[:space:]]|$)/) {
      v = $0
      sub(/[[:space:]]+#.*$/, "", v)
      sub(/^ +image:[[:space:]]*/, "", v)
      sub(/[[:space:]]+$/, "", v)
      gsub("[\"" q "]", "", v)
      print v; exit
    }
  }
' "$root/.github/workflows/linux.yml")
if [ -z "$fp_base" ]; then
  fail "no flatpak-github-actions FROM in $fp_df"
else
  printf '%s' "$fp_base" | grep -qE '@sha256:[0-9a-f]{64}$' ||
    fail "$fp_df: image '$fp_base' must pin a @sha256 digest"
  fp_tag=${fp_base#ghcr.io/flathub-infra/flatpak-github-actions:}
  fp_tag=${fp_tag%@sha256:*}
  [ -n "$fp_runtime" ] && same "$fp_df (tag)" "$fp_tag" "kde-$fp_runtime"
  same ".github/workflows/linux.yml (flatpak container)" "$fp_job" "$fp_base"
fi

# The AppImage, Debian cross, and CLI containers share debian.Dockerfile's
# @sha256 base digest, and appimage.Dockerfile pins an immutable type2-runtime
# release tag + 64-hex SHA-256 checksums.
deb_base=$(sed -n 's/^FROM \(debian:[^ ]*\).*/\1/p' "$root/packaging/containers/debian.Dockerfile" | head -1)
if [ -z "$deb_base" ]; then
  fail "no debian FROM in packaging/containers/debian.Dockerfile"
else
  printf '%s' "$deb_base" | grep -qE '@sha256:[0-9a-f]{64}$' ||
    fail "packaging/containers/debian.Dockerfile: image '$deb_base' must pin a @sha256 digest"
fi
for df in appimage debian-cross cli-linux; do
  df_base=$(sed -n 's/^FROM \(debian:[^ ]*\).*/\1/p' "$root/packaging/containers/$df.Dockerfile" | head -1)
  same "packaging/containers/$df.Dockerfile (base)" "$df_base" "$deb_base"
done

appimage_rt_ver=$(sed -n 's/^ARG APPIMAGE_RUNTIME_VERSION=\(.*\)$/\1/p' "$root/packaging/containers/appimage.Dockerfile" | head -1)
printf '%s' "$appimage_rt_ver" | grep -qE '^[0-9]{8}$' ||
  fail "packaging/containers/appimage.Dockerfile: APPIMAGE_RUNTIME_VERSION '$appimage_rt_ver' must be a fixed YYYYMMDD release tag"
for rt_arch in X86_64 AARCH64 ARMHF; do
  rt_sha=$(sed -n "s/^ARG APPIMAGE_RUNTIME_SHA256_$rt_arch=\(.*\)\$/\1/p" "$root/packaging/containers/appimage.Dockerfile" | head -1)
  printf '%s' "$rt_sha" | grep -qE '^[0-9a-f]{64}$' ||
    fail "packaging/containers/appimage.Dockerfile: APPIMAGE_RUNTIME_SHA256_$rt_arch must be a 64-hex sha256"
done

# Every cross-distro AppImage smoke-test image in linux.yml must pin a 64-hex
# @sha256 digest (multi-arch OCI index covering linux/amd64 and linux/arm64).
#
# Rather than parse shell, the smoke step is held to one fixed shape and
# anything else fails closed: after joining backslash-continued lines and
# skipping comment-only lines, the only line that may name a container CLI
# (docker, podman, nerdctl, buildah, ctr, crictl, apptainer, singularity,
# skopeo) outside the image list is the
# canonical `docker run --rm [-e "VAR=$var"]... [-v "$PWD/dist/packages:/pkg:ro"]
# "$img" sh -euc '` line (or "${img}"), exactly once; `img` may only be bound by the single
# `for img in IMAGE...; do` line and only read as `$img` or `${img}`. This
# keeps an accidental unpinned image out of CI; it is not a sandbox against
# a deliberately obfuscated workflow, which code review has to catch.
smoke_out=$(awk -v q="'" '
  function report(msg) { print "ERR " msg; bad = 1 }
  function check(l,   s, n, i, w, rest, norm, canon) {
    s = l
    if (s ~ /^[[:space:]]*for[[:space:]]+img[[:space:]]+in[[:space:]]/) {
      nfor++
      sub(/^[[:space:]]*for[[:space:]]+img[[:space:]]+in[[:space:]]+/, "", s)
      if (s !~ /;[[:space:]]*do[[:space:]]*$/) { report("smoke-test step: for img in ... must end with \"; do\" on the same logical line"); return }
      sub(/;[[:space:]]*do[[:space:]]*$/, "", s)
      n = split(s, w, /[[:space:]]+/)
      for (i = 1; i <= n; i++) {
        if (w[i] ~ /^".*"$/) w[i] = substr(w[i], 2, length(w[i]) - 2)
        if (w[i] != "") { print "IMG " w[i]; nimg++ }
      }
      # The image words are checked above; only the loop syntax is left.
      l = "for img in ; do"
      s = ""
    }
    rest = s
    gsub(/\$img([^A-Za-z0-9_]|$)/, "\001", rest)
    gsub(/\$\{img\}/, "\001", rest)
    if (rest ~ /(^|[^A-Za-z0-9_])img([^A-Za-z0-9_]|$)/)
      report("smoke-test step: img may only be bound by \"for img in\" and read as $img: " l)
    if (tolower(l) ~ /docker|podman|nerdctl|buildah|crictl|apptainer|singularity|skopeo|(^|[^a-z0-9_-])ctr([^a-z0-9_-]|$)/) {
      norm = l
      gsub(/[[:space:]]+/, " ", norm)
      canon = "^ ?docker run --rm( -e \"[A-Z][A-Z0-9_]*=\\$[a-z][a-z0-9_]*\"| -v \"\\$PWD/dist/packages:/pkg:ro\")* \"\\$(img|\\{img\\})\" sh -euc " q "$"
      if (norm ~ canon) ndocker++
      else report("smoke-test step: non-canonical container invocation: " norm)
    }
  }
  /Cross-distro AppImage and portable smoke tests/ {
    match($0, /^ */); sind = RLENGTH; in_smoke = 1; in_run = 0; nsteps++; next
  }
  in_smoke && $0 !~ /^[[:space:]]*(#.*)?$/ {
    match($0, /^ */); ind = RLENGTH
    if (ind <= sind) { in_smoke = 0; in_run = 0 }
    else if (in_run && ind <= rind) { in_run = 0; in_smoke = 0 }
  }
  in_smoke && !in_run && /^[[:space:]]*run:/ {
    if ($0 !~ /^[[:space:]]*run:[[:space:]]*\|[[:space:]]*$/) { report("smoke-test step: run: must be a plain | block scalar"); in_smoke = 0; next }
    match($0, /^ */); rind = RLENGTH; in_run = 1; nrun++; next
  }
  in_smoke && in_run {
    line = $0
    sub(/[[:space:]]+$/, "", line)
    # Shell never continues a comment line, so a comment-only line outside a
    # continuation runs nothing and is skipped.
    if (acc == "" && line ~ /^[[:space:]]*#/) next
    if (line ~ /\\$/) { sub(/\\$/, "", line); acc = acc line " "; next }
    check(acc line); acc = ""
  }
  END {
    if (acc != "") check(acc)
    if (nsteps != 1 || nrun != 1) report("smoke-test step: expected exactly one smoke step with one run: | block")
    if (nfor != 1) report("smoke-test step: expected exactly one \"for img in\" line, found " nfor + 0)
    if (ndocker != 1) report("smoke-test step: expected exactly one canonical docker run line, found " ndocker + 0)
    if (nimg == 0) report("no AppImage smoke-test images found")
  }
' "$root/.github/workflows/linux.yml")
smoke_err=$(printf '%s\n' "$smoke_out" | sed -n 's/^ERR //p' | head -1)
[ -z "$smoke_err" ] || fail ".github/workflows/linux.yml: $smoke_err"
smoke_imgs=$(printf '%s\n' "$smoke_out" | sed -n 's/^IMG //p')
[ -n "$smoke_imgs" ] || fail ".github/workflows/linux.yml: no AppImage smoke-test images found"
while IFS= read -r simg; do
  [ -n "$simg" ] || continue
  printf '%s' "$simg" | grep -qE '^[a-z0-9._/-]+:[A-Za-z0-9._-]+@sha256:[0-9a-f]{64}$' ||
    fail ".github/workflows/linux.yml: smoke-test image '$simg' must pin a @sha256 digest"
done <<EOF
$smoke_imgs
EOF

# The Fedora cross and openSUSE containers pin @sha256 digests and share
# their sibling base digests; all deb/debian-cross/cli-linux/rpm/opensuse/appimage
# images share the same rustup-init release and checksums.
fed_base=$(sed -n 's/^FROM \(fedora:[^ ]*\).*/\1/p' "$root/packaging/containers/fedora.Dockerfile" | head -1)
if [ -z "$fed_base" ]; then
  fail "no fedora FROM in packaging/containers/fedora.Dockerfile"
else
  printf '%s\n' "$fed_base" | grep -qE '@sha256:[0-9a-f]{64}$' ||
    fail "packaging/containers/fedora.Dockerfile: image '$fed_base' must pin a @sha256 digest"
  fed_cross_base=$(sed -n 's/^FROM \(fedora:[^ ]*\).*/\1/p' "$root/packaging/containers/fedora-cross.Dockerfile" | head -1)
  same "packaging/containers/fedora-cross.Dockerfile (base)" "$fed_cross_base" "$fed_base"
fi

suse_base=$(sed -n 's/^FROM \(opensuse\/tumbleweed:[^ ]*\).*/\1/p' "$root/packaging/containers/opensuse.Dockerfile" | head -1)
if [ -z "$suse_base" ]; then
  fail "no opensuse/tumbleweed FROM in packaging/containers/opensuse.Dockerfile"
else
  printf '%s\n' "$suse_base" | grep -qE '@sha256:[0-9a-f]{64}$' ||
    fail "packaging/containers/opensuse.Dockerfile: image '$suse_base' must pin a @sha256 digest"
  suse_cross_base=$(sed -n 's/^FROM \(opensuse\/tumbleweed:[^ ]*\).*/\1/p' "$root/packaging/containers/opensuse-cross.Dockerfile" | head -1)
  same "packaging/containers/opensuse-cross.Dockerfile (base)" "$suse_cross_base" "$suse_base"
fi

rustup_args() { grep -E '^ARG RUSTUP_(VERSION|SHA256_[A-Z0-9_]+)=' "$root/packaging/containers/$1.Dockerfile" | sort; }
rustup_ver() { sed -n 's/^ARG RUSTUP_VERSION=\(.*\)$/\1/p' "$root/packaging/containers/$1.Dockerfile" | head -1; }
rustup_deb=$(rustup_args debian)
[ -n "$rustup_deb" ] || fail "packaging/containers/debian.Dockerfile: no RUSTUP_* ARGs"
for df in debian-cross cli-linux fedora fedora-cross opensuse opensuse-cross appimage; do
  same "packaging/containers/$df.Dockerfile (RUSTUP_* ARGs)" "$(rustup_args "$df")" "$rustup_deb"
done

# The Alpine native and cross images pin the same @sha256 alpine base digest
# and the same musl rustup-init release and checksums (#783).
alpine_base=$(sed -n 's/^FROM \(alpine:[^ ]*\).*/\1/p' "$root/packaging/containers/alpine.Dockerfile" | head -1)
if [ -z "$alpine_base" ]; then
  fail "no alpine FROM in packaging/containers/alpine.Dockerfile"
else
  printf '%s' "$alpine_base" | grep -qE '@sha256:[0-9a-f]{64}$' ||
    fail "packaging/containers/alpine.Dockerfile: image '$alpine_base' must pin a @sha256 digest"
  alpine_cross_base=$(sed -n 's/^FROM \(alpine:[^ ]*\).*/\1/p' "$root/packaging/containers/alpine-cross.Dockerfile" | head -1)
  same "packaging/containers/alpine-cross.Dockerfile (base)" "$alpine_cross_base" "$alpine_base"
fi
rustup_alpine=$(rustup_args alpine)
[ -n "$rustup_alpine" ] || fail "packaging/containers/alpine.Dockerfile: no RUSTUP_* ARGs"
same "packaging/containers/alpine.Dockerfile (RUSTUP_VERSION)" "$(rustup_ver alpine)" "$(rustup_ver debian)"
same "packaging/containers/alpine-cross.Dockerfile (RUSTUP_* ARGs)" "$(rustup_args alpine-cross)" "$rustup_alpine"

# Qt's resource compiler stores each file's modification time, and the
# qmldir that cxx-qt writes during the build carries the build's own time
# into the binary (#252). cxx-qt starts rcc with an empty environment, so
# neither SOURCE_DATE_EPOCH nor QT_RCC_SOURCE_DATE_OVERRIDE reaches it;
# format 1 has no timestamps (and no zstd). The QML files are compiled
# ahead of time by qmlcachegen, so nothing reads these timestamps at run
# time. Each recipe sets CXX_QT_AUTORCC_OPTIONS itself, so a build straight
# from dpkg-buildpackage, rpmbuild, makepkg or abuild is reproducible too (#266);
# build.sh does not set it, so the reproducible builds check the recipes.
# The RPM spec, PKGBUILD and APKBUILD set it in the test step as well, so the
# tests build the same Qt resources; and where the tests run before the
# install step (PKGBUILD, APKBUILD, like debian/rules), cargo test may relink
# the binaries that step copies.
#
# One pass prints "SECTION VALUE" for each line that sets it, outside
# comments: SECTION is the RPM section (%build) or the shell function
# (build()) the line is in, or "-" before any. Only an export counts: a
# plain variable never reaches cargo. In debian/rules, a make export at
# the top, with = or := (not ?=, which lets the environment win); in the
# spec, PKGBUILD and APKBUILD, a shell export (make's spaced form would fail
# there and set nothing). In the Flatpak, only a key of the env: mapping
# right under build-options: (not a per-arch one, which leaves the other
# architecture without it) of the totaldrop module itself, not of a module
# nested in it (a module nested before build-options: makes the check
# fail, loudly). Any other line that sets it, such as a per-arch env that
# overrides the common one, prints "+ VALUE": it does not count, but its
# value must be right too.
rcc=--format-version:1:--no-zstd
nix_rcc_values() {
  awk -v q="'" '
    function emit_ml_rcc(s,    v, c1, p, tail) {
      if (s ~ /^[[:space:]]*(#.*)?$/) return
      if (s !~ /(^|[^A-Za-z0-9_])CXX_QT_AUTORCC_OPTIONS[[:space:]]*=/) return
      v = s
      sub(/.*CXX_QT_AUTORCC_OPTIONS[[:space:]]*=[[:space:]]*/, "", v)
      c1 = substr(v, 1, 1)
      if (c1 == "\"" || c1 == q) {
        v = substr(v, 2)
        p = index(v, c1)
        if (p > 0) {
          tail = substr(v, p + 1)
          if (tail ~ /^[[:space:]]*$/ || tail ~ /^[[:space:]]+#/) {
            v = substr(v, 1, p - 1)
          } else {
            v = "<invalid>"
          }
        } else {
          v = "<invalid>"
        }
      } else {
        sub(/[[:space:]]+#.*$/, "", v)
        sub(/[[:space:]]+$/, "", v)
      }
      print "+ " v
    }
    BEGIN { st = 0; qq = q q; depth = 0; td_depth = -1; env_depth = -1; want_td = 0; want_env = 0 }
    {
      line = $0; n = length(line); i = 1
      code_str = ""; code_ns = ""; ml = ""
      rcc_cnt = 0
      while (i <= n) {
        if (st == 1) {
          if (substr(line, i, 2) == "*/") {
            st = 0; code_str = code_str " "; code_ns = code_ns " "; i += 2
          } else {
            i++
          }
        } else if (st == 2) {
          c = substr(line, i, 1)
          if (c == "\\" && i < n) {
            code_str = code_str substr(line, i, 2); i += 2
          } else if (c == "\"") {
            st = 0; code_str = code_str "\""; code_ns = code_ns "\""; i++
          } else {
            code_str = code_str c; i++
          }
        } else if (st == 3) {
          if (substr(line, i, 2) == qq) {
            c3 = substr(line, i + 2, 1)
            if (c3 == q || c3 == "$") {
              ml = ml substr(line, i, 3); i += 3
            } else if (c3 == "\\" && i + 3 <= n) {
              ml = ml substr(line, i, 4); i += 4
            } else {
              st = 0; code_str = code_str qq; code_ns = code_ns qq; i += 2
            }
          } else {
            ml = ml substr(line, i, 1); i++
          }
        } else {
          c = substr(line, i, 1)
          c2 = substr(line, i, 2)
          if (c == "#") {
            break
          } else if (c2 == "/*") {
            st = 1; code_str = code_str " "; code_ns = code_ns " "; i += 2
          } else if (c2 == qq) {
            st = 3; code_str = code_str qq; code_ns = code_ns qq; i += 2
          } else if (c == "\"") {
            st = 2; code_str = code_str "\""; code_ns = code_ns "\""; i++
          } else if (c == "{") {
            if (td_depth < 0 && (want_td || code_ns ~ /(^|[[:space:];{])totaldrop[[:space:]]*=[[:space:]]*rustPlatform\.buildRustPackage[[:space:]]*(rec[[:space:]]+)?$/)) {
              depth++; td_depth = depth; want_td = 0
            } else if (td_depth >= 0 && env_depth < 0 && depth == td_depth && (want_env || code_ns ~ /(^|[[:space:];{])env[[:space:]]*=[[:space:]]*$/)) {
              depth++; env_depth = depth; want_env = 0
            } else {
              depth++; want_td = 0; want_env = 0
            }
            code_str = code_str "{"; code_ns = code_ns "{"; i++
          } else if (c == "}") {
            depth--
            if (env_depth >= 0 && depth < env_depth) env_depth = -1
            if (td_depth >= 0 && depth < td_depth) { td_depth = -1; env_depth = -1 }
            code_str = code_str "}"; code_ns = code_ns "}"; i++
          } else {
            code_str = code_str c; code_ns = code_ns c; i++
            if (c == "=" && code_ns ~ /(^|[^A-Za-z0-9_])CXX_QT_AUTORCC_OPTIONS[[:space:]]*=$/) {
              rcc_cnt++
              rcc_pos[rcc_cnt] = length(code_str)
              in_env_block = (td_depth >= 0 && env_depth >= 0 && depth == env_depth && code_ns ~ /(^|[[:space:];{])CXX_QT_AUTORCC_OPTIONS[[:space:]]*=$/)
              in_env_dot = (td_depth >= 0 && env_depth < 0 && depth == td_depth && code_ns ~ /(^|[[:space:];{])env\.CXX_QT_AUTORCC_OPTIONS[[:space:]]*=$/)
              rcc_flag[rcc_cnt] = (in_env_block || in_env_dot) ? 1 : 0
            }
          }
        }
      }
      if (code_ns !~ /^[[:space:]]*$/) {
        if (td_depth < 0 && code_ns ~ /(^|[[:space:];{])totaldrop[[:space:]]*=[[:space:]]*rustPlatform\.buildRustPackage[[:space:]]*(rec[[:space:]]+)?$/) {
          want_td = 1; want_env = 0
        } else if (td_depth >= 0 && env_depth < 0 && depth == td_depth && code_ns ~ /(^|[[:space:];{])env[[:space:]]*=[[:space:]]*$/) {
          want_env = 1; want_td = 0
        } else {
          want_td = 0; want_env = 0
        }
      }
      for (k = 1; k <= rcc_cnt; k++) {
        rest = substr(code_str, rcc_pos[k] + 1)
        sub(/^[[:space:]]*/, "", rest)
        c1 = substr(rest, 1, 1)
        if (c1 == "\"") {
          out = ""; closed = 0; j = 2; m = length(rest)
          while (j <= m) {
            if (substr(rest, j, 1) == "\\" && j < m) {
              out = out substr(rest, j, 2); j += 2
            } else if (substr(rest, j, 1) == "\"") {
              closed = 1; j++; break
            } else {
              out = out substr(rest, j, 1); j++
            }
          }
          tail = substr(rest, j)
          v = (!closed || tail !~ /^[[:space:]]*;/) ? "<invalid>" : out
        } else {
          v = rest; sub(/[[:space:]]*;.*$/, "", v); sub(/[[:space:]]+$/, "", v)
        }
        print (rcc_flag[k] ? "-" : "+") " " v
      }
      emit_ml_rcc(ml)
    }
  ' "$1"
}
rcc_values() {
  mode=other
  case $1 in
    *.nix) nix_rcc_values "$1"; return ;;
    *.yml) mode=flatpak set_re='^[[:space:]]+CXX_QT_AUTORCC_OPTIONS:' ;;
    */snapcraft.yaml) mode=snap set_re='^ +- +CXX_QT_AUTORCC_OPTIONS:' ;;
    */rules) set_re='^export[[:space:]]+CXX_QT_AUTORCC_OPTIONS[[:space:]]*:?=' ;;
    *) set_re='^[[:space:]]*export[[:space:]]+CXX_QT_AUTORCC_OPTIONS=' ;;
  esac
  awk -v q="'" -v envind=-1 -v bind=-1 -v bchild=-1 -v pind=-1 -v beind=-1 -v bechild=-1 -v set_re="$set_re" -v mode="$mode" '
    /^[[:space:]]*#/ { next }
    /^%(prep|build|install|check|files|description|package|changelog|pre|post|preun|postun)([[:space:]]|$)/ { sec = $1 }
    /^[A-Za-z_][A-Za-z0-9_]*\(\)/ { sec = $1 }
    mode == "flatpak" && !/^[[:space:]]*$/ {
      match($0, /^ */); ind = RLENGTH
      if (/^ *- name:/) { mod = (ind == 2 ? $3 : "") }
      if (envind >= 0 && ind <= envind) envind = -1
      if (bind >= 0 && ind <= bind) bind = -1
      if (/^ +build-options:[[:space:]]*$/) { bind = ind; bchild = -1; next }
      if (bind >= 0 && bchild < 0) bchild = ind
      if (bind >= 0 && ind == bchild && /^ +env:[[:space:]]*$/) { envind = ind; next }
    }
    mode == "snap" && !/^[[:space:]]*$/ {
      if (/^parts:[[:space:]]*(#.*)?$/) { inparts = 1; pind = -1; part = ""; beind = -1; bechild = -1; next }
      if (/^[^[:space:]]/) { inparts = 0; pind = -1; part = ""; beind = -1; bechild = -1 }
      if (inparts) {
        match($0, /^ */); ind = RLENGTH
        if (pind < 0) pind = ind
        if (ind == pind && $0 ~ "^ *[\"" q "]?[A-Za-z0-9_-]+[\"" q "]?:[[:space:]]*(#.*)?$") {
          part = $0
          sub(/^ */, "", part); sub(/:.*$/, "", part); gsub("[\"" q "]", "", part)
          beind = -1; bechild = -1
          next
        }
        if (beind >= 0) {
          if (ind < beind || (ind == beind && $0 !~ /^ *- /)) {
            beind = -1; bechild = -1
          } else if (bechild < 0) {
            bechild = ind
          } else if (ind < bechild) {
            beind = -1; bechild = -1
          }
        }
        if (part != "" && ind == pind + 2 && /^ +build-environment:[[:space:]]*(#.*)?$/) {
          beind = ind; bechild = -1; next
        }
      }
    }
    /CXX_QT_AUTORCC_OPTIONS[[:space:]]*(:|[:?]?=)/ {
      if (mode == "flatpak") {
        counts = ($0 ~ set_re) && (mod == "totaldrop" && envind >= 0)
      } else if (mode == "snap") {
        counts = ($0 ~ set_re) && (part == "totaldrop" && beind >= 0 && ind == bechild)
      } else {
        counts = ($0 ~ set_re)
      }
      v = $0
      sub(/.*CXX_QT_AUTORCC_OPTIONS[[:space:]]*(:|[:?]?=)[[:space:]]*/, "", v)
      sub(/[[:space:]]+#.*$/, "", v)
      gsub("[\"" q "]", "", v)
      sub(/[[:space:]]+$/, "", v)
      print (!counts ? "+" : sec == "" ? "-" : sec) " " v
    }
  ' "$1"
}
# check_rcc FILE SECTIONS: FILE sets it to $rcc, in exactly SECTIONS, and
# sets it to nothing else anywhere.
check_rcc() {
  f=$1 want=$2
  [ -f "$root/$f" ] || { fail "$f: missing"; return 0; }
  got=$(rcc_values "$root/$f")
  secs=$(printf '%s\n' "$got" | cut -d' ' -f1 | grep -v '^+$' | sort -u | tr '\n' ' ' | sed 's/ $//' || true)
  if [ -n "$secs" ]; then
    same "$f (CXX_QT_AUTORCC_OPTIONS set in)" "$secs" "$want"
  else
    fail "$f: CXX_QT_AUTORCC_OPTIONS not set"
  fi
  [ -n "$got" ] || return 0
  # Every value, counted or not ("+").
  while read -r _ v; do
    same "$f (CXX_QT_AUTORCC_OPTIONS)" "$v" "$rcc"
  done <<EOF
$got
EOF
}
check_rcc packaging/debian/rules "-"
check_rcc packaging/rpm/totaldrop.spec "%build %check"
check_rcc packaging/rpm/totaldrop-opensuse.spec "%build %check"
check_rcc packaging/arch/PKGBUILD "build() check()"
check_rcc packaging/alpine/APKBUILD "build() check()"
check_rcc packaging/flatpak/app.totaldrop.TotalDrop.yml "-"
check_rcc packaging/appimage/build.sh "-"
check_rcc flake.nix "-"
check_rcc packaging/snap/snapcraft.yaml "-"

# One license, written the SPDX way: the PKGBUILD's list joined with AND.
license=$(sed -n 's/^License:[[:space:]]*//p' "$root/packaging/rpm/totaldrop.spec" | head -1)
[ -n "$license" ] || fail "packaging/rpm/totaldrop.spec: no License"
suse_license=$(sed -n 's/^License:[[:space:]]*//p' "$root/packaging/rpm/totaldrop-opensuse.spec" | head -1)
same "packaging/rpm/totaldrop-opensuse.spec (License)" "$suse_license" "$license"
# Both RPM specs must ship the exact same file list (normalizing Fedora's
# %{_metainfodir} macro to %{_datadir}/metainfo so they cannot drift).
rpm_files() {
  awk '
    /^%files([[:space:]]|$)/ { in_f = 1; next }
    /^%(prep|build|install|check|description|package|changelog|pre|post|preun|postun)([[:space:]]|$)/ { if (in_f) exit }
    in_f {
      sub(/[[:space:]]+$/, "")
      if ($0 == "" || $0 ~ /^[[:space:]]*#/) next
      gsub(/%\{_metainfodir\}/, "%{_datadir}/metainfo")
      print
    }
  ' "$root/$1"
}
rpm_spec_files=$(rpm_files packaging/rpm/totaldrop.spec)
[ -n "$rpm_spec_files" ] || fail "packaging/rpm/totaldrop.spec: empty %files section"
same "packaging/rpm/totaldrop-opensuse.spec (%files)" \
  "$(rpm_files packaging/rpm/totaldrop-opensuse.spec)" "$rpm_spec_files"
meta_license=$(sed -n 's/.*<project_license>\(.*\)<\/project_license>.*/\1/p' \
  "$root/packaging/linux/app.totaldrop.TotalDrop.metainfo.xml" | head -1)
same "packaging/linux/app.totaldrop.TotalDrop.metainfo.xml (project_license)" "$meta_license" "$license"
arch_license=$(sed -n 's/^license=(\(.*\))[[:space:]]*$/\1/p' "$root/packaging/arch/PKGBUILD" | head -1 |
  awk -v q="'" '{
    n = split($0, a, q)
    for (i = 2; i <= n; i += 2) {
      it = a[i]
      if (it ~ / /) it = "(" it ")"
      out = out (out == "" ? "" : " AND ") it
    }
    print out
  }')
same "packaging/arch/PKGBUILD (license)" "$arch_license" "$license"
if [ -f "$root/$snap" ]; then
  if snap_license=$(yaml_top_scalar license "$root/$snap"); then
    same "$snap (license)" "$snap_license" "$license"
  else
    fail "$snap (license): $snap_license"
  fi
fi
alpine_license=$(sed -n 's/^license="\(.*\)"[[:space:]]*$/\1/p' "$root/packaging/alpine/APKBUILD" | head -1)
same "packaging/alpine/APKBUILD (license)" "$alpine_license" "$license"

[ $status -eq 0 ] && echo "versions agree: $cargo; Rust $rust; Flutter $flutter; Node $node"
exit $status

#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Tests for check-versions.sh: its Node part (docs/surec.md, "Node"), the
# Flatpak build container (#601), the recipes' Qt resource options and
# their one license (#266). Each case copies the files the check reads,
# changes one thing and runs it. A case that should fail must also print
# the message it names, so a failure for another reason does not count.
# The copy sits under a path with a space, as a checkout might.
#
#   packaging/test-check-versions.sh
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

base="$tmp/base copy"
mkdir -p "$base"
(cd "$root" && tar -cf - linux/Cargo.toml rust-toolchain.toml flake.nix flake.lock packaging .github \
  server/rendezvous-worker/package.json server/rendezvous-worker/package-lock.json \
  server/relay-worker/package.json server/relay-worker/package-lock.json \
  server/mail-worker/package.json server/mail-worker/package-lock.json) |
  (cd "$base" && tar -xf -)

# edit FILE SED-SCRIPT: sed -i, the same under GNU and BSD sed.
edit() {
  sed "$2" "$1" > "$1.new"
  mv "$1.new" "$1"
}

# expect pass NAME [COMMANDS]
# expect fail NAME MESSAGE [COMMANDS]
# COMMANDS run in the copy; MESSAGE is a fixed string the check must print.
expect() {
  want=$1 name=$2
  shift 2
  msg=
  if [ "$want" = fail ]; then msg=$1; shift; fi
  rm -rf "$tmp/w"
  cp -R "$base" "$tmp/w"
  (cd "$tmp/w" && eval "${1:-:}")
  if sh "$tmp/w/packaging/check-versions.sh" > "$tmp/out" 2>&1; then got=pass; else got=fail; fi
  if [ "$got" = "$want" ] && { [ -z "$msg" ] || grep -qF -- "$msg" "$tmp/out"; }; then
    echo "ok   $name"
  else
    echo "FAIL $name: wanted $want${msg:+ with \"$msg\"}, got $got"; sed 's/^/     /' "$tmp/out"; failed=1
  fi
}

wf=.github/workflows
pkg=server/rendezvous-worker/package.json
lock=server/rendezvous-worker/package-lock.json
major=$(sed -n 's/^ *node-version: *"\([0-9]*\)".*/\1/p' "$root/$wf/ci.yml" | head -1)
[ -n "$major" ] || { echo "no node-version in $wf/ci.yml" >&2; exit 1; }
next=$((major + 2))
nv="node-version: \"$major\""

expect pass "the repository as it is"

# node-version values.
expect fail "lts/* in one workflow" "node-version 'lts/*'" \
  "edit $wf/site.yml 's|$nv|node-version: lts/*|'"
expect fail "a range (24.x)" "node-version '$major.x'" \
  "edit $wf/site.yml 's|$nv|node-version: $major.x|'"
expect fail "a bare *" "node-version '*'" \
  "edit $wf/site.yml 's|$nv|node-version: \"*\"|'"
expect fail "another major in one workflow" "exactly one major" \
  "edit $wf/deploy.yml 's|$nv|node-version: \"$next\"|'"
expect pass "a full release of the same major, with a comment" \
  "edit $wf/deploy.yml 's|$nv|node-version: $major.11.1 # pinned|'"
expect pass "single quotes" \
  "edit $wf/deploy.yml \"s|$(printf '%s' "$nv" | sed 's/"/\\"/g')|node-version: '$major'|\""
expect pass "trailing spaces" \
  "edit $wf/deploy.yml 's|$nv|node-version: $major   |'"

# setup-node steps and the jobs that run Node.
expect fail "a setup-node step with no node-version" "setup-node step with no node-version" \
  "edit $wf/linux.yml '/$nv/d'"
expect fail "node-version-file instead of node-version" "setup-node step with no node-version" \
  "edit $wf/ci.yml 's|$nv|node-version-file: .nvmrc|'"
expect fail "a quoted uses: with no node-version" "setup-node step with no node-version" \
  "edit $wf/site.yml 's|uses: actions/setup-node@|uses: \"actions/setup-node@|; /$nv/d'"
expect fail "a node-version in another step does not cover a step with none" \
  "setup-node step with no node-version" \
  "edit $wf/site.yml '/$nv/d; s|^\\(      - name: Scripts parse\\)\$|\\1\\
        env:\\
          $nv|'"
expect fail "a job that runs node with no setup-node step" "job 'check' runs Node" \
  "edit $wf/site.yml '/uses: actions\\/setup-node@/d; /^        with:\$/d; /$nv/d'"

# workflow NAME JOB-INDENT STEP-LINE...: a new workflow whose second job,
# after one with setup-node, runs the given steps.
workflow() {
  name=$1 i=$2
  shift 2
  {
    printf 'on: push\njobs:\n'
    printf '%sa:\n%s  runs-on: x\n%s  steps:\n' "$i" "$i" "$i"
    printf '%s    - uses: actions/setup-node@0 # v0\n%s      with:\n%s        %s\n' "$i" "$i" "$i" "$nv"
    printf '%s    - run: node --version\n' "$i"
    printf '%sb: # the second job\n%s  runs-on: x\n%s  steps:\n' "$i" "$i" "$i"
    for l in "$@"; do printf '%s    %s\n' "$i" "$l"; done
  } > "$wf/$name.yml"
}
expect pass "a second job that does not run Node" \
  "workflow x '  ' '- name: check node modules' '  run: echo nodes npmrc'"
expect fail "a second job, after a comment on its key, that runs node" "job 'b' runs Node" \
  "workflow x '  ' '- run: node'"
expect fail "jobs indented by four spaces" "job 'b' runs Node" \
  "workflow x '    ' '- run: npm ci'"
expect fail "node quoted" "job 'b' runs Node" \
  "workflow x '  ' '- run: \"node tools/x.mjs\"'"
expect fail "npm at the end of a line" "job 'b' runs Node" \
  "workflow x '  ' '- run: cd server && npm'"
expect fail "a tool from node_modules/.bin" "job 'b' runs Node" \
  "workflow x '  ' '- run: ./server/relay-worker/node_modules/.bin/wrangler deploy'"
expect fail "a quoted job key" "job 'b' runs Node" \
  "workflow x '  ' '- run: npx wrangler' && edit $wf/x.yml 's|^  b:|  \"b\":|'"

# @types/node.
expect fail "@types/node a major ahead" "package.json (@types/node major)" \
  "edit $pkg 's|\"@types/node\": \"[^0-9\"]*$major\\.|\"@types/node\": \"^$next.|'"
expect fail "@types/node latest" "does not pin one major" \
  "edit $pkg 's|\"@types/node\": \"[^\"]*\"|\"@types/node\": \"latest\"|'"
expect fail "@types/node as an open range" "does not pin one major" \
  "edit $pkg 's|\"@types/node\": \"[^\"]*\"|\"@types/node\": \">=$major\"|'"
expect pass "@types/node with a caret on the same major" \
  "edit $pkg 's|\"@types/node\": \"\\([0-9]\\)|\"@types/node\": \"^\\1|'"
expect fail "the lock file installs another major" "package-lock.json (@types/node major)" \
  "edit $lock '/\"node_modules\\/@types\\/node\": {/,/\"version\"/s|\"version\": \"$major\\.|\"version\": \"$next.|'"
expect fail "@types/node with no lock file" "has no package-lock.json" \
  "rm $lock"
expect pass "an untracked package.json is not read" \
  "git init -q . && git add -A && mkdir -p scratch && printf '{\"devDependencies\":{\"@types/node\":\"^1\"}}\\n' > scratch/package.json"
expect fail "a tracked package.json is read" "scratch/package.json (@types/node major)" \
  "git init -q . && mkdir -p scratch && printf '{\"devDependencies\":{\"@types/node\":\"^1\"}}\\n' > scratch/package.json && git add -A"

expect pass "every node-version and @types/node upgraded together" \
  "for f in $wf/*.yml; do edit \"\$f\" 's|$nv|node-version: \"$next\"|'; done
   for w in rendezvous-worker relay-worker mail-worker; do
     edit server/\$w/package.json 's|\"@types/node\": \"$major\\.|\"@types/node\": \"$next.|'
     edit server/\$w/package-lock.json 's|\"@types/node\": \"$major\\.|\"@types/node\": \"$next.|; /\"node_modules\\/@types\\/node\": {/,/\"version\"/s|\"version\": \"$major\\.|\"version\": \"$next.|'
   done"

# The recipes' Qt resource options (#266).
deb=packaging/debian/rules
spec=packaging/rpm/totaldrop.spec
arch=packaging/arch/PKGBUILD
fp=packaging/flatpak/app.totaldrop.TotalDrop.yml
meta=packaging/linux/app.totaldrop.TotalDrop.metainfo.xml
expect fail "debian/rules without them" "$deb: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $deb '/CXX_QT_AUTORCC_OPTIONS/d'"
expect fail "only a comment names them" "$deb: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $deb 's|^export CXX_QT_AUTORCC_OPTIONS|# export CXX_QT_AUTORCC_OPTIONS|'"
expect fail "the Flatpak without them" "$fp: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $fp '/CXX_QT_AUTORCC_OPTIONS/d'"
expect fail "the spec's %check without them" "$spec (CXX_QT_AUTORCC_OPTIONS set in)" \
  "edit $spec '/^%check/,/^%files/{/CXX_QT_AUTORCC_OPTIONS/d;}'"
expect fail "the PKGBUILD's build() without them" "$arch (CXX_QT_AUTORCC_OPTIONS set in)" \
  "edit $arch '/^build()/,/^}/{/CXX_QT_AUTORCC_OPTIONS/d;}'"
expect fail "the PKGBUILD sets them in package() as well" "$arch (CXX_QT_AUTORCC_OPTIONS set in)" \
  "edit $arch 's|^package() {|&\\
  export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd|'"
expect fail "another value in one place" "$spec (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $spec '/^%check/,/^%files/s|--no-zstd|--no-compress|'"
expect fail "a PKGBUILD variable that is not exported" "$arch: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $arch 's|export CXX_QT_AUTORCC_OPTIONS|CXX_QT_AUTORCC_OPTIONS|'"
expect fail "a make variable that is not exported" "$deb: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $deb 's|^export CXX_QT_AUTORCC_OPTIONS|CXX_QT_AUTORCC_OPTIONS|'"
expect fail "the spec's %build sets a variable it does not export" "$spec (CXX_QT_AUTORCC_OPTIONS set in)" \
  "edit $spec '/^%build/,/^%install/s|export CXX_QT_AUTORCC_OPTIONS|CXX_QT_AUTORCC_OPTIONS|'"
expect fail "the Flatpak sets them for the rust module only" "$fp: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $fp '/CXX_QT_AUTORCC_OPTIONS/d'
   edit $fp 's|^  - name: rust$|&\\
    build-options:\\
      env:\\
        CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd|'"
expect fail "another value in the Flatpak" "$fp (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $fp 's|CXX_QT_AUTORCC_OPTIONS: .*|CXX_QT_AUTORCC_OPTIONS: --no-zstd|'"
expect pass "a quoted value" \
  "edit $arch 's|=--format-version:1:--no-zstd|=\"--format-version:1:--no-zstd\"|'"
expect pass "a single-quoted value with a comment after it" \
  "edit $arch \"s|=--format-version:1:--no-zstd|='--format-version:1:--no-zstd' # #252|\""
expect pass "make's :=" \
  "edit $deb 's|^export CXX_QT_AUTORCC_OPTIONS =|export CXX_QT_AUTORCC_OPTIONS :=|'"
expect fail "make's ?=, which lets the environment win" "$deb: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $deb 's|^export CXX_QT_AUTORCC_OPTIONS =|export CXX_QT_AUTORCC_OPTIONS ?=|'"
expect fail "make's spaced form in the PKGBUILD" "$arch: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $arch 's|export CXX_QT_AUTORCC_OPTIONS=|export CXX_QT_AUTORCC_OPTIONS = |'"
expect fail "the Flatpak key under build-options, not env" "$fp: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $fp 's|^        CXX_QT_AUTORCC_OPTIONS:|      CXX_QT_AUTORCC_OPTIONS:|'"
expect fail "the Flatpak key in an env: on the module, not under build-options" "$fp: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $fp '/CXX_QT_AUTORCC_OPTIONS/d'
   edit $fp 's|^    build-commands:|    env:\\
      CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd\\
&|'"
expect fail "the Flatpak key for one architecture only" "$fp: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $fp '/CXX_QT_AUTORCC_OPTIONS/d'
   edit $fp 's|^      env:$|      arch:\\
        x86_64:\\
          env:\\
            CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd\\
&|'"
expect fail "a per-arch Flatpak value that overrides the common one" "$fp (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $fp 's|^      env:$|      arch:\\
        x86_64:\\
          env:\\
            CXX_QT_AUTORCC_OPTIONS: --no-zstd\\
&|'"
expect fail "a plain variable with another value next to the export" "$arch (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $arch 's|^  cargo build|  CXX_QT_AUTORCC_OPTIONS=--no-zstd\\
&|'"
expect fail "the Flatpak key in a module nested in totaldrop" "$fp: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $fp '/CXX_QT_AUTORCC_OPTIONS/d'
   edit $fp 's|^    build-commands:|    modules:\\
      - name: nested\\
        build-options:\\
          env:\\
            CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd\\
&|'"

# One license.
flake=flake.nix
snap=packaging/snap/snapcraft.yaml
alpine_pkg=packaging/alpine/APKBUILD
expect fail "the metainfo with only the GPL" "$meta (project_license)" \
  "edit $meta 's|<project_license>.*</project_license>|<project_license>GPL-3.0-or-later</project_license>|'"
expect fail "the PKGBUILD with another license" "$arch (license)" \
  "edit $arch \"s|'MIT OR Apache-2.0'|'MIT'|\""
expect fail "the Snap with only the GPL" "$snap (license)" \
  "edit $snap 's|^license:.*|license: GPL-3.0-or-later|'"
expect fail "the APKBUILD with another license" "$alpine_pkg (license)" \
  "edit $alpine_pkg 's|MIT OR Apache-2.0|MIT|'"
expect pass "a license added everywhere" \
  "edit $spec 's|^License:.*|& AND OFL-1.1|'
   edit packaging/rpm/totaldrop-opensuse.spec 's|^License:.*|& AND OFL-1.1|'
   edit $meta 's|</project_license>| AND OFL-1.1&|'
   edit $arch \"s|'MIT OR Apache-2.0')|'MIT OR Apache-2.0' 'OFL-1.1')|\"
   edit $snap 's|^license:.*|& AND OFL-1.1|'
   edit $alpine_pkg 's|^license=\"\\(.*\\)\"\$|license=\"\\1 AND OFL-1.1\"|'"

# Snap recipe checks (#762).
expect fail "Snap version ahead of linux/Cargo.toml" "$snap (version)" \
  "edit $snap 's|^version:.*|version: \"9.9.9\"|'"
expect fail "Snap version with # inside quotes" "$snap (version)" \
  "edit $snap 's|^version:.*|version: \"0.3.0-beta.7#evil\"|'"
expect fail "Snap version with mismatched quotes" "$snap (version): malformed quoted value" \
  "edit $snap \"s|^version:.*|version: \\\"0.3.0-beta.7'|\""
expect fail "Snap duplicate top-level version key" "$snap (version): duplicate key" \
  "printf 'version: \"9.9.9\"\\n' >> $snap"
expect fail "Snap grade stable on pre-1.0 version" "$snap (grade)" \
  "edit $snap 's|^grade:.*|grade: stable|'"
expect fail "Snap grade devel on 1.0.0 stable release" "$snap (grade)" \
  "edit linux/Cargo.toml 's|^version = \".*\"|version = \"1.0.0\"|'
   edit $arch 's|^_ver=.*|_ver=1.0.0|'
   edit $alpine_pkg 's|^_ver=.*|_ver=1.0.0|'
   edit $alpine_pkg 's|^pkgver=.*|pkgver=1.0.0|'
   edit $spec 's|^%global upstream_version .*|%global upstream_version 1.0.0|'
   edit $spec 's|^Version:.*|Version:        1.0.0|'
   edit packaging/rpm/totaldrop-opensuse.spec 's|^%global upstream_version .*|%global upstream_version 1.0.0|'
   edit packaging/rpm/totaldrop-opensuse.spec 's|^Version:.*|Version:        1.0.0|'
   edit packaging/debian/changelog '1s|([^)]*)|(1.0.0-1)|'
   edit $meta 's|<release version=\"[^\"]*\"|<release version=\"1.0.0\"|'
   edit $snap 's|^version:.*|version: \"1.0.0\"|'"
expect pass "Snap grade stable on 1.0.0 stable release" \
  "edit linux/Cargo.toml 's|^version = \".*\"|version = \"1.0.0\"|'
   edit $arch 's|^_ver=.*|_ver=1.0.0|'
   edit $alpine_pkg 's|^_ver=.*|_ver=1.0.0|'
   edit $alpine_pkg 's|^pkgver=.*|pkgver=1.0.0|'
   edit $spec 's|^%global upstream_version .*|%global upstream_version 1.0.0|'
   edit $spec 's|^Version:.*|Version:        1.0.0|'
   edit packaging/rpm/totaldrop-opensuse.spec 's|^%global upstream_version .*|%global upstream_version 1.0.0|'
   edit packaging/rpm/totaldrop-opensuse.spec 's|^Version:.*|Version:        1.0.0|'
   edit packaging/debian/changelog '1s|([^)]*)|(1.0.0-1)|'
   edit $meta 's|<release version=\"[^\"]*\"|<release version=\"1.0.0\"|'
   edit $snap 's|^version:.*|version: \"1.0.0\"|'
   edit $snap 's|^grade:.*|grade: stable|'"
expect fail "Snap license with # inside quotes" "$snap (license)" \
  "edit $snap 's|^license:.*|license: \"GPL-3.0-or-later AND (MIT OR Apache-2.0)#evil\"|'"
expect fail "Snap Rust version ahead of rust-toolchain.toml" "$snap (Rust)" \
  "edit $snap 's|rust_ver=\"[^\"]*\"|rust_ver=\"1.0.0\"|'"
expect fail "Snap second non-semver rust_ver override" "$snap (Rust)" \
  "edit $snap 's|rust_ver=\"[^\"]*\"|&\\
      rust_ver=nightly|'"
expect fail "Snap without a Rust pin" "$snap: no Rust pin found" \
  "edit $snap '/rust_ver=/d'"
expect fail "Snap x86_64 Rust sha256 mismatch with Flatpak" "$snap (Rust x86_64 sha256)" \
  "edit $snap '/x86_64)/,/;;/s|sum=\"[^\"]*\"|sum=\"0000000000000000000000000000000000000000000000000000000000000000\"|'"
expect fail "Snap aarch64 Rust sha256 mismatch with Flatpak" "$snap (Rust aarch64 sha256)" \
  "edit $snap '/aarch64)/,/;;/s|sum=\"[^\"]*\"|sum=\"0000000000000000000000000000000000000000000000000000000000000000\"|'"
expect fail "Snap duplicate sum= inside x86_64 arm" "$snap (Rust x86_64 sha256)" \
  "edit $snap '/x86_64)/,/;;/s|sum=\"[^\"]*\"|&\\
          sum=\"0000000000000000000000000000000000000000000000000000000000000000\"|'"
expect fail "Snap sum= override after esac" "$snap (Rust sha256): unexpected sum=" \
  "edit $snap 's|^      esac\$|&\\
      sum=\"0000000000000000000000000000000000000000000000000000000000000000\"|'"
expect pass "Flatpak quoted Rust sha256 matches Snap" \
  "edit $fp '/static\\.rust-lang\\.org\\/dist\\/rust-/,/sha256:/s|sha256:[[:space:]]*\\([0-9a-f]\\{64\\}\\)|sha256: \"\\1\"|'"
expect fail "Snap without CXX_QT_AUTORCC_OPTIONS" "$snap: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $snap '/CXX_QT_AUTORCC_OPTIONS/d'"
expect fail "Snap with another CXX_QT_AUTORCC_OPTIONS value" "$snap (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $snap 's|CXX_QT_AUTORCC_OPTIONS: .*|CXX_QT_AUTORCC_OPTIONS: --no-zstd|'"
expect fail "Snap CXX_QT_AUTORCC_OPTIONS in rust part only" "$snap: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $snap '/CXX_QT_AUTORCC_OPTIONS/d'
   edit $snap 's|^  rust:\$|&\\
    build-environment:\\
      - CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd|'"
expect fail "Snap CXX_QT_AUTORCC_OPTIONS misaligned outside build-environment" "$snap: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $snap '/CXX_QT_AUTORCC_OPTIONS/d'
   edit $snap 's|^    override-build: |    - CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd\\
&|'"
expect fail "Snap CXX_QT_AUTORCC_OPTIONS under another key outside build-environment" "$snap: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $snap '/CXX_QT_AUTORCC_OPTIONS/d'
   edit $snap 's|^    prime:\$|    env:\\
      - CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd\\
&|'"
expect fail "Snap CXX_QT_AUTORCC_OPTIONS over-indented inside multiline scalar" "$snap: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $snap 's#^      - CXX_QT_AUTORCC_OPTIONS:.*#      - DUMMY_TEXT: |\\
          - CXX_QT_AUTORCC_OPTIONS: --format-version:1:--no-zstd#'"
expect fail "Snap CXX_QT_AUTORCC_OPTIONS with tab after dash" "$snap: CXX_QT_AUTORCC_OPTIONS not set" \
  "tab=\$(printf '\\t'); edit $snap \"s|^      - CXX_QT_AUTORCC_OPTIONS:|      -\${tab}CXX_QT_AUTORCC_OPTIONS:|\""
expect fail "Snap override-build setting another CXX_QT_AUTORCC_OPTIONS value" "$snap (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $snap 's|^      cargo build|      export CXX_QT_AUTORCC_OPTIONS=--no-zstd\\
&|'"

# Nix Flake checks (#762).
expect fail "flake.nix without build env CXX_QT_AUTORCC_OPTIONS (devShell alone does not count)" \
  "$flake: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $flake '/^[[:space:]]*CXX_QT_AUTORCC_OPTIONS =/d'"
expect fail "flake.nix CXX_QT_AUTORCC_OPTIONS moved from totaldrop to totaldrop-cli" \
  "$flake: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $flake '/^[[:space:]]*CXX_QT_AUTORCC_OPTIONS =/d'
   edit $flake 's|^          totaldrop-cli = rustPlatform\\.buildRustPackage {|&\\
            env = {\\
              CXX_QT_AUTORCC_OPTIONS = \"--format-version:1:--no-zstd\";\\
            };|'"
expect fail "flake.nix CXX_QT_AUTORCC_OPTIONS moved to devShells.default attr" \
  "$flake: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $flake '/^[[:space:]]*CXX_QT_AUTORCC_OPTIONS =/d'
   edit $flake 's|^          default = pkgs\\.mkShell {|&\\
            CXX_QT_AUTORCC_OPTIONS = \"--format-version:1:--no-zstd\";|'"
expect fail "flake.nix unexported CXX_QT_AUTORCC_OPTIONS in shellHook alone" \
  "$flake: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $flake '/^[[:space:]]*CXX_QT_AUTORCC_OPTIONS =/d'
   edit $flake 's|export CXX_QT_AUTORCC_OPTIONS=|CXX_QT_AUTORCC_OPTIONS=|'"
expect fail "flake.nix CXX_QT_AUTORCC_OPTIONS wrapped in single-line block comment" \
  "$flake: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $flake 's|CXX_QT_AUTORCC_OPTIONS = \"[^\"]*\";|/* & */|'"
expect fail "flake.nix CXX_QT_AUTORCC_OPTIONS wrapped in multi-line block comment" \
  "$flake: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit $flake 's|CXX_QT_AUTORCC_OPTIONS = \"[^\"]*\";|/*\\
              &\\
              */|'"
expect fail "flake.nix build env with another CXX_QT_AUTORCC_OPTIONS value" \
  "$flake (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $flake 's|CXX_QT_AUTORCC_OPTIONS = \"[^\"]*\";|CXX_QT_AUTORCC_OPTIONS = \"--no-zstd\";|'"
expect fail "flake.nix devShell export with another CXX_QT_AUTORCC_OPTIONS value" \
  "$flake (CXX_QT_AUTORCC_OPTIONS)" \
  "edit $flake 's|export CXX_QT_AUTORCC_OPTIONS=\"[^\"]*\"|export CXX_QT_AUTORCC_OPTIONS=\"--no-zstd\"|'"
expect fail "flake.nix not reading linux/Cargo.toml" \
  "$flake: must read version and toolchain from ./linux/Cargo.toml" \
  "edit $flake 's|builtins\\.readFile \\./linux/Cargo\\.toml|builtins.readFile ./other.toml|'"
expect fail "flake.nix commented-out readFile linux/Cargo.toml with hardcoded desktopVersion" \
  "$flake: must read version and toolchain from ./linux/Cargo.toml" \
  "edit $flake 's|^      linuxCargo =|# &|'
   edit $flake 's|^      desktopVersion =.*|      desktopVersion = \"9.9.9\";|'"
expect fail "flake.nix hardcoded desktopVersion" \
  "$flake: version must be read from Cargo.toml, not hardcoded" \
  "edit $flake 's|^      desktopVersion =.*|      desktopVersion = \"9.9.9\";|'"
expect fail "flake.nix not reading rust-toolchain.toml" \
  "$flake: must read version and toolchain from ./rust-toolchain.toml" \
  "edit $flake 's|builtins\\.readFile \\./rust-toolchain\\.toml|builtins.readFile ./other.toml|'"
expect fail "flake.nix with a hardcoded version" \
  "$flake: version must be read from Cargo.toml, not hardcoded" \
  "edit $flake 's|version = desktopVersion;|version = \"0.3.0-beta.7\";|'"
expect fail "flake.nix with a hardcoded multiline string version" \
  "$flake: version must be read from Cargo.toml, not hardcoded" \
  "edit $flake \"s|version = desktopVersion;|version = ''9.9.9'';|\""
expect fail "flake.nix with an inline hardcoded version" \
  "$flake: version must be read from Cargo.toml, not hardcoded" \
  "edit $flake 's|pname = \"totaldrop\";|pname = \"totaldrop\"; version = \"9.9.9\";|'"

# Alpine APKBUILD version, CXX_QT_AUTORCC_OPTIONS, base digest and rustup pins (#783).
expect fail "APKBUILD _ver mismatch" "$alpine_pkg (_ver)" \
  "edit $alpine_pkg 's|^_ver=.*|_ver=9.9.9|'"
expect fail "APKBUILD pkgver mismatch" "$alpine_pkg (pkgver)" \
  "edit $alpine_pkg 's|^pkgver=.*|pkgver=9.9.9|'"
expect fail "APKBUILD build() without CXX_QT_AUTORCC_OPTIONS" "$alpine_pkg (CXX_QT_AUTORCC_OPTIONS set in)" \
  "edit $alpine_pkg '/^build()/,/^}/{/CXX_QT_AUTORCC_OPTIONS/d;}'"
expect fail "APKBUILD check() without CXX_QT_AUTORCC_OPTIONS" "$alpine_pkg (CXX_QT_AUTORCC_OPTIONS set in)" \
  "edit $alpine_pkg '/^check()/,/^}/{/CXX_QT_AUTORCC_OPTIONS/d;}'"
expect fail "alpine-cross.Dockerfile digest drift" "packaging/containers/alpine-cross.Dockerfile (base)" \
  "edit packaging/containers/alpine-cross.Dockerfile 's|@sha256:[0-9a-f]*|@sha256:0000000000000000000000000000000000000000000000000000000000000000|'"
expect fail "alpine.Dockerfile without @sha256 digest" "must pin a @sha256 digest" \
  "edit packaging/containers/alpine.Dockerfile 's|@sha256:[0-9a-f]*||'
   edit packaging/containers/alpine-cross.Dockerfile 's|@sha256:[0-9a-f]*||'"
expect fail "alpine.Dockerfile Rust pin mismatch" "packaging/containers/alpine.Dockerfile (Rust)" \
  "edit packaging/containers/alpine.Dockerfile 's|--default-toolchain [0-9.]*|--default-toolchain 1.0.0|'"
expect fail "alpine-cross.Dockerfile Rust pin mismatch" "packaging/containers/alpine-cross.Dockerfile (Rust)" \
  "edit packaging/containers/alpine-cross.Dockerfile 's|--default-toolchain [0-9.]*|--default-toolchain 1.0.0|'"
expect fail "alpine.Dockerfile RUSTUP_VERSION drift" "packaging/containers/alpine.Dockerfile (RUSTUP_VERSION)" \
  "edit packaging/containers/alpine.Dockerfile 's|^ARG RUSTUP_VERSION=.*|ARG RUSTUP_VERSION=1.0.0|'
   edit packaging/containers/alpine-cross.Dockerfile 's|^ARG RUSTUP_VERSION=.*|ARG RUSTUP_VERSION=1.0.0|'"
expect fail "alpine-cross.Dockerfile RUSTUP_SHA256 drift" "packaging/containers/alpine-cross.Dockerfile (RUSTUP_* ARGs)" \
  "edit packaging/containers/alpine-cross.Dockerfile 's|^ARG RUSTUP_SHA256_X86_64=.*|ARG RUSTUP_SHA256_X86_64=0000|'"

# #450: package install scripts never run in CI. Each case names the line
# it breaks, so the check must find that very line.
line=$(grep -n 'npm ci --ignore-scripts --prefix server/relay-worker' "$root/$wf/server.yml" | cut -d: -f1)
last=$(($(wc -l < "$root/$wf/server.yml") + 1))
expect fail "npm ci without --ignore-scripts" "$wf/server.yml:$line: npm installs without --ignore-scripts" \
  "edit $wf/server.yml 's|npm ci --ignore-scripts --prefix server/relay-worker|npm ci --prefix server/relay-worker|'"
expect fail "a bare npm install" "$wf/server.yml:$last: npm installs without --ignore-scripts" \
  "printf '      - run: npm install\\n' >> $wf/server.yml"
expect fail "the prefix before the command" "$wf/server.yml:$last: npm installs without --ignore-scripts" \
  "printf '      - run: npm --prefix x ci && echo\\n' >> $wf/server.yml"
expect fail "the flag turned off" "$wf/server.yml:$last: npm installs without --ignore-scripts" \
  "printf '      - run: npm ci --ignore-scripts=false\\n' >> $wf/server.yml"
expect fail "the flag only in a comment" "$wf/server.yml:$last: npm installs without --ignore-scripts" \
  "printf '      - run: npm ci # --ignore-scripts\\n' >> $wf/server.yml"
expect fail "yarn" "$wf/server.yml:$last: pnpm and yarn are not used here" \
  "printf '      - run: yarn install\\n' >> $wf/server.yml"
expect pass "a comment that mentions npm ci" \
  "printf '      # npm ci runs above\\n' >> $wf/server.yml"

# #601: the Flatpak build container image in packaging/containers/flatpak.Dockerfile
# pins a @sha256 digest, matches .github/workflows/linux.yml, and carries the
# kde-<runtime-version> tag from packaging/flatpak/app.totaldrop.TotalDrop.yml.
fp_df=packaging/containers/flatpak.Dockerfile
fp_rt=$(sed -n 's/^runtime-version: *"\([^"]*\)".*/\1/p' "$root/$fp" | head -1)
[ -n "$fp_rt" ] || { echo "no runtime-version in $fp" >&2; exit 1; }
fp_next="${fp_rt%.*}.$(( ${fp_rt#*.} + 1 ))"
other_sum=0000000000000000000000000000000000000000000000000000000000000000
expect fail "Flatpak Dockerfile digest ahead of linux.yml" \
  ".github/workflows/linux.yml (flatpak container)" \
  "edit $fp_df 's|@sha256:[0-9a-f]*|@sha256:$other_sum|'"
expect fail "linux.yml Flatpak container digest ahead of Dockerfile" \
  ".github/workflows/linux.yml (flatpak container)" \
  "edit $wf/linux.yml 's|\(flatpak-github-actions:kde-[^@]*\)@sha256:[0-9a-f]*|\1@sha256:$other_sum|'"
expect fail "linux.yml flatpak job without container image" \
  ".github/workflows/linux.yml (flatpak container)" \
  "edit $wf/linux.yml '/flatpak-github-actions:/d'"
expect fail "Flatpak container image without a @sha256 digest" \
  "$fp_df: image 'ghcr.io/flathub-infra/flatpak-github-actions:kde-$fp_rt' must pin a @sha256 digest" \
  "edit $fp_df 's|@sha256:[0-9a-f]*||'
   edit $wf/linux.yml 's|\(flatpak-github-actions:kde-[^@]*\)@sha256:[0-9a-f]*|\1|'"
expect fail "Flatpak container image with a truncated @sha256 digest" \
  "must pin a @sha256 digest" \
  "edit $fp_df 's|@sha256:[0-9a-f]*|@sha256:deadbeef|'
   edit $wf/linux.yml 's|\(flatpak-github-actions:kde-[^@]*\)@sha256:[0-9a-f]*|\1@sha256:deadbeef|'"
expect fail "Flatpak container kde tag ahead of manifest runtime-version" \
  "$fp_df (tag) says 'kde-$fp_next', expected 'kde-$fp_rt'" \
  "edit $fp_df 's|:kde-$fp_rt@|:kde-$fp_next@|'
   edit $wf/linux.yml 's|:kde-$fp_rt@|:kde-$fp_next@|'"
expect fail "manifest runtime-version ahead of Flatpak container kde tag" \
  "$fp_df (tag) says 'kde-$fp_rt', expected 'kde-$fp_next'" \
  "edit $fp 's|^runtime-version:.*|runtime-version: \"$fp_next\"|'"
expect fail "Flatpak Dockerfile without its FROM line" \
  "no flatpak-github-actions FROM in $fp_df" \
  "edit $fp_df '/^FROM /d'"
expect fail "missing Flatpak Dockerfile" \
  "no flatpak-github-actions FROM in $fp_df" \
  "rm $fp_df"
expect fail "Flatpak manifest without runtime-version" \
  "no runtime-version in $fp" \
  "edit $fp '/^runtime-version:/d'"
fp_img=$(sed -n 's/^FROM //p' "$root/$fp_df" | head -1)
expect pass "Flatpak runtime-version, Dockerfile and linux.yml upgraded together" \
  "edit $fp 's|^runtime-version:.*|runtime-version: \"$fp_next\"|'
   edit $fp_df 's|:kde-$fp_rt@sha256:[0-9a-f]*|:kde-$fp_next@sha256:$other_sum|'
   edit $wf/linux.yml 's|:kde-$fp_rt@sha256:[0-9a-f]*|:kde-$fp_next@sha256:$other_sum|'"
expect pass "shorthand scalar container: on the flatpak job in linux.yml" \
  "edit $wf/linux.yml 's|^    container:\$|    container: $fp_img # scalar|; /^      image:/d; /^      options:/d'"
expect pass "an inline comment on container: in linux.yml" \
  "edit $wf/linux.yml 's|^    container:\$|    container: # Flathub image|'"
expect fail "a quoted job after flatpak with its own container does not cover flatpak" \
  ".github/workflows/linux.yml (flatpak container)" \
  "edit $wf/linux.yml '/^    container:\$/d; /^      image:/d; /^      options:/d'
   printf '  \"after\":\\n    runs-on: ubuntu-latest\\n    container:\\n      image: %s\\n    steps:\\n      - run: true\\n' '$fp_img' >> $wf/linux.yml"
expect fail "an extra @ in the Flatpak container tag before @sha256:" \
  "$fp_df (tag) says 'kde-$fp_rt@extra', expected 'kde-$fp_rt'" \
  "edit $fp_df 's|:kde-$fp_rt@sha256:|:kde-$fp_rt@extra@sha256:|'
   edit $wf/linux.yml 's|:kde-$fp_rt@sha256:|:kde-$fp_rt@extra@sha256:|'"
expect fail "arch.Dockerfile without a @sha256 digest" \
  "must pin a @sha256 digest" \
  "edit packaging/containers/arch.Dockerfile 's|@sha256:[0-9a-f]*||'
   edit packaging/containers/arch-cross.Dockerfile 's|@sha256:[0-9a-f]*||'"
expect fail "arch-cross.Dockerfile base digest drift" \
  "packaging/containers/arch-cross.Dockerfile (base)" \
  "edit packaging/containers/arch-cross.Dockerfile 's|@sha256:[0-9a-f]*|@sha256:$other_sum|'"
expect fail "arch-cross.Dockerfile Rust pin drift" \
  "packaging/containers/arch-cross.Dockerfile (Rust)" \
  "edit packaging/containers/arch-cross.Dockerfile 's|toolchain install [0-9.]*|toolchain install 1.0.0|'"

# #761: AppImage container base digest, Rust/RUSTUP pins, runtime tag/sha256, and rcc options.
ai_df=packaging/containers/appimage.Dockerfile
expect fail "appimage.Dockerfile Debian base digest drift" \
  "$ai_df (base)" \
  "edit $ai_df 's|@sha256:[0-9a-f]*|@sha256:$other_sum|'"
expect fail "appimage.Dockerfile Rust pin drift" \
  "$ai_df (Rust)" \
  "edit $ai_df 's|--default-toolchain [0-9.]*|--default-toolchain 9.99.9|g'"
expect fail "appimage.Dockerfile RUSTUP_VERSION drift" \
  "$ai_df (RUSTUP_* ARGs)" \
  "edit $ai_df 's|^ARG RUSTUP_VERSION=.*|ARG RUSTUP_VERSION=0.0.1|'"
expect fail "appimage.Dockerfile moving continuous runtime tag" \
  "APPIMAGE_RUNTIME_VERSION 'continuous' must be a fixed YYYYMMDD release tag" \
  "edit $ai_df 's|^ARG APPIMAGE_RUNTIME_VERSION=.*|ARG APPIMAGE_RUNTIME_VERSION=continuous|'"
expect fail "appimage.Dockerfile truncated runtime sha256" \
  "APPIMAGE_RUNTIME_SHA256_X86_64 must be a 64-hex sha256" \
  "edit $ai_df 's|^ARG APPIMAGE_RUNTIME_SHA256_X86_64=.*|ARG APPIMAGE_RUNTIME_SHA256_X86_64=deadbeef|'"
expect fail "appimage/build.sh without CXX_QT_AUTORCC_OPTIONS" \
  "packaging/appimage/build.sh: CXX_QT_AUTORCC_OPTIONS not set" \
  "edit packaging/appimage/build.sh '/CXX_QT_AUTORCC_OPTIONS/d'"
expect fail "linux.yml AppImage smoke-test image without @sha256 digest" \
  "smoke-test image 'ubuntu:22.04' must pin a @sha256 digest" \
  "edit $wf/linux.yml 's|ubuntu:22.04@sha256:[0-9a-f]*|ubuntu:22.04|'"
expect fail "linux.yml AppImage smoke-test image with truncated @sha256 digest" \
  "smoke-test image 'fedora:44@sha256:deadbeef' must pin a @sha256 digest" \
  "edit $wf/linux.yml 's|fedora:44@sha256:[0-9a-f]*|fedora:44@sha256:deadbeef|'"
expect fail "linux.yml AppImage smoke-test image with glob wildcard is not expanded" \
  "smoke-test image 'ubuntu:*' must pin a @sha256 digest" \
  ": > ubuntu:matched && edit $wf/linux.yml 's|ubuntu:22.04@sha256:[0-9a-f]*|ubuntu:*|'"
expect fail "linux.yml smoke step: stray unpinned docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker run --rm ubuntu:22.04 true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: two docker runs on one line with unpinned first" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker run --rm ubuntu:22.04 true \\&\\& docker run --rm \"\$img\" true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: trailing # comment cannot mask unpinned docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker run --rm ubuntu:22.04 true # docker run --rm \"\$img\"\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: unpinned docker container run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker container run --rm ubuntu:22.04 true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: unpinned docker --debug run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker --debug run --rm ubuntu:22.04 true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: &> redirection before docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|\\&>/dev/null docker run --rm ubuntu:22.04 true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: &> redirection between docker and run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker \\&>/dev/null run --rm ubuntu:22.04 true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: brace group around docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|{ docker run --rm ubuntu:22.04 true; }\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: while docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|while docker run --rm ubuntu:22.04 true; do break; done\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: until docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|until docker run --rm ubuntu:22.04 true; do break; done\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: time -p docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|time -p docker run --rm ubuntu:22.04 true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: double-quoted command substitution" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|x=\"\$(docker run --rm ubuntu:22.04 true)\"\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: double-quoted backticks" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|x=\"\`docker run --rm ubuntu:22.04 true\`\"\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: docker create" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker create ubuntu:22.04\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: docker pull" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|docker pull ubuntu:22.04\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: podman run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|podman run --rm ubuntu:22.04 true\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: alias for docker" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|alias d=docker\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: docker run with --network-alias \$img" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|^            docker run --rm \\\\\$|            docker run --rm --network-alias \"\$img\" ubuntu:22.04 \\\\|'"
expect fail "linux.yml smoke step: img reassigned before docker run" \
  "img may only be bound by" \
  "edit $wf/linux.yml 's|^            docker run --rm \\\\\$|            img=ubuntu:22.04; docker run --rm \\\\|'"
expect fail "linux.yml smoke step: img read from stdin" \
  "img may only be bound by" \
  "edit $wf/linux.yml 's|echo \"=== Smoke test on|read -r img; echo \"=== Smoke test on|'"
expect fail "linux.yml smoke step: \${img:-default} expansion" \
  "img may only be bound by" \
  "edit $wf/linux.yml 's|Smoke test on \$img|Smoke test on \${img:-x}|'"
expect fail "linux.yml smoke step: second for img in loop" \
  "expected exactly one \"for img in\" line" \
  "edit $wf/linux.yml 's|for img in \\\\|for img in x; do\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: run: not a plain block scalar" \
  "run: must be a plain | block scalar" \
  "edit $wf/linux.yml '/Cross-distro AppImage and portable smoke tests/,/run: |/s/run: |\$/run: |-/'"
expect pass "linux.yml smoke step: extra -e variable keeps the canonical shape" \
  "edit $wf/linux.yml 's|^              -e \"EXPECTED_CLI_VER=\$cli_ver\" \\\\\$|              -e \"EXPECTED_CLI_VER=\$cli_ver\" -e \"EXTRA_VAR=\$cli_ver\" \\\\|'"

expect pass "linux.yml smoke step: fully qualified docker.io image in the list" \
  "edit $wf/linux.yml 's|ubuntu:22.04@sha256:|docker.io/library/ubuntu:22.04@sha256:|'"
expect pass "linux.yml smoke step: comment line mentioning docker and img" \
  "edit $wf/linux.yml 's|^          for img in \\\\$|          # each img runs in a docker container\\
          for img in \\\\|'"
expect pass "linux.yml smoke step: \${img} as the image" \
  "edit $wf/linux.yml 's|:/pkg:ro\" \"\$img\" sh -euc|:/pkg:ro\" \"\${img}\" sh -euc|'"
expect fail "linux.yml smoke step: buildah from an unpinned image" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|buildah from archlinux:latest\\
          for img in \\\\|'"
expect fail "linux.yml smoke step: comment continuation cannot hide docker run" \
  "non-canonical container invocation" \
  "edit $wf/linux.yml 's|for img in \\\\|true \\\\\\
          # docker run --rm ubuntu:22.04 true\\
          for img in \\\\|'"

# #727: Debian cross and Linux CLI containers share debian.Dockerfile's pinned
# base digest, RUSTUP_* ARGs, and pinned Rust version.
for df in debian-cross cli-linux; do
  expect fail "$df.Dockerfile Debian base digest drift" \
    "packaging/containers/$df.Dockerfile (base)" \
    "edit packaging/containers/$df.Dockerfile 's|@sha256:[0-9a-f]*|@sha256:$other_sum|'"
done

# #758: openSUSE spec version/license/rcc and Fedora-cross/openSUSE container pins.
suse_spec=packaging/rpm/totaldrop-opensuse.spec
expect fail "openSUSE spec Version drift" "$suse_spec (Version)" \
  "edit $suse_spec 's|^Version:.*|Version:        0.0.1|'"
expect fail "openSUSE spec upstream_version drift" "$suse_spec (upstream_version)" \
  "edit $suse_spec 's|^%global upstream_version.*|%global upstream_version 0.0.1|'"
expect fail "openSUSE spec License drift" "$suse_spec (License)" \
  "edit $suse_spec 's|^License:.*|License:        GPL-3.0-or-later|'"
expect fail "openSUSE spec %check without CXX_QT_AUTORCC_OPTIONS" \
  "$suse_spec (CXX_QT_AUTORCC_OPTIONS set in)" \
  "edit $suse_spec '/^%check/,/^%files/{/CXX_QT_AUTORCC_OPTIONS/d;}'"
expect fail "fedora.Dockerfile without a @sha256 digest" \
  "must pin a @sha256 digest" \
  "edit packaging/containers/fedora.Dockerfile 's|@sha256:[0-9a-f]*||'
   edit packaging/containers/fedora-cross.Dockerfile 's|@sha256:[0-9a-f]*||'"
expect fail "fedora-cross.Dockerfile base digest drift" \
  "packaging/containers/fedora-cross.Dockerfile (base)" \
  "edit packaging/containers/fedora-cross.Dockerfile 's|@sha256:[0-9a-f]*|@sha256:$other_sum|'"
expect fail "opensuse.Dockerfile without a @sha256 digest" \
  "must pin a @sha256 digest" \
  "edit packaging/containers/opensuse.Dockerfile 's|@sha256:[0-9a-f]*||'"
expect fail "opensuse-cross.Dockerfile base digest drift" \
  "packaging/containers/opensuse-cross.Dockerfile (base)" \
  "edit packaging/containers/opensuse-cross.Dockerfile 's|@sha256:[0-9a-f]*|@sha256:$other_sum|'"
for df in debian-cross cli-linux fedora-cross opensuse opensuse-cross; do
  expect fail "$df.Dockerfile RUSTUP_VERSION drift" \
    "packaging/containers/$df.Dockerfile (RUSTUP_* ARGs)" \
    "edit packaging/containers/$df.Dockerfile 's|^ARG RUSTUP_VERSION=.*|ARG RUSTUP_VERSION=0.0.0|'"
  expect fail "$df.Dockerfile Rust pin drift" \
    "packaging/containers/$df.Dockerfile (Rust)" \
    "edit packaging/containers/$df.Dockerfile 's|--default-toolchain [0-9.]*|--default-toolchain 1.0.0|'"
done
expect fail "build-linux-cli.sh Rust pin drift" \
  "packaging/cli/build-linux-cli.sh (Rust)" \
  "edit packaging/cli/build-linux-cli.sh 's|RUSTUP_TOOLCHAIN=[0-9.]*|RUSTUP_TOOLCHAIN=1.0.0|'"
expect fail "openSUSE spec %files drift from Fedora spec" \
  "$suse_spec (%files)" \
  "edit $suse_spec '/totaldrop_nautilus\.py/d'"

exit $failed

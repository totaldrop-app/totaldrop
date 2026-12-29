#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build one reproducible standalone Linux CLI archive (.tar.gz) in an
# isolated container, from the working tree (ADR 0015, #727).
#
#   packaging/cli/build-linux-cli.sh <rust-target>   -> dist/packages/
#
# Supported targets:
#   x86_64-unknown-linux-musl      aarch64-unknown-linux-musl
#   i686-unknown-linux-musl        armv7-unknown-linux-musleabihf
#   riscv64gc-unknown-linux-musl   powerpc64le-unknown-linux-musl
#   loongarch64-unknown-linux-musl s390x-unknown-linux-gnu
set -eu

target=${1:?usage: packaging/cli/build-linux-cli.sh <rust-target>}
root=$(cd "$(dirname "$0")/../.." && pwd)
"$root/packaging/check-versions.sh" >/dev/null

# The CLI carries the workspace version (docs/versioning.md).
ver=$(awk '
  /^\[/ { in_ws = ($0 == "[workspace.package]") }
  in_ws && /^version[[:space:]]*=/ { sub(/^version[[:space:]]*=[[:space:]]*"/, ""); sub(/".*/, ""); print; exit }
' "$root/Cargo.toml")
[ -n "$ver" ] || { echo "no workspace version in Cargo.toml" >&2; exit 1; }

SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct 2>/dev/null || date +%s)}
export SOURCE_DATE_EPOCH

# Map Rust target -> expected ELF machine string and compiler/linker mode.
cc_bin="clang"
linker_mode="rust-lld"
use_musl_inc=1
case "$target" in
  x86_64-unknown-linux-musl)
    elf_machine="Advanced Micro Devices X86-64" ;;
  aarch64-unknown-linux-musl)
    elf_machine="AArch64" ;;
  i686-unknown-linux-musl)
    elf_machine="Intel 80386" ;;
  armv7-unknown-linux-musleabihf)
    elf_machine="ARM" ;;
  riscv64gc-unknown-linux-musl)
    elf_machine="RISC-V" ;;
  powerpc64le-unknown-linux-musl)
    elf_machine="PowerPC64" ;;
  loongarch64-unknown-linux-musl)
    elf_machine="LoongArch"
    use_musl_inc=0 ;;
  s390x-unknown-linux-gnu)
    elf_machine="IBM S/390"
    cc_bin="s390x-linux-gnu-gcc"
    linker_mode="s390x-linux-gnu-gcc"
    use_musl_inc=0 ;;
  *)
    echo "unsupported Linux CLI target: $target" >&2
    exit 2 ;;
esac

out=$root/dist/packages; mkdir -p "$out"
work=$root/dist/work-cli-$target; rm -rf "$work"; mkdir -p "$work"
src=totaldrop-cli-src-$ver
pkg_dir=totaldrop-cli-$ver-$target
archive=$pkg_dir.tar.gz
image=totaldrop-build-cli-$target

docker build -q \
  --build-arg "RUST_TARGET=$target" \
  -t "$image" \
  -f "$root/packaging/containers/cli-linux.Dockerfile" \
  "$root/packaging/containers" >/dev/null

tar -C "$root" --exclude=./target --exclude=./dist --exclude=./.git --exclude=./app/build \
    --exclude=./app/.dart_tool --exclude=./fuzz/target \
    --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
    --mode=u+rwX,go=rX --transform "s,^\.,$src," -cf "$work/$src.tar" .
gzip -n "$work/$src.tar"

target_upper=$(printf '%s' "$target" | tr 'a-z-' 'A-Z_')
target_under=$(printf '%s' "$target" | tr '-' '_')

docker run --rm -u "$(id -u):$(id -g)" \
  -e HOME=/tmp \
  -e CARGO_HOME=/tmp/cargo \
  -e SOURCE_DATE_EPOCH \
  -e "TD_TARGET=$target" \
  -e "TD_TARGET_UPPER=$target_upper" \
  -e "TD_TARGET_UNDER=$target_under" \
  -e "TD_CC=$cc_bin" \
  -e "TD_LINKER_MODE=$linker_mode" \
  -e "TD_USE_MUSL_INC=$use_musl_inc" \
  -e "TD_ELF_MACHINE=$elf_machine" \
  -e "TD_SRC=$src" \
  -e "TD_PKG_DIR=$pkg_dir" \
  -e "TD_ARCHIVE=$archive" \
  -v "$work:/w" \
  "$image" sh -ec '
    cd /w && tar xzf "$TD_SRC.tar.gz" && cd "$TD_SRC"
    export RUSTUP_TOOLCHAIN=1.99.1
    export CARGO_TARGET_DIR=/w/target
    export "CC_${TD_TARGET_UNDER}=${TD_CC}"
    if [ "$TD_USE_MUSL_INC" = "1" ]; then
      musl_inc=$(find /usr/include -maxdepth 1 -type d -name "*-linux-musl*" | head -1)
      if [ -z "$musl_inc" ] || [ ! -d "$musl_inc" ]; then
        echo "missing musl include directory for $TD_TARGET" >&2
        exit 1
      fi
      export "CFLAGS_${TD_TARGET_UNDER}=-isystem ${musl_inc}"
    fi
    if [ "$TD_LINKER_MODE" = "rust-lld" ]; then
      extra_rustflags=""
      if [ "$TD_TARGET" = "riscv64gc-unknown-linux-musl" ]; then
        # Work around rust-lang/rust#165520 (musl 1.2.5 missing commit 5e03c03f,
        # fixed in rust-lang/rust#165575 / Rust 1.102.0): align new thread stacks
        # to 16 bytes so LLVM/ring AES-GCM codegen remains sound on worker threads.
        clang --target=riscv64-unknown-linux-musl -march=rv64gc -mabi=lp64d -g0 \
          -c packaging/cli/riscv64-musl-clone-align.S \
          -o /w/riscv64-musl-clone-align.o
        extra_rustflags=" -C link-arg=/w/riscv64-musl-clone-align.o -C link-arg=--wrap=__clone"
      fi
      export "CARGO_TARGET_${TD_TARGET_UPPER}_LINKER=rust-lld"
      export "CARGO_TARGET_${TD_TARGET_UPPER}_RUSTFLAGS=-C linker-flavor=ld.lld -C target-feature=+crt-static -C link-arg=-z -C link-arg=relro -C link-arg=-z -C link-arg=now${extra_rustflags}"
    else
      export "CARGO_TARGET_${TD_TARGET_UPPER}_LINKER=${TD_LINKER_MODE}"
      export "CARGO_TARGET_${TD_TARGET_UPPER}_RUSTFLAGS=-C link-arg=-Wl,-z,relro,-z,now"
    fi

    cargo build --release --locked --target "$TD_TARGET" -p totaldrop-cli

    bin="/w/target/$TD_TARGET/release/totaldrop"
    [ -x "$bin" ] || { echo "missing built binary: $bin" >&2; exit 1; }

    # Verify target ELF architecture, non-executable stack, and static linkage (no PT_INTERP for musl).
    hdr=$(LC_ALL=C readelf -h "$bin")
    machine_line=$(printf "%s\n" "$hdr" | grep -F "Machine:" || true)
    [ -n "$machine_line" ] || { echo "readelf failed" >&2; exit 1; }
    printf "%s\n" "$machine_line" | grep -qF "$TD_ELF_MACHINE" || {
      echo "ELF machine mismatch: expected $TD_ELF_MACHINE" >&2
      printf "%s\n" "$hdr" >&2
      exit 1
    }
    phdrs=$(LC_ALL=C readelf -l -W "$bin")
    if ! printf "%s\n" "$phdrs" | grep -Eq "^[[:space:]]*GNU_STACK[[:space:]]" || \
       printf "%s\n" "$phdrs" | grep -Eq "^[[:space:]]*GNU_STACK[[:space:]].*[[:space:]](RWE|R E|WE|E)([[:space:]]|$)"; then
      echo "missing or executable GNU_STACK in $bin" >&2
      printf "%s\n" "$phdrs" >&2
      exit 1
    fi
    has_dynamic=0
    if printf "%s\n" "$phdrs" | grep -Eq "^[[:space:]]*DYNAMIC[[:space:]]"; then
      has_dynamic=1
    fi
    case "$TD_TARGET" in
      *-gnu)
        if [ "$has_dynamic" -ne 1 ]; then
          echo "expected DYNAMIC segment in glibc binary $bin" >&2
          printf "%s\n" "$phdrs" >&2
          exit 1
        fi ;;
    esac
    if ! printf "%s\n" "$phdrs" | grep -Eq "^[[:space:]]*GNU_RELRO[[:space:]]"; then
      echo "missing GNU_RELRO in $bin" >&2
      printf "%s\n" "$phdrs" >&2
      exit 1
    fi
    if [ "$has_dynamic" -eq 1 ]; then
      dyn=$(LC_ALL=C readelf -d "$bin")
      if ! printf "%s\n" "$dyn" | grep -Eq "\(BIND_NOW\)|\(FLAGS\)[[:space:]].*[[:space:]]BIND_NOW([[:space:]]|$)|\(FLAGS_1\)[[:space:]].*[[:space:]]NOW([[:space:]]|$)"; then
        echo "missing BIND_NOW (Full RELRO) in $bin" >&2
        printf "%s\n%s\n" "$phdrs" "$dyn" >&2
        exit 1
      fi
    fi
    case "$TD_TARGET" in
      *-musl|*-musleabihf)
        if printf "%s\n" "$phdrs" | grep -q "INTERP"; then
          echo "expected statically linked musl binary, found PT_INTERP" >&2
          exit 1
        fi ;;
    esac

    stage="/w/stage/$TD_PKG_DIR"
    rm -rf "/w/stage"
    mkdir -p "$stage/LICENSES"
    install -m 0755 "$bin" "$stage/totaldrop"
    install -m 0644 README.md LICENSING.md "$stage/"
    install -m 0644 LICENSES/GPL-3.0-or-later.txt LICENSES/MIT.txt LICENSES/Apache-2.0.txt "$stage/LICENSES/"

    tar -C /w/stage --sort=name --mtime="@$SOURCE_DATE_EPOCH" \
      --owner=0 --group=0 --numeric-owner --mode=u+rwX,go=rX \
      -cf "/w/$TD_PKG_DIR.tar" "$TD_PKG_DIR"
    gzip -n -f "/w/$TD_PKG_DIR.tar"
  '

cp "$work/$archive" "$out/"
ls -la "$out/$archive"

#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# End-to-end smoke test for native or cross-compiled Linux binaries (#726):
# verifies --version (and optional offscreen totaldrop-desktop --version with
# eager symbol binding), starts a local loopback totaldrop-rendezvous server,
# transfers a 64 KiB payload between two instances of the target CLI binary
# (optionally under qemu-user), and checks byte-for-byte SHA-256 equality.
#
# Usage:
#   packaging/smoke-loopback.sh \
#     --cli PATH --rendezvous PATH \
#     [--expected-cli-ver VER] \
#     [--desktop PATH] [--expected-desktop-ver VER] \
#     [--qemu BIN] [--sysroot DIR] [--ld-library-path PATH] \
#     [--loader PATH] [--timeout SEC]
set -eu

cli=""
desktop=""
rendezvous=""
expected_cli_ver=""
expected_desktop_ver=""
qemu=""
sysroot=""
ld_path=""
loader=""
timeout_sec=90

usage() {
  echo "usage: $0 --cli PATH --rendezvous PATH [--expected-cli-ver VER] [--desktop PATH] [--expected-desktop-ver VER] [--qemu BIN] [--sysroot DIR] [--ld-library-path PATH] [--loader PATH] [--timeout SEC]" >&2
  exit 2
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --cli) [ "$#" -ge 2 ] || usage; cli=$2; shift 2 ;;
    --desktop) [ "$#" -ge 2 ] || usage; desktop=$2; shift 2 ;;
    --rendezvous) [ "$#" -ge 2 ] || usage; rendezvous=$2; shift 2 ;;
    --expected-cli-ver) [ "$#" -ge 2 ] || usage; expected_cli_ver=$2; shift 2 ;;
    --expected-desktop-ver) [ "$#" -ge 2 ] || usage; expected_desktop_ver=$2; shift 2 ;;
    --qemu) [ "$#" -ge 2 ] || usage; qemu=$2; shift 2 ;;
    --sysroot) [ "$#" -ge 2 ] || usage; sysroot=$2; shift 2 ;;
    --ld-library-path) [ "$#" -ge 2 ] || usage; ld_path=$2; shift 2 ;;
    --loader) [ "$#" -ge 2 ] || usage; loader=$2; shift 2 ;;
    --timeout) [ "$#" -ge 2 ] || usage; timeout_sec=$2; shift 2 ;;
    *) usage ;;
  esac
done

[ -n "$cli" ] && [ -n "$rendezvous" ] || usage
[ -f "$cli" ] && [ -x "$cli" ] || { echo "smoke-loopback: CLI binary must be an executable file: $cli" >&2; exit 2; }
[ -f "$rendezvous" ] && [ -x "$rendezvous" ] || { echo "smoke-loopback: rendezvous binary must be an executable file: $rendezvous" >&2; exit 2; }
if [ -n "$desktop" ] && { [ ! -f "$desktop" ] || [ ! -x "$desktop" ]; }; then
  echo "smoke-loopback: desktop binary must be an executable file: $desktop" >&2
  exit 2
fi
if [ -n "$loader" ] && { [ ! -f "$loader" ] || [ ! -x "$loader" ]; }; then
  echo "smoke-loopback: dynamic loader must be an executable file: $loader" >&2
  exit 2
fi
if [ -n "$sysroot" ] && [ ! -d "$sysroot" ]; then
  echo "smoke-loopback: sysroot directory missing: $sysroot" >&2
  exit 2
fi
if [ -n "$qemu" ]; then
  case "$qemu" in
    -*) echo "smoke-loopback: qemu emulator name must not start with '-': $qemu" >&2; exit 2 ;;
  esac
  if ! command -v -- "$qemu" >/dev/null 2>&1; then
    echo "smoke-loopback: qemu emulator not found: $qemu" >&2
    exit 2
  fi
fi
nl='
'
cr=$(printf '\r')
if [ -n "$ld_path" ] && [ -n "$qemu" ] && [ -z "$loader" ]; then
  # qemu-user parses -E via getsubopt(3) using ',' as a delimiter, so a comma
  # in LD_LIBRARY_PATH would inject extra guest environment variables.
  case "$ld_path" in
    *,*|*"$nl"*|*"$cr"*)
      echo "smoke-loopback: --ld-library-path must not contain ',', LF, or CR under --qemu" >&2
      exit 2 ;;
  esac
fi
case "$timeout_sec" in
  ""|*[!0-9]*|0*) echo "smoke-loopback: --timeout must be a positive integer without leading zeroes" >&2; exit 2 ;;
esac

safe_path() {
  case "$1" in
    -*) printf './%s' "$1" ;;
    *) printf '%s' "$1" ;;
  esac
}

cli=$(safe_path "$cli")
rendezvous=$(safe_path "$rendezvous")
[ -z "$desktop" ] || desktop=$(safe_path "$desktop")
[ -z "$loader" ] || loader=$(safe_path "$loader")

run_target() {
  mode=$1
  bin=$2
  shift 2

  if [ -n "$loader" ]; then
    if [ -n "$ld_path" ]; then
      set -- "$loader" --library-path "$ld_path" "$bin" "$@"
    else
      set -- "$loader" "$bin" "$@"
    fi
  else
    set -- "$bin" "$@"
  fi

  if [ -n "$qemu" ]; then
    if [ -n "$ld_path" ] && [ -z "$loader" ]; then
      set -- -E "LD_LIBRARY_PATH=$ld_path" "$@"
    fi
    if [ "$mode" = desktop ]; then
      set -- -E "QT_QPA_PLATFORM=offscreen" -E "LD_BIND_NOW=1" "$@"
    fi
    if [ -n "$sysroot" ]; then
      set -- -L "$sysroot" "$@"
    fi
    LC_ALL=C exec "$qemu" "$@"
  elif [ "$mode" = desktop ]; then
    if [ -n "$ld_path" ] && [ -z "$loader" ]; then
      LC_ALL=C LD_LIBRARY_PATH="$ld_path" QT_QPA_PLATFORM=offscreen LD_BIND_NOW=1 exec "$@"
    else
      LC_ALL=C QT_QPA_PLATFORM=offscreen LD_BIND_NOW=1 exec "$@"
    fi
  else
    if [ -n "$ld_path" ] && [ -z "$loader" ]; then
      LC_ALL=C LD_LIBRARY_PATH="$ld_path" exec "$@"
    else
      LC_ALL=C exec "$@"
    fi
  fi
}

tmp=$(mktemp -d)
rv_pid=""
send_pid=""
recv_pid=""

cleanup() {
  trap - EXIT INT TERM
  for p in $recv_pid $send_pid $rv_pid $ver_pid; do
    [ -n "$p" ] && kill "$p" 2>/dev/null || true
  done
  for p in $recv_pid $send_pid $rv_pid $ver_pid; do
    [ -n "$p" ] && wait "$p" 2>/dev/null || true
  done
  rm -rf -- "$tmp"
}
ver_pid=""
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM

# Run a target binary with a bounded timeout and capture stdout/stderr cleanly.
run_target_bounded() {
  out_file=$1
  err_file=$2
  shift 2
  : > "$out_file"
  : > "$err_file"
  run_target "$@" >"$out_file" 2>"$err_file" &
  ver_pid=$!
  elapsed=0
  while kill -0 "$ver_pid" 2>/dev/null; do
    if [ "$elapsed" -ge "$timeout_sec" ]; then
      kill "$ver_pid" 2>/dev/null || true
      wait "$ver_pid" 2>/dev/null || true
      ver_pid=""
      echo "smoke-loopback: command timed out after ${timeout_sec}s: $*" >&2
      cat -- "$err_file" >&2
      return 1
    fi
    sleep 1
    elapsed=$((elapsed + 1))
  done
  set +e
  wait "$ver_pid"
  rc=$?
  set -e
  ver_pid=""
  if [ "$rc" -ne 0 ]; then
    cat -- "$err_file" >&2
    return "$rc"
  fi
  return 0
}

# 1. Verify CLI --version.
run_target_bounded "$tmp/cli-ver.out" "$tmp/cli-ver.err" cli "$cli" --version
cli_ver_out=$(cat -- "$tmp/cli-ver.out")
echo "smoke CLI: $cli_ver_out"
if [ -n "$expected_cli_ver" ]; then
  want="totaldrop $expected_cli_ver"
  if [ "$cli_ver_out" != "$want" ]; then
    echo "smoke-loopback: expected '$want', got '$cli_ver_out'" >&2
    exit 1
  fi
else
  case "$cli_ver_out" in
    "totaldrop "*) ;;
    *) echo "smoke-loopback: unexpected CLI --version output: $cli_ver_out" >&2; exit 1 ;;
  esac
fi

# 2. Optional: verify desktop --version offscreen with eager symbol binding.
if [ -n "$desktop" ]; then
  run_target_bounded "$tmp/desk-ver.out" "$tmp/desk-ver.err" desktop "$desktop" --version
  desk_ver_out=$(cat -- "$tmp/desk-ver.out")
  echo "smoke Desktop: $desk_ver_out"
  if [ -n "$expected_desktop_ver" ]; then
    want="totaldrop-desktop $expected_desktop_ver"
    if [ "$desk_ver_out" != "$want" ]; then
      echo "smoke-loopback: expected '$want', got '$desk_ver_out'" >&2
      exit 1
    fi
  else
    case "$desk_ver_out" in
      "totaldrop-desktop "*) ;;
      *) echo "smoke-loopback: unexpected desktop --version output: $desk_ver_out" >&2; exit 1 ;;
    esac
  fi
fi

# 3. Start local loopback rendezvous server on an ephemeral port.
: > "$tmp/rv.out"
: > "$tmp/rv.err"
"$rendezvous" 127.0.0.1:0 >"$tmp/rv.out" 2>"$tmp/rv.err" &
rv_pid=$!

port=""
elapsed=0
while [ "$elapsed" -lt "$timeout_sec" ]; do
  port=$(sed -n 's/^totaldrop-rendezvous listening on 127\.0\.0\.1:\([0-9][0-9]*\)$/\1/p' "$tmp/rv.err" | head -n 1)
  [ -n "$port" ] && break
  if ! kill -0 "$rv_pid" 2>/dev/null; then
    echo "smoke-loopback: rendezvous exited before listening" >&2
    cat -- "$tmp/rv.err" >&2
    exit 1
  fi
  sleep 1
  elapsed=$((elapsed + 1))
done
if [ -z "$port" ]; then
  echo "smoke-loopback: timed out waiting for rendezvous server" >&2
  cat -- "$tmp/rv.err" >&2
  exit 1
fi

# 4. Generate a deterministic 64 KiB payload (exact <=53-bit LCG arithmetic).
payload="$tmp/smoke-payload.bin"
LC_ALL=C awk 'BEGIN {
  x = 123456789
  for (i = 0; i < 65536; i++) {
    x = (x * 48271 + 17) % 2147483647
    printf "%c", 32 + (int(x / 65536) % 95)
  }
}' > "$payload"
want_sha=$(sha256sum -- "$payload" | awk '{print $1}')

stop_transfer_peers() {
  for p in $recv_pid $send_pid; do
    [ -n "$p" ] && kill "$p" 2>/dev/null || true
  done
  for p in $recv_pid $send_pid; do
    [ -n "$p" ] && wait "$p" 2>/dev/null || true
  done
  recv_pid=""
  send_pid=""
}

# 5-6. Run the loopback encrypted transfer. Under qemu-user emulation on loaded
# CI runners, dual emulated QUIC peers can occasionally miss the direct connect
# window on the first attempt; allow one clean retry only when --qemu is set.
# Native runs and SHA-256 verification never retry.
max_attempts=1
[ -z "$qemu" ] || max_attempts=2
attempt=1
recv_dir="$tmp/received"

while :; do
  attempt_ok=1
  rm -rf -- "$recv_dir" "$tmp/send.out" "$tmp/send.err" "$tmp/recv.out" "$tmp/recv.err"
  mkdir -p -- "$recv_dir"
  : > "$tmp/send.out"
  : > "$tmp/send.err"
  : > "$tmp/recv.out"
  : > "$tmp/recv.err"

  # 5. Start target-arch sender strictly against 127.0.0.1 with relay/STUN off.
  (
    export TOTALDROP_SERVER="ws://127.0.0.1:$port"
    export TOTALDROP_RELAY=""
    export TOTALDROP_STUN=""
    run_target cli "$cli" send -- "$payload"
  ) >"$tmp/send.out" 2>"$tmp/send.err" &
  send_pid=$!

  code=""
  elapsed=0
  while [ "$elapsed" -lt "$timeout_sec" ]; do
    code=$(sed -n 's/^totaldrop receive \([0-9][0-9]*-[a-z][a-z-]*\)$/\1/p' "$tmp/send.out" | head -n 1)
    [ -n "$code" ] && break
    if ! kill -0 "$send_pid" 2>/dev/null; then
      echo "smoke-loopback: sender exited before printing transfer code" >&2
      cat -- "$tmp/send.out" >&2
      cat -- "$tmp/send.err" >&2
      attempt_ok=0
      break
    fi
    sleep 1
    elapsed=$((elapsed + 1))
  done
  if [ "$attempt_ok" -eq 1 ] && [ -z "$code" ]; then
    echo "smoke-loopback: timed out waiting for sender transfer code" >&2
    cat -- "$tmp/send.out" >&2
    cat -- "$tmp/send.err" >&2
    attempt_ok=0
  fi

  # 6. Run target-arch receiver and wait up to $timeout_sec seconds.
  if [ "$attempt_ok" -eq 1 ]; then
    (
      export TOTALDROP_SERVER="ws://127.0.0.1:$port"
      export TOTALDROP_RELAY=""
      export TOTALDROP_STUN=""
      run_target cli "$cli" receive --yes --out "$recv_dir" -- "$code"
    ) >"$tmp/recv.out" 2>"$tmp/recv.err" &
    recv_pid=$!

    elapsed=0
    while kill -0 "$recv_pid" 2>/dev/null; do
      if [ "$elapsed" -ge "$timeout_sec" ]; then
        echo "smoke-loopback: receiver timed out after ${timeout_sec}s" >&2
        cat -- "$tmp/send.err" >&2
        cat -- "$tmp/recv.err" >&2
        attempt_ok=0
        break
      fi
      sleep 1
      elapsed=$((elapsed + 1))
    done
  fi

  if [ "$attempt_ok" -eq 1 ]; then
    set +e
    wait "$recv_pid"
    recv_rc=$?
    set -e
    recv_pid=""
    if [ "$recv_rc" -ne 0 ]; then
      echo "smoke-loopback: receiver failed (exit $recv_rc)" >&2
      cat -- "$tmp/send.err" >&2
      cat -- "$tmp/recv.err" >&2
      attempt_ok=0
    fi
  fi

  if [ "$attempt_ok" -eq 1 ]; then
    elapsed=0
    while kill -0 "$send_pid" 2>/dev/null; do
      if [ "$elapsed" -ge "$timeout_sec" ]; then
        echo "smoke-loopback: sender timed out waiting to finish after receive" >&2
        cat -- "$tmp/send.err" >&2
        attempt_ok=0
        break
      fi
      sleep 1
      elapsed=$((elapsed + 1))
    done
  fi

  if [ "$attempt_ok" -eq 1 ]; then
    set +e
    wait "$send_pid"
    send_rc=$?
    set -e
    send_pid=""
    if [ "$send_rc" -ne 0 ]; then
      echo "smoke-loopback: sender failed (exit $send_rc)" >&2
      cat -- "$tmp/send.err" >&2
      attempt_ok=0
    fi
  fi

  if [ "$attempt_ok" -eq 1 ]; then
    break
  fi

  stop_transfer_peers
  if [ "$attempt" -lt "$max_attempts" ]; then
    echo "smoke-loopback: QEMU transfer attempt ${attempt}/${max_attempts} failed; retrying once" >&2
    attempt=$((attempt + 1))
    continue
  fi
  exit 1
done

# 7. Compare payload SHA-256 byte-for-byte.
received="$recv_dir/smoke-payload.bin"
[ -f "$received" ] || { echo "smoke-loopback: received file missing: $received" >&2; exit 1; }
got_sha=$(sha256sum -- "$received" | awk '{print $1}')
if [ "$got_sha" != "$want_sha" ]; then
  echo "smoke-loopback: SHA-256 mismatch (want $want_sha, got $got_sha)" >&2
  exit 1
fi

echo "smoke loopback transfer ok (sha256=$got_sha)"

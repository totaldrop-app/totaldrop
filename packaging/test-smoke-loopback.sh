#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Unit tests for packaging/smoke-loopback.sh.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
smoke="$root/packaging/smoke-loopback.sh"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

# Fake rendezvous server that prints a deterministic loopback port and waits.
cat > "$tmp/rv" <<'EOF'
#!/bin/sh
set -eu
[ "${1:-}" = "127.0.0.1:0" ] || exit 9
echo "totaldrop-rendezvous listening on 127.0.0.1:45123" >&2
sleep 30
EOF
chmod +x "$tmp/rv"

# Fake CLI that checks TOTALDROP_SERVER/RELAY/STUN and performs a real file copy
# via a shared staging directory keyed by transfer code.
mkdir -p "$tmp/mbox"
cat > "$tmp/cli" <<EOF
#!/bin/sh
set -eu
case "\${1:-}" in
  --version)
    echo "totaldrop 0.2.0-beta.6"
    exit 0 ;;
  send)
    [ "\${TOTALDROP_SERVER:-}" = "ws://127.0.0.1:45123" ] || { echo "bad server: \${TOTALDROP_SERVER:-}" >&2; exit 3; }
    [ -z "\${TOTALDROP_RELAY+x}" ] && { echo "TOTALDROP_RELAY unset" >&2; exit 4; }
    [ -z "\${TOTALDROP_RELAY}" ] || { echo "TOTALDROP_RELAY not empty" >&2; exit 5; }
    [ -z "\${TOTALDROP_STUN+x}" ] && { echo "TOTALDROP_STUN unset" >&2; exit 6; }
    [ -z "\${TOTALDROP_STUN}" ] || { echo "TOTALDROP_STUN not empty" >&2; exit 7; }
    [ "\$2" = "--" ] || { echo "expected -- before send payload" >&2; exit 10; }
    src=\$3
    cp -- "\$src" "$tmp/mbox/payload"
    echo "totaldrop receive 7-smoke-harbor"
    i=0
    while [ ! -f "$tmp/mbox/done" ] && [ "\$i" -lt 20 ]; do
      sleep 1
      i=\$((i + 1))
    done
    [ -f "$tmp/mbox/done" ] || exit 8
    exit 0 ;;
  receive)
    [ "\${TOTALDROP_SERVER:-}" = "ws://127.0.0.1:45123" ] || exit 13
    [ "\$2" = "--yes" ] && [ "\$3" = "--out" ] && [ "\$5" = "--" ] || exit 14
    out=\$4
    code=\$6
    [ "\$code" = "7-smoke-harbor" ] || exit 15
    if [ "\${FAKE_CORRUPT:-0}" = "1" ]; then
      printf 'corrupted' > "\$out/smoke-payload.bin"
    else
      cp "$tmp/mbox/payload" "\$out/smoke-payload.bin"
    fi
    : > "$tmp/mbox/done"
    exit 0 ;;
  *) exit 20 ;;
esac
EOF
chmod +x "$tmp/cli"

# Fake desktop binary verifying QT_QPA_PLATFORM=offscreen and LD_BIND_NOW=1.
cat > "$tmp/desktop" <<'EOF'
#!/bin/sh
set -eu
[ "${1:-}" = "--version" ] || exit 21
[ "${QT_QPA_PLATFORM:-}" = "offscreen" ] || { echo "missing QT_QPA_PLATFORM=offscreen" >&2; exit 22; }
[ "${LD_BIND_NOW:-}" = "1" ] || { echo "missing LD_BIND_NOW=1" >&2; exit 23; }
echo "totaldrop-desktop 0.3.0-beta.7"
EOF
chmod +x "$tmp/desktop"

# Fake qemu wrapper that verifies -L and -E flags are passed before the binary.
cat > "$tmp/fake-qemu" <<'EOF'
#!/bin/sh
set -eu
got_sysroot=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    -L) [ -d "$2" ] || exit 31; got_sysroot=1; shift 2 ;;
    -E)
      kv=$2
      k=${kv%%=*}
      v=${kv#*=}
      export "$k=$v"
      shift 2 ;;
    *) break ;;
  esac
done
[ "$got_sysroot" -eq 1 ] || exit 32
exec "$@"
EOF
chmod +x "$tmp/fake-qemu"

# Fake dynamic loader verifying --library-path ordering.
cat > "$tmp/fake-loader" <<'EOF'
#!/bin/sh
set -eu
[ "$1" = "--library-path" ] || exit 41
[ "$2" = "/fake/lib:/fake/compat" ] || exit 42
shift 2
exec "$@"
EOF
chmod +x "$tmp/fake-loader"

# Slow rendezvous for SIGTERM cleanup verification.
cat > "$tmp/rv-slow" <<'EOF'
#!/bin/sh
set -eu
echo "totaldrop-rendezvous listening on 127.0.0.1:45124" >&2
sleep 30
EOF
chmod +x "$tmp/rv-slow"

cat > "$tmp/cli-slow" <<'EOF'
#!/bin/sh
set -eu
case "${1:-}" in
  --version) echo "totaldrop 0.2.0-beta.6"; exit 0 ;;
  send) sleep 30 ;;
esac
EOF
chmod +x "$tmp/cli-slow"

# 1. Native pass (CLI + Desktop).
rm -f "$tmp/mbox/payload" "$tmp/mbox/done"
sh "$smoke" --cli "$tmp/cli" --expected-cli-ver "0.2.0-beta.6" \
  --desktop "$tmp/desktop" --expected-desktop-ver "0.3.0-beta.7" \
  --rendezvous "$tmp/rv" --timeout 15 >/dev/null
echo "ok   native CLI + Desktop loopback pass"

# 2. QEMU + sysroot + LD_LIBRARY_PATH pass.
rm -f "$tmp/mbox/payload" "$tmp/mbox/done"
mkdir -p "$tmp/sysroot"
sh "$smoke" --cli "$tmp/cli" --expected-cli-ver "0.2.0-beta.6" \
  --desktop "$tmp/desktop" --expected-desktop-ver "0.3.0-beta.7" \
  --rendezvous "$tmp/rv" --qemu "$tmp/fake-qemu" --sysroot "$tmp/sysroot" \
  --ld-library-path "/fake/lib" --timeout 15 >/dev/null
echo "ok   qemu + sysroot + LD_LIBRARY_PATH pass"

# 3. QEMU + bundled loader (--library-path) pass.
rm -f "$tmp/mbox/payload" "$tmp/mbox/done"
sh "$smoke" --cli "$tmp/cli" --desktop "$tmp/desktop" \
  --rendezvous "$tmp/rv" --qemu "$tmp/fake-qemu" --sysroot "$tmp/sysroot" \
  --loader "$tmp/fake-loader" --ld-library-path "/fake/lib:/fake/compat" \
  --timeout 15 >/dev/null
echo "ok   qemu + bundled loader pass"

# 4. Version mismatch fails loudly.
if sh "$smoke" --cli "$tmp/cli" --expected-cli-ver "9.9.9" \
  --rendezvous "$tmp/rv" --timeout 10 >"$tmp/out" 2>&1; then
  echo "FAIL version mismatch passed" >&2; exit 1
fi
grep -qF "expected 'totaldrop 9.9.9'" "$tmp/out"
echo "ok   CLI version mismatch rejected"

# 5. Desktop version mismatch fails loudly.
if sh "$smoke" --cli "$tmp/cli" --desktop "$tmp/desktop" \
  --expected-desktop-ver "9.9.9" --rendezvous "$tmp/rv" --timeout 10 >"$tmp/out" 2>&1; then
  echo "FAIL desktop version mismatch passed" >&2; exit 1
fi
grep -qF "expected 'totaldrop-desktop 9.9.9'" "$tmp/out"
echo "ok   desktop version mismatch rejected"

# 6. Corrupted transfer fails SHA-256 verification.
rm -f "$tmp/mbox/payload" "$tmp/mbox/done"
if FAKE_CORRUPT=1 sh "$smoke" --cli "$tmp/cli" --rendezvous "$tmp/rv" --timeout 15 >"$tmp/out" 2>&1; then
  echo "FAIL corrupted transfer passed" >&2; exit 1
fi
grep -qF "SHA-256 mismatch" "$tmp/out"
echo "ok   corrupted payload rejected"

# 7. Missing required args rejected with exit 2.
set +e
sh "$smoke" >"$tmp/out" 2>&1
rc=$?
set -e
[ "$rc" -eq 2 ] || { echo "FAIL expected exit 2, got $rc" >&2; exit 1; }
echo "ok   missing args rejected"

# 8. Comma in --ld-library-path under --qemu rejected with exit 2 (QEMU -E injection).
set +e
sh "$smoke" --cli "$tmp/cli" --rendezvous "$tmp/rv" --qemu "$tmp/fake-qemu" \
  --sysroot "$tmp/sysroot" --ld-library-path "/usr/lib,INJECTED=1" >"$tmp/out" 2>&1
rc=$?
set -e
[ "$rc" -eq 2 ] || { echo "FAIL comma in --ld-library-path returned $rc" >&2; exit 1; }
grep -qF "must not contain ','" "$tmp/out"
echo "ok   QEMU -E comma injection rejected"

# 9. Leading-dash --qemu, leading-zero --timeout, and directory --cli rejected with exit 2.
for bad_case in \
  "qemu-dash|--cli|$tmp/cli|--rendezvous|$tmp/rv|--qemu|-V" \
  "timeout-zero|--cli|$tmp/cli|--rendezvous|$tmp/rv|--timeout|00" \
  "cli-dir|--cli|$tmp/sysroot|--rendezvous|$tmp/rv"; do
  label=${bad_case%%|*}
  rest=${bad_case#*|}
  old_ifs=$IFS; IFS='|'
  # shellcheck disable=SC2086
  set -- $rest
  IFS=$old_ifs
  set +e
  sh "$smoke" "$@" >"$tmp/out" 2>&1
  rc=$?
  set -e
  [ "$rc" -eq 2 ] || { echo "FAIL $label returned $rc (expected 2)" >&2; exit 1; }
done
echo "ok   --qemu -V, --timeout 00, and directory --cli rejected"

# 10. SIGTERM exits 143 cleanly and removes temp directory without resuming.
sig_tmp="$tmp/sigtmp"
mkdir -p "$sig_tmp"
TMPDIR="$sig_tmp" sh "$smoke" --cli "$tmp/cli-slow" --rendezvous "$tmp/rv-slow" --timeout 30 >"$tmp/sig.out" 2>"$tmp/sig.err" &
spid=$!
i=0
while [ "$i" -lt 10 ]; do
  set -- "$sig_tmp"/tmp.*
  [ -d "${1:-}" ] && break
  sleep 1
  i=$((i + 1))
done
kill -TERM "$spid"
set +e
wait "$spid"
sig_rc=$?
set -e
[ "$sig_rc" -eq 143 ] || { echo "FAIL SIGTERM exited $sig_rc (expected 143)" >&2; cat "$tmp/sig.err" >&2; exit 1; }
if [ -n "$(ls -A "$sig_tmp")" ]; then
  echo "FAIL SIGTERM leaked temp dir" >&2
  exit 1
fi
echo "ok   SIGTERM exits 143 and cleans temp dir"

# 11. Transient first-attempt receiver failure retries once under --qemu and succeeds.
cat > "$tmp/cli-flaky" <<EOF
#!/bin/sh
set -eu
case "\${1:-}" in
  --version)
    echo "totaldrop 0.2.0-beta.6"
    exit 0 ;;
  send)
    cp -- "\$3" "$tmp/mbox/payload"
    rm -f "$tmp/mbox/done"
    echo "totaldrop receive 7-smoke-harbor"
    i=0
    while [ ! -f "$tmp/mbox/done" ] && [ "\$i" -lt 20 ]; do
      sleep 1
      i=\$((i + 1))
    done
    [ -f "$tmp/mbox/done" ] || exit 8
    exit 0 ;;
  receive)
    if [ ! -f "$tmp/mbox/failed-once" ]; then
      : > "$tmp/mbox/failed-once"
      echo "simulated transient QEMU connect failure" >&2
      exit 1
    fi
    cp "$tmp/mbox/payload" "\$4/smoke-payload.bin"
    : > "$tmp/mbox/done"
    exit 0 ;;
  *) exit 20 ;;
esac
EOF
chmod +x "$tmp/cli-flaky"

rm -f "$tmp/mbox/payload" "$tmp/mbox/done" "$tmp/mbox/failed-once"
sh "$smoke" --cli "$tmp/cli-flaky" --expected-cli-ver "0.2.0-beta.6" \
  --rendezvous "$tmp/rv" --qemu "$tmp/fake-qemu" --sysroot "$tmp/sysroot" \
  --timeout 15 >"$tmp/out" 2>"$tmp/err"
grep -qF "QEMU transfer attempt 1/2 failed; retrying once" "$tmp/err"
echo "ok   transient failure retries once under --qemu"

# 12. Native runs (without --qemu) do not retry a failing transfer.
rm -f "$tmp/mbox/payload" "$tmp/mbox/done" "$tmp/mbox/failed-once"
if sh "$smoke" --cli "$tmp/cli-flaky" --expected-cli-ver "0.2.0-beta.6" \
  --rendezvous "$tmp/rv" --timeout 15 >"$tmp/out" 2>"$tmp/err"; then
  echo "FAIL native run retried a failing transfer" >&2; exit 1
fi
grep -qF "receiver failed (exit 1)" "$tmp/err"
echo "ok   native run does not retry failing transfer"

echo "smoke-loopback.sh tests ok"

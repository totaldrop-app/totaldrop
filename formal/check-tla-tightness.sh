#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Reproducible tightness and mutation checks for formal/GhostRingTiming.tla.
#
# Each check copies GhostRingTiming.tla/.cfg into a temporary directory,
# relaxes ONLY the specific ASSUME inequality under test (when lowering a
# constant below the derived bound) so TLC checks the invariant rather than
# halting on ASSUME, and asserts that TLC finds a counterexample violating
# the exact expected invariant.
#
# Usage: formal/check-tla-tightness.sh /path/to/tla2tools.jar

set -euo pipefail

if [ "$#" -ne 1 ]; then
    echo "Usage: $0 /path/to/tla2tools.jar" >&2
    exit 2
fi

JAR="$1"
HERE="$(cd "$(dirname "$0")" && pwd)"
TLA="$HERE/GhostRingTiming.tla"
CFG="$HERE/GhostRingTiming.cfg"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

run_expect_violation() {
    local name="$1"
    local expected_inv="$2"
    local dir="$WORK/$name"
    local out="$dir/tlc.out"
    set +e
    java -XX:+UseParallelGC -cp "$JAR" tlc2.TLC \
        -metadir "$dir/states" \
        -deadlock -workers auto \
        -config "$dir/GhostRingTiming.cfg" "$dir/GhostRingTiming.tla" >"$out" 2>&1
    local status=$?
    set -e
    if [ "$status" -eq 0 ]; then
        echo "FAIL [$name]: TLC unexpectedly succeeded with 0 errors" >&2
        tail -n 30 "$out" >&2
        exit 1
    fi
    if grep -q "Assumption .* is false" "$out"; then
        echo "FAIL [$name]: TLC stopped on ASSUME instead of checking invariant $expected_inv" >&2
        tail -n 30 "$out" >&2
        exit 1
    fi
    if ! grep -q "Invariant $expected_inv is violated." "$out"; then
        echo "FAIL [$name]: expected violation of $expected_inv" >&2
        tail -n 30 "$out" >&2
        exit 1
    fi
    echo "ok [$name]: violated $expected_inv as expected"
}

prep_case() {
    local name="$1"
    local dir="$WORK/$name"
    mkdir -p "$dir"
    cp "$TLA" "$dir/GhostRingTiming.tla"
    cp "$CFG" "$dir/GhostRingTiming.cfg"
}

# 1. Lower D_ROTATE by 1 tick (7 -> 6) and relax only the D_ROTATE ASSUME line.
prep_case d_rotate_minus_1
python3 - "$WORK/d_rotate_minus_1" <<'PY'
import pathlib, sys
d = pathlib.Path(sys.argv[1])
tla = (d / "GhostRingTiming.tla").read_text()
old = "/\\ D_ROTATE \\in Nat /\\ D_ROTATE > T_INCLUSION + T_ROOT_FRESH + 2 * DELTA"
new = "/\\ D_ROTATE \\in Nat /\\ D_ROTATE >= T_INCLUSION + T_ROOT_FRESH + 2 * DELTA"
assert tla.count(old) == 1
(d / "GhostRingTiming.tla").write_text(tla.replace(old, new, 1))
cfg = (d / "GhostRingTiming.cfg").read_text()
assert cfg.count("D_ROTATE = 7") == 1
(d / "GhostRingTiming.cfg").write_text(cfg.replace("D_ROTATE = 7", "D_ROTATE = 6", 1))
PY
run_expect_violation d_rotate_minus_1 SafetyRemoveEntersBeforeRotateSettles

# 2. Lower D_ROTATE_DEVICE by 1 tick (11 -> 10) and relax only the D_ROTATE_DEVICE ASSUME line.
prep_case d_rotate_device_minus_1
python3 - "$WORK/d_rotate_device_minus_1" <<'PY'
import pathlib, sys
d = pathlib.Path(sys.argv[1])
tla = (d / "GhostRingTiming.tla").read_text()
old = "/\\ D_ROTATE_DEVICE \\in Nat /\\ D_ROTATE_DEVICE >= D_ROTATE + T_ROOT_FRESH + 2 * DELTA"
new = "/\\ D_ROTATE_DEVICE \\in Nat /\\ D_ROTATE_DEVICE >= D_ROTATE + T_ROOT_FRESH + 2 * DELTA - 1"
assert tla.count(old) == 1
(d / "GhostRingTiming.tla").write_text(tla.replace(old, new, 1))
cfg = (d / "GhostRingTiming.cfg").read_text()
assert cfg.count("D_ROTATE_DEVICE = 11") == 1
(d / "GhostRingTiming.cfg").write_text(cfg.replace("D_ROTATE_DEVICE = 11", "D_ROTATE_DEVICE = 10", 1))
PY
run_expect_violation d_rotate_device_minus_1 SafetyNoStaleSendAfterDeviceFollowsRotate

# 3. Tighten the P3 post-removal freshness bound by 1 tick (- 1).
prep_case p3_bound_minus_1
python3 - "$WORK/p3_bound_minus_1" <<'PY'
import pathlib, sys
d = pathlib.Path(sys.argv[1])
tla = (d / "GhostRingTiming.tla").read_text()
old = "staleActionTime <= remSubmitted + T_INCLUSION + T_ROOT_FRESH + 2 * DELTA"
new = "staleActionTime <= remSubmitted + T_INCLUSION + T_ROOT_FRESH + 2 * DELTA - 1"
assert tla.count(old) == 1
(d / "GhostRingTiming.tla").write_text(tla.replace(old, new, 1))
PY
run_expect_violation p3_bound_minus_1 SafetyPostRemovalWindowBounded

# 4. Drop witness inclusion enforcement on pending rejects.
prep_case drop_reject_inclusion_bound
python3 - "$WORK/drop_reject_inclusion_bound" <<'PY'
import pathlib, sys
d = pathlib.Path(sys.argv[1])
tla = (d / "GhostRingTiming.tla").read_text()
old_tick = '    /\\ (scenario = "proposal" /\\ rejSubmitted /= NONE /\\ rejEntry = NONE) =>\n           now < rejSubmitted + T_INCLUSION\n'
old_enter = "    /\\ now <= rejSubmitted + T_INCLUSION\n"
assert tla.count(old_tick) == 1
assert tla.count(old_enter) == 1
tla = tla.replace(old_tick, "", 1).replace(old_enter, "", 1)
(d / "GhostRingTiming.tla").write_text(tla)
PY
run_expect_violation drop_reject_inclusion_bound SafetyTimelyRejectGuaranteed

echo "All 4 GhostRingTiming.tla tightness checks produced their expected counterexamples."

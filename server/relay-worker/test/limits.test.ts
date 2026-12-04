// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Tests for configurable relay-worker session limits (ADR 0027).

import assert from "node:assert/strict";
import test from "node:test";
import {
  DEFAULT_SESSION_BYTES,
  DEFAULT_SESSION_TIME,
  parsePositiveInt,
  sessionLimits,
} from "../src/limits.ts";

test("defaults are 2 GiB and 2 hours", () => {
  assert.equal(DEFAULT_SESSION_BYTES, 2 * 1024 * 1024 * 1024);
  assert.equal(DEFAULT_SESSION_TIME, 2 * 60 * 60 * 1000);
  assert.deepEqual(sessionLimits(undefined), {
    bytes: DEFAULT_SESSION_BYTES,
    time: DEFAULT_SESSION_TIME,
  });
  assert.deepEqual(sessionLimits({}), {
    bytes: DEFAULT_SESSION_BYTES,
    time: DEFAULT_SESSION_TIME,
  });
});

test("valid positive integer overrides apply", () => {
  assert.deepEqual(
    sessionLimits({
      RELAY_SESSION_BYTES: "4294967296",
      RELAY_SESSION_MS: " 14400000 ",
    }),
    { bytes: 4 * 1024 * 1024 * 1024, time: 4 * 60 * 60 * 1000 },
  );
});

test("invalid, zero, negative, fractional, and unsafe overrides fall back safely", () => {
  for (const bad of ["", "   ", "0", "-1", "1.5", "2GiB", "1e9", "9007199254740992", "Infinity"]) {
    assert.equal(parsePositiveInt(bad, 1234), 1234, `expected fallback for ${JSON.stringify(bad)}`);
  }
});

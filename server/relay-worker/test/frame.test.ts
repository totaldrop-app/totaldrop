// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Relay datagram frame validation unit tests (#768).

import assert from "node:assert/strict";
import { test } from "node:test";

import { KEY_LENGTH, MAX_DATAGRAM, validDatagramFrame } from "../src/frame.ts";

function buildFrame(datagrams: Uint8Array[]): Uint8Array {
  const bodyLen = datagrams.reduce((sum, d) => sum + 2 + d.length, 0);
  const out = new Uint8Array(KEY_LENGTH + bodyLen);
  out.fill(0xab, 0, KEY_LENGTH);
  let off = KEY_LENGTH;
  for (const d of datagrams) {
    out[off] = (d.length >> 8) & 0xff;
    out[off + 1] = d.length & 0xff;
    off += 2;
    out.set(d, off);
    off += d.length;
  }
  return out;
}

test("validDatagramFrame accepts single and coalesced datagrams up to MAX_DATAGRAM", () => {
  assert.equal(validDatagramFrame(buildFrame([new Uint8Array([1])])), true);
  assert.equal(validDatagramFrame(buildFrame([new Uint8Array(MAX_DATAGRAM)])), true);
  assert.equal(
    validDatagramFrame(buildFrame([new Uint8Array([1, 2, 3]), new Uint8Array(1200)])),
    true,
  );
});

test("validDatagramFrame rejects zero-length, oversized, truncated, and trailing frames", () => {
  // Missing datagrams or truncated length field.
  assert.equal(validDatagramFrame(new Uint8Array(KEY_LENGTH)), false);
  assert.equal(validDatagramFrame(new Uint8Array(KEY_LENGTH + 1)), false);
  assert.equal(validDatagramFrame(new Uint8Array(KEY_LENGTH + 2)), false);

  // Zero-length datagram (len == 0).
  const zero = new Uint8Array(KEY_LENGTH + 2);
  assert.equal(validDatagramFrame(zero), false);

  // Datagram exceeding MAX_DATAGRAM (9001 bytes).
  assert.equal(validDatagramFrame(buildFrame([new Uint8Array(MAX_DATAGRAM + 1)])), false);

  // Declared length exceeds remaining bytes.
  const truncated = buildFrame([new Uint8Array([1, 2, 3, 4])]).subarray(0, KEY_LENGTH + 5);
  assert.equal(validDatagramFrame(truncated), false);

  // Trailing single byte after a valid datagram.
  const valid = buildFrame([new Uint8Array([1, 2, 3])]);
  const trailing = new Uint8Array(valid.length + 1);
  trailing.set(valid, 0);
  trailing[valid.length] = 0xff;
  assert.equal(validDatagramFrame(trailing), false);
});

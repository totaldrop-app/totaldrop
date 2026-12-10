// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Deterministic CBOR encoding and strict decoding tests including u64 values
// above 2^32, duplicate key rejection, trailing bytes, depth/key bounds.

import assert from "node:assert/strict";
import test from "node:test";
import {
  type CborValue,
  assertKnownKeys,
  decodeMap,
  encodeMap,
  optText,
  reqBytes,
  reqMap,
  reqText,
  reqU64,
} from "../src/cbor.ts";
import { hex } from "../src/pow.ts";

test("encodes deterministically in ascending key order including u64 timestamps", () => {
  const nested = new Map<number, CborValue>([
    [5, 0x00000001_0000002an],
    [1, new Uint8Array([0xde, 0xad])],
  ]);
  const encoded = encodeMap([
    [3, "hello"],
    [1, nested],
    [2, 1_800_000_000n],
    [4, true],
  ]);

  const decoded = decodeMap(encoded);
  const sub = reqMap(decoded, 1);
  assert.equal(hex(reqBytes(sub, 1, 2)), "dead");
  assert.equal(reqU64(sub, 5), 0x00000001_0000002an);
  assert.equal(reqU64(decoded, 2), 1_800_000_000n);
  assert.equal(reqText(decoded, 3), "hello");
  assert.equal(decoded.get(4), true);
  assert.equal(optText(decoded, 9), undefined);
});

test("matches exact StoreErrorBody deterministic CBOR bytes from Rust ciborium", () => {
  // {1: "too many requests"} = a1 01 71 "too many requests"
  const encoded = encodeMap([[1, "too many requests"]]);
  assert.equal(
    hex(encoded),
    "a10171746f6f206d616e79207265717565737473",
  );
  const decoded = decodeMap(encoded);
  assert.equal(reqText(decoded, 1), "too many requests");
});

test("rejects trailing bytes, duplicate keys, oversized messages, and non-map roots", () => {
  const valid = encodeMap([[1, "ok"]]);
  const trailing = new Uint8Array(valid.length + 1);
  trailing.set(valid, 0);
  assert.throws(() => decodeMap(trailing), /trailing/);

  // {1: "a", 1: "b"}
  assert.throws(
    () => decodeMap(new Uint8Array([0xa2, 0x01, 0x61, 0x61, 0x01, 0x61, 0x62])),
    /duplicate/,
  );

  // Non-canonical descending key order: {2: "b", 1: "a"}
  assert.throws(
    () => decodeMap(new Uint8Array([0xa2, 0x02, 0x61, 0x62, 0x01, 0x61, 0x61])),
    /non-canonical map key order/,
  );

  // Non-canonical overlong integer encoding: {1: 5} with 5 encoded as 0x18 0x05
  assert.throws(
    () => decodeMap(new Uint8Array([0xa1, 0x01, 0x18, 0x05])),
    /non-canonical CBOR integer/,
  );

  // Non-canonical 2-byte integer for 0xff
  assert.throws(
    () => decodeMap(new Uint8Array([0xa1, 0x01, 0x19, 0x00, 0xff])),
    /non-canonical CBOR integer/,
  );

  // Unknown key helper rejects unexpected fields
  const parsed = decodeMap(encodeMap([[1, "ok"], [99, "extra"]]));
  assert.throws(() => assertKnownKeys(parsed, new Set([1])), /unknown map key 99/);

  // Non-map root (unsigned int 1)
  assert.throws(() => decodeMap(new Uint8Array([0x01])), /map/);

  // Exceeds maxBytes
  assert.throws(() => decodeMap(new Uint8Array(17 * 1024)), /too large/);

  // Non-integer map key: {"a": 1}
  assert.throws(() => decodeMap(new Uint8Array([0xa1, 0x61, 0x61, 0x01])), /unsigned integer/);
});

test("preserves leading UTF-8 BOM verbatim on CBOR text decode", () => {
  const encoded = encodeMap([[1, "\uFEFFabc"]]);
  const decoded = decodeMap(encoded);
  assert.equal(reqText(decoded, 1), "\uFEFFabc");

  // Also verify raw wire CBOR bytes: {1: "\uFEFFabc"} = a1 01 66 ef bb bf 61 62 63
  const raw = new Uint8Array([0xa1, 0x01, 0x66, 0xef, 0xbb, 0xbf, 0x61, 0x62, 0x63]);
  assert.equal(reqText(decodeMap(raw), 1), "\uFEFFabc");
});

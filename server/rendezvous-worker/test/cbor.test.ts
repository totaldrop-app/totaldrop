// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Unit tests for src/cbor.ts bounds (#677). Run with `npm test` (node --test).

import assert from "node:assert/strict";
import { test } from "node:test";

import { CborError, MAX_ARRAY_ITEMS, decodeMap, encodeMap } from "../src/cbor.ts";

/** Wrap a raw CBOR value under unknown integer key 99 in a 1-entry map. */
function mapWithUnknown(valueBytes: Uint8Array): Uint8Array {
  // 0xa1 = 1-entry map, 0x18 0x63 = uint 99
  const out = new Uint8Array(3 + valueBytes.length);
  out[0] = 0xa1;
  out[1] = 0x18;
  out[2] = 0x63;
  out.set(valueBytes, 3);
  return out;
}

/** Encode a CBOR array of `n` zero integers (major 4 + n * 0x00). */
function cborZeroArray(n: number): Uint8Array {
  let head: number[];
  if (n < 24) head = [0x80 | n];
  else if (n < 256) head = [0x98, n];
  else head = [0x99, (n >> 8) & 0xff, n & 0xff];
  const out = new Uint8Array(head.length + n);
  out.set(head, 0);
  return out;
}

test("CBOR arrays beyond MAX_ARRAY_ITEMS are rejected", () => {
  const ok = mapWithUnknown(cborZeroArray(MAX_ARRAY_ITEMS));
  const decoded = decodeMap(ok);
  assert.equal(decoded.get(99)?.kind, "array");

  const tooMany = mapWithUnknown(cborZeroArray(MAX_ARRAY_ITEMS + 1));
  assert.throws(
    () => decodeMap(tooMany),
    (err: unknown) => err instanceof CborError && err.message === "too many array items",
  );
});

test("decodeMap enforces an optional pre-parse byte length bound", () => {
  const payload = encodeMap([
    [0, "add"],
    [1, "pake"],
    [2, new Uint8Array(256)],
  ]);
  assert.doesNotThrow(() => decodeMap(payload, payload.length));
  assert.throws(
    () => decodeMap(payload, payload.length - 1),
    (err: unknown) => err instanceof CborError && err.message === "message too large",
  );
});

test("CBOR nesting and map-key limits reject oversized shapes", () => {
  // 18 nested 1-element arrays exceed MAX_DEPTH = 16.
  const deep = new Uint8Array(19);
  deep.fill(0x81, 0, 18);
  deep[18] = 0x00;
  assert.throws(
    () => decodeMap(mapWithUnknown(deep)),
    (err: unknown) => err instanceof CborError && err.message === "nested too deeply",
  );

  // 65-key map exceeds MAX_MAP_KEYS = 64.
  const entries: [number, number][] = Array.from({ length: 65 }, (_, i) => [i, 0]);
  const bigMap = encodeMap(entries);
  assert.throws(
    () => decodeMap(bigMap),
    (err: unknown) => err instanceof CborError && err.message === "too many map keys",
  );
});

test("RFC 8949 reserved 1-byte simple values, u64 duplicate keys, and empty-leaf depth are rejected (#768)", () => {
  // 0xf8 0x1f = 1-byte simple(31), forbidden by RFC 8949 §3.3; 0xf8 0x20 = simple(32) is valid.
  assert.throws(
    () => decodeMap(mapWithUnknown(new Uint8Array([0xf8, 0x1f]))),
    (err: unknown) => err instanceof CborError && err.message === "reserved simple value",
  );
  assert.throws(
    () => decodeMap(mapWithUnknown(new Uint8Array([0xf8, 0x00]))),
    (err: unknown) => err instanceof CborError && err.message === "reserved simple value",
  );
  assert.doesNotThrow(() => decodeMap(mapWithUnknown(new Uint8Array([0xf8, 0x20]))));

  // Duplicate u64 keys above Number.MAX_SAFE_INTEGER (2^53 + 1 = 0x0020000000000001).
  const dupBigKey = new Uint8Array([
    0xa2, // 2-entry map
    0x1b, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x1b, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01,
  ]);
  assert.throws(
    () => decodeMap(dupBigKey),
    (err: unknown) => err instanceof CborError && err.message === "duplicate key",
  );

  // 16 nested empty arrays inside the outer map = 17 container levels (> MAX_DEPTH = 16).
  const emptyNested = new Uint8Array(16);
  emptyNested.fill(0x81, 0, 15);
  emptyNested[15] = 0x80;
  assert.throws(
    () => decodeMap(mapWithUnknown(emptyNested)),
    (err: unknown) => err instanceof CborError && err.message === "nested too deeply",
  );
});

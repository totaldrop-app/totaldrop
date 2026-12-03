// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Official BLAKE3 test vectors (0, 1, 64, 65, 1024, 1025, 2048 bytes) plus
// keyed_hash verification against Rust `blake3 1.8.7`.

import assert from "node:assert/strict";
import test from "node:test";
import { blake3Hash, blake3KeyedHash } from "../src/blake3.ts";
import { hex } from "../src/pow.ts";

function pattern(len: number): Uint8Array {
  const out = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    out[i] = i % 251;
  }
  return out;
}

const OFFICIAL_KEY = new TextEncoder().encode("whats the Elvish word for friend");

test("official BLAKE3 hash vectors across single-block, single-chunk, and multi-chunk lengths", () => {
  const cases: ReadonlyArray<readonly [number, string]> = [
    [0, "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"],
    [1, "2d3adedff11b61f14c886e35afa036736dcd87a74d27b5c1510225d0f592e213"],
    [64, "4eed7141ea4a5cd4b788606bd23f46e212af9cacebacdc7d1f4c6dc7f2511b98"],
    [65, "de1e5fa0be70df6d2be8fffd0e99ceaa8eb6e8c93a63f2d8d1c30ecb6b263dee"],
    [1024, "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7"],
    [1025, "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444"],
    [2048, "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a"],
    [4096, "015094013f57a5277b59d8475c0501042c0b642e531b0a1c8f58d2163229e969"],
  ];

  for (const [len, expected] of cases) {
    assert.equal(hex(blake3Hash(pattern(len))), expected, `hash mismatch at length ${len}`);
  }
});

test("official BLAKE3 keyed_hash vectors", () => {
  const cases: ReadonlyArray<readonly [number, string]> = [
    [0, "92b2b75604ed3c761f9d6f62392c8a9227ad0ea3f09573e783f1498a4ed60d26"],
    [64, "ba8ced36f327700d213f120b1a207a3b8c04330528586f414d09f2f7d9ccb7e6"],
    [1025, "357dc55de0c7e382c900fd6e320acc04146be01db6a8ce7210b7189bd664ea69"],
  ];

  for (const [len, expected] of cases) {
    assert.equal(
      hex(blake3KeyedHash(OFFICIAL_KEY, pattern(len))),
      expected,
      `keyed_hash mismatch at length ${len}`,
    );
  }
});

test("keyed_hash rejects non-32-byte key", () => {
  assert.throws(() => blake3KeyedHash(new Uint8Array(16), new Uint8Array(0)));
});

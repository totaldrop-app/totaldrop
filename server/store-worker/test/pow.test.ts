// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Canonical base64url, route parser, PoW MAC/solution, delete-token hash, and
// cross-implementation golden vector parity with Rust `totaldrop-crypto::link`.

import assert from "node:assert/strict";
import test from "node:test";
import {
  computePowMac,
  decodeB64Url,
  encodeB64Url,
  hashDeleteToken,
  hex,
  leadingZeroBits,
  parseContainerId,
  parseRoute,
  parseToken,
  powHash,
  sameBytes,
  verifyDeleteToken,
  verifyPow,
  verifyPowMac,
} from "../src/pow.ts";

test("canonical unpadded base64url rejects padding and non-canonical trailing bits", () => {
  for (let len = 0; len <= 48; len++) {
    const raw = new Uint8Array(len);
    for (let i = 0; i < len; i++) raw[i] = (i * 37) & 0xff;
    const enc = encodeB64Url(raw);
    assert.ok(!enc.includes("="));
    assert.deepEqual(decodeB64Url(enc), raw);
  }
  assert.equal(decodeB64Url("AA=="), null);
  assert.equal(decodeB64Url("A"), null);
  assert.equal(decodeB64Url("AB"), null);
  assert.deepEqual(decodeB64Url("AA"), new Uint8Array([0]));
  assert.equal(decodeB64Url("AAB"), null);
  assert.deepEqual(decodeB64Url("AAA"), new Uint8Array([0, 0]));
  assert.equal(parseContainerId("AAAAAAAAAAAAAAAAAAAAAB"), null);
  assert.ok(parseContainerId("AAAAAAAAAAAAAAAAAAAAAA") !== null);
  assert.equal(parseToken("A".repeat(42) + "B"), null);
  assert.ok(parseToken("A".repeat(43)) !== null);
});

test("leadingZeroBits covers 0..=256 boundaries", () => {
  assert.equal(leadingZeroBits(new Uint8Array(32)), 256);
  const d1 = new Uint8Array(32);
  d1[0] = 0x80;
  assert.equal(leadingZeroBits(d1), 0);
  const d2 = new Uint8Array(32);
  d2[1] = 0x0f;
  assert.equal(leadingZeroBits(d2), 12);
  const d3 = new Uint8Array(32);
  d3[31] = 0x01;
  assert.equal(leadingZeroBits(d3), 255);
});

test("PoW MAC, solution verification, delete token hash, and strict route parser", async () => {
  const secret = new Uint8Array(32).fill(0x11);
  const nonce = new Uint8Array(32).fill(0x22);
  const difficulty = 8;
  const expiresAt = 1_700_000_000n;
  const deleteToken = new Uint8Array(32).fill(0x33);

  const mac = await computePowMac(secret, nonce, difficulty, expiresAt);
  assert.ok(await verifyPowMac(secret, nonce, difficulty, expiresAt, mac));
  const tamperedMac = mac.slice();
  tamperedMac[0] = (tamperedMac[0] ?? 0) ^ 1;
  assert.ok(!(await verifyPowMac(secret, nonce, difficulty, expiresAt, tamperedMac)));
  await assert.rejects(
    () => computePowMac(new Uint8Array(16), nonce, difficulty, expiresAt),
    { name: "RangeError", message: /HMAC key must be 32 bytes/ },
  );

  // Cross-implementation golden vectors (exact match with crates/totaldrop-crypto/src/link.rs).
  const digest42 = await powHash(nonce, difficulty, expiresAt, mac, 42n);
  const delHash = await hashDeleteToken(deleteToken);
  assert.equal(hex(mac), "3f57564df7c38d37b6df8f14db9b40115a36f283b879bf2ac2ebdb0c06913801");
  assert.equal(hex(digest42), "11c19ca80400f0cd0ae41c9dc840b121ffc3bf4811662330a6216606512b9580");
  assert.equal(hex(delHash), "8eed23f9df90d6a18c2026645c5a7eb254bf2c7d0f79bfd41f8a26b12b46d742");
  assert.ok(await verifyDeleteToken(deleteToken, delHash));
  const badDel = deleteToken.slice();
  badDel[31] = (badDel[31] ?? 0) ^ 1;
  assert.ok(!(await verifyDeleteToken(badDel, delHash)));
  assert.ok(sameBytes(delHash, delHash));
  assert.ok(!sameBytes(delHash, mac));

  // Solve difficulty 8 and verify.
  let solved = -1n;
  for (let c = 0n; c < 100_000n; c++) {
    if (await verifyPow(nonce, difficulty, expiresAt, mac, c)) {
      solved = c;
      break;
    }
  }
  assert.ok(solved >= 0n);
  assert.ok(!(await verifyPow(nonce, 33, expiresAt, mac, solved)));

  // Route parsing parity.
  const id = encodeB64Url(new Uint8Array(16).fill(0x42));
  assert.deepEqual(parseRoute("/"), { kind: "health" });
  assert.deepEqual(parseRoute("/v0"), { kind: "health" });
  assert.deepEqual(parseRoute("/v0/store/challenge"), { kind: "challenge" });
  assert.deepEqual(parseRoute("/v0/store/alloc"), { kind: "alloc" });
  assert.equal(parseRoute(`/v0/store/${id}`)?.kind, "container");
  assert.equal(parseRoute(`/v0/store/${id}/manifest`)?.kind, "manifest");
  assert.equal(parseRoute(`/v0/store/${id}/finalize`)?.kind, "finalize");
  assert.equal(parseRoute(`/v0/store/${id}/report`)?.kind, "report");
  const chunk = parseRoute(`/v0/store/${id}/chunks/0/7`);
  assert.ok(chunk && chunk.kind === "chunk" && chunk.entry === 0 && chunk.index === 7);
  assert.equal(parseRoute(`/v0/store/${id}/chunks/01/0`), null);
  assert.equal(parseRoute(`/v0/store/${id}/chunks/100000/0`), null);
  assert.equal(parseRoute(`/v0/store/bad/manifest`), null);

  // Sanity log-free hex check.
  assert.equal(hex(mac).length, 64);
});

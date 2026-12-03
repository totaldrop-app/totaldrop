// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Full HTTP contract tests for `server/store-worker` using in-memory
// StoreIndexBackend + BlobStore mocks (verifying exact parity with Rust
// `server/totaldrop-store`).

import assert from "node:assert/strict";
import test from "node:test";
import { decodeMap, encodeMap, reqBytes, reqU64 } from "../src/cbor.ts";
import { RateLimiter, clientOf } from "../src/limit.ts";
import { encodeB64Url, hashDeleteToken, verifyPow } from "../src/pow.ts";
import {
  BANNER,
  MIN_TTL_SECS,
  ORIGIN_REJECTED,
  STORE_DEFAULTS,
  type BlobStore,
  type ContainerMeta,
  type StoreConfig,
  type StoreIndexBackend,
  type StoreRuntime,
  chunkBlobKey,
  handleStoreRequest,
  manifestBlobKey,
  runSweep,
} from "../src/store_logic.ts";

class MemoryIndex implements StoreIndexBackend {
  private readonly secret = crypto.getRandomValues(new Uint8Array(32));
  private readonly containers = new Map<string, ContainerMeta>();
  private readonly chunks = new Map<string, Map<string, number>>();
  private readonly nonces = new Map<string, number>();
  private readonly reports = new Map<string, string[]>();

  getMacSecret(): Uint8Array {
    return this.secret;
  }
  hasUsedNonce(nonceHex: string): boolean {
    return this.nonces.has(nonceHex);
  }
  recordUsedNonce(nonceHex: string, expiresAt: number): void {
    this.nonces.set(nonceHex, expiresAt);
  }
  getContainer(id: string): ContainerMeta | null {
    return this.containers.get(id) ?? null;
  }
  createContainer(meta: ContainerMeta): void {
    this.containers.set(meta.id, { ...meta });
    this.chunks.set(meta.id, new Map());
  }
  setManifestUploaded(id: string): void {
    const c = this.containers.get(id);
    if (c) c.hasManifest = true;
  }
  upsertChunk(id: string, entry: number, index: number, size: number, nextTotal: number): void {
    const c = this.containers.get(id);
    const map = this.chunks.get(id);
    if (c && map) {
      map.set(`${entry}/${index}`, size);
      c.uploadedChunkBytes = nextTotal;
    }
  }
  getChunkSize(id: string, entry: number, index: number): number | null {
    return this.chunks.get(id)?.get(`${entry}/${index}`) ?? null;
  }
  hasChunk(id: string, entry: number, index: number): boolean {
    return this.chunks.get(id)?.has(`${entry}/${index}`) ?? false;
  }
  finalizeContainer(id: string): void {
    const c = this.containers.get(id);
    if (c) {
      c.finalized = true;
      c.uploadToken = null;
    }
  }
  deleteContainer(id: string): string[] {
    const c = this.containers.get(id);
    if (!c) return [];
    const keys: string[] = [];
    if (c.hasManifest) keys.push(manifestBlobKey(id));
    const map = this.chunks.get(id);
    if (map) {
      for (const k of map.keys()) {
        const [e, i] = k.split("/");
        keys.push(chunkBlobKey(id, Number(e), Number(i)));
      }
    }
    this.containers.delete(id);
    this.chunks.delete(id);
    this.reports.delete(id);
    return keys;
  }
  recordReport(id: string, category: string): number {
    const list = this.reports.get(id) ?? [];
    if (list.length < 64) list.push(category);
    this.reports.set(id, list);
    return list.length;
  }
  containerCount(): number {
    return this.containers.size;
  }
  totalReservedBytes(): number {
    let sum = 0;
    for (const c of this.containers.values()) {
      sum += c.declaredBytes + c.manifestBytes;
    }
    return sum;
  }
  sweepExpired(nowSec: number): string[] {
    const keys: string[] = [];
    for (const [id, c] of [...this.containers.entries()]) {
      if (c.expiresAt <= nowSec) keys.push(...this.deleteContainer(id));
    }
    for (const [n, exp] of [...this.nonces.entries()]) {
      if (exp <= nowSec) this.nonces.delete(n);
    }
    return keys;
  }
  nextExpirySec(): number | null {
    let min: number | null = null;
    for (const c of this.containers.values()) {
      if (min === null || c.expiresAt < min) min = c.expiresAt;
    }
    return min;
  }
}

class MemoryBlobs implements BlobStore {
  readonly map = new Map<string, Uint8Array>();
  async put(key: string, data: Uint8Array): Promise<void> {
    this.map.set(key, data.slice());
  }
  async get(key: string): Promise<Uint8Array | null> {
    return this.map.get(key) ?? null;
  }
  async deleteMany(keys: string[]): Promise<void> {
    for (const k of keys) this.map.delete(k);
  }
}

function makeRuntime(overrides: Partial<StoreConfig> = {}, burst = 50) {
  let clockMs = 1_800_000_000_000;
  const index = new MemoryIndex();
  const blobs = new MemoryBlobs();
  const limiter = new RateLimiter({ burst, intervalMs: 60_000, maxClients: 100 });
  const rt: StoreRuntime = {
    config: { ...STORE_DEFAULTS, powDifficulty: 4, ...overrides },
    index,
    blobs,
    limiter,
    nowMs: () => clockMs,
  };
  return {
    rt,
    index,
    blobs,
    advanceSecs(s: number) {
      clockMs += s * 1000;
    },
  };
}

async function solveChallenge(rt: StoreRuntime, client: string) {
  const resp = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/challenge"),
    client,
    rt,
  );
  assert.equal(resp.status, 200);
  const map = decodeMap(new Uint8Array(await resp.arrayBuffer()));
  const nonce = reqBytes(map, 1, 32);
  const diff = Number(reqU64(map, 2));
  const exp = reqU64(map, 3);
  const mac = reqBytes(map, 4, 32);
  for (let c = 0n; c < 1_000_000n; c++) {
    if (verifyPow(nonce, diff, exp, mac, c)) {
      return new Map<number, bigint | Uint8Array>([
        [1, nonce],
        [2, BigInt(diff)],
        [3, exp],
        [4, mac],
        [5, c],
      ]);
    }
  }
  throw new Error("pow not solved");
}

test("Origin header returns 403 immediately without burning rate limit tokens", async () => {
  const { rt } = makeRuntime({}, 2);
  const client = clientOf("203.0.113.5");

  for (let i = 0; i < 5; i++) {
    const r = await handleStoreRequest(
      new Request("https://store.totaldrop.app/v0/store/challenge", {
        headers: { Origin: "https://evil.example" },
      }),
      client,
      rt,
    );
    assert.equal(r.status, 403);
    assert.equal(await r.text(), ORIGIN_REJECTED);
  }

  // Real client still has its full burst of 2.
  const r1 = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/challenge"),
    client,
    rt,
  );
  const r2 = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/challenge"),
    client,
    rt,
  );
  const r3 = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/challenge"),
    client,
    rt,
  );
  assert.equal(r1.status, 200);
  assert.equal(r2.status, 200);
  assert.equal(r3.status, 429);
});

test("full lifecycle: banner, PoW + replay guard, upload, finalize, GET, expiry + sweep, delete, report takedown", async () => {
  const { rt, blobs, index, advanceSecs } = makeRuntime({ autoTakedownReports: 2 }, 100);
  const client = clientOf("2001:db8:1:2::42");
  assert.equal(client, clientOf("2001:db8:1:2::9999"));

  // Health banner
  const banner = await handleStoreRequest(new Request("https://store.totaldrop.app/"), client, rt);
  assert.equal(banner.status, 200);
  assert.equal(await banner.text(), BANNER);

  // Solve challenge & allocate
  const pow = await solveChallenge(rt, client);
  const delTok = new Uint8Array(32).fill(0x55);
  const delHash = hashDeleteToken(delTok);
  const allocBody = encodeMap([
    [1, pow],
    [2, BigInt(MIN_TTL_SECS)],
    [3, delHash],
    [4, 64n],
    [5, 32n],
  ]);

  const allocResp = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      headers: { "content-type": "application/cbor" },
      body: allocBody,
    }),
    client,
    rt,
  );
  assert.equal(allocResp.status, 201);
  const allocMap = decodeMap(new Uint8Array(await allocResp.arrayBuffer()));
  const rawId = reqBytes(allocMap, 1, 16);
  const id = encodeB64Url(rawId);
  const uploadToken = reqBytes(allocMap, 2, 32);
  const upBearer = `Bearer ${encodeB64Url(uploadToken)}`;

  // Replaying the same PoW fails with 403.
  const replayResp = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      body: allocBody,
    }),
    client,
    rt,
  );
  assert.equal(replayResp.status, 403);

  // Unfinalized GET -> 404.
  assert.equal(
    (await handleStoreRequest(new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`), client, rt)).status,
    404,
  );

  // Upload manifest & chunk & finalize.
  const manifestCt = new Uint8Array(32).fill(0xaa);
  const chunkCt = new Uint8Array(32).fill(0xbb);
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
          method: "PUT",
          headers: { authorization: upBearer },
          body: manifestCt,
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`, {
          method: "PUT",
          headers: { authorization: upBearer },
          body: chunkCt,
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/finalize`, {
          method: "POST",
          headers: { authorization: upBearer },
        }),
        client,
        rt,
      )
    ).status,
    204,
  );

  // Download manifest & chunk -> 200.
  const gotM = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`),
    client,
    rt,
  );
  assert.equal(gotM.status, 200);
  assert.deepEqual(new Uint8Array(await gotM.arrayBuffer()), manifestCt);
  const gotC = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`),
    client,
    rt,
  );
  assert.equal(gotC.status, 200);
  assert.deepEqual(new Uint8Array(await gotC.arrayBuffer()), chunkCt);

  // Abuse reports: 2nd report triggers auto-takedown and deletes R2 blobs!
  const repBody = encodeMap([
    [1, "malware"],
    [2, "reported without key"],
  ]);
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/report`, {
          method: "POST",
          body: repBody,
        }),
        client,
        rt,
      )
    ).status,
    202,
  );
  assert.equal(blobs.map.size, 2);
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/report`, {
          method: "POST",
          body: repBody,
        }),
        client,
        rt,
      )
    ).status,
    202,
  );
  assert.equal(blobs.map.size, 0);
  assert.equal(index.containerCount(), 0);

  // Second container: test DELETE with wrong vs valid delete token.
  const pow2 = await solveChallenge(rt, client);
  const alloc2 = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      body: encodeMap([
        [1, pow2],
        [2, BigInt(MIN_TTL_SECS)],
        [3, delHash],
        [4, 32n],
        [5, 32n],
      ]),
    }),
    client,
    rt,
  );
  const m2 = decodeMap(new Uint8Array(await alloc2.arrayBuffer()));
  const id2 = encodeB64Url(reqBytes(m2, 1, 16));
  const up2 = `Bearer ${encodeB64Url(reqBytes(m2, 2, 32))}`;
  await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id2}/manifest`, {
      method: "PUT",
      headers: { authorization: up2 },
      body: manifestCt,
    }),
    client,
    rt,
  );
  await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id2}/finalize`, {
      method: "POST",
      headers: { authorization: up2 },
    }),
    client,
    rt,
  );
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id2}`, {
          method: "DELETE",
          headers: { authorization: `Bearer ${encodeB64Url(new Uint8Array(32))}` },
        }),
        client,
        rt,
      )
    ).status,
    403,
  );
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id2}`, {
          method: "DELETE",
          headers: { authorization: `Bearer ${encodeB64Url(delTok)}` },
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
  assert.equal(blobs.map.size, 0);

  // Third container: advance clock past TTL -> immediate 404 + alarm sweep hard-deletes R2 blobs!
  const pow3 = await solveChallenge(rt, client);
  const alloc3 = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      body: encodeMap([
        [1, pow3],
        [2, BigInt(MIN_TTL_SECS)],
        [3, delHash],
        [4, 32n],
        [5, 32n],
      ]),
    }),
    client,
    rt,
  );
  const m3 = decodeMap(new Uint8Array(await alloc3.arrayBuffer()));
  const id3 = encodeB64Url(reqBytes(m3, 1, 16));
  const up3 = `Bearer ${encodeB64Url(reqBytes(m3, 2, 32))}`;
  await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id3}/manifest`, {
      method: "PUT",
      headers: { authorization: up3 },
      body: manifestCt,
    }),
    client,
    rt,
  );
  await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id3}/finalize`, {
      method: "POST",
      headers: { authorization: up3 },
    }),
    client,
    rt,
  );
  assert.equal(blobs.map.size, 1);
  advanceSecs(MIN_TTL_SECS + 1);
  assert.equal(
    (await handleStoreRequest(new Request(`https://store.totaldrop.app/v0/store/${id3}/manifest`), client, rt)).status,
    404,
  );
  const purged = await runSweep(rt);
  assert.equal(purged, 1);
  assert.equal(blobs.map.size, 0);
  assert.equal(index.containerCount(), 0);
});

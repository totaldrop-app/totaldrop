// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Full HTTP contract tests for `server/store-worker` using in-memory
// StoreIndexBackend + BlobStore mocks (verifying exact parity with Rust
// `server/totaldrop-store`).

import assert from "node:assert/strict";
import test from "node:test";
import { type CborValue, decodeMap, encodeMap, reqBytes, reqText, reqU64 } from "../src/cbor.ts";
import { RateLimiter, TOO_MANY, clientOf } from "../src/limit.ts";
import { encodeB64Url, hashDeleteToken, verifyPow } from "../src/pow.ts";
import {
  BANNER,
  MAX_ENCRYPTED_CHUNK_BYTES,
  MAX_ENCRYPTED_MANIFEST_BYTES,
  MIN_ENCRYPTED_MANIFEST_BYTES,
  MAX_REPORTS_PER_CONTAINER,
  MAX_TTL_SECS,
  MIN_TTL_SECS,
  ORIGIN_REJECTED,
  STORE_DEFAULTS,
  type BlobStore,
  type BlobStream,
  type ContainerMeta,
  type EntryChunkStats,
  type PendingPut,
  type StoreConfig,
  type StoreIndexBackend,
  type StoreRuntime,
  chunkBlobKey,
  createStoreCoordinator,
  edgePrecheck,
  effectiveExpiry,
  handleStoreRequest,
  handleWorkerRequest,
  manifestBlobKey,
  parseContentLength,
  runSweep,
} from "../src/store_logic.ts";

async function collectStream(stream: ReadableStream<Uint8Array>): Promise<Uint8Array> {
  const reader = stream.getReader();
  const parts: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (!value) continue;
    parts.push(value);
    total += value.byteLength;
  }
  const out = new Uint8Array(total);
  let off = 0;
  for (const p of parts) {
    out.set(p, off);
    off += p.byteLength;
  }
  return out;
}

function bytesToStream(data: Uint8Array): BlobStream {
  const copy = data.slice();
  return {
    size: copy.byteLength,
    body: new ReadableStream<Uint8Array>({
      start(controller) {
        if (copy.byteLength > 0) controller.enqueue(copy);
        controller.close();
      },
    }),
  };
}

class MemoryIndex implements StoreIndexBackend {
  private readonly secret = crypto.getRandomValues(new Uint8Array(32));
  private readonly containers = new Map<string, ContainerMeta>();
  private readonly chunks = new Map<string, Map<string, number>>();
  private readonly nonces = new Map<string, number>();
  private readonly reports = new Map<string, Map<string, string>>();
  readonly pendingBlobDeletes = new Set<string>();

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
  insertChunk(id: string, entry: number, index: number, size: number, nextTotal: number): void {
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
  chunkCount(id: string): number {
    return this.chunks.get(id)?.size ?? 0;
  }
  getEntryChunkStats(id: string, entry: number): EntryChunkStats {
    const map = this.chunks.get(id);
    if (!map) return { maxIndex: null, finalIndex: null };
    let maxIndex: number | null = null;
    let finalIndex: number | null = null;
    const prefix = `${entry}/`;
    for (const [k, size] of map.entries()) {
      if (!k.startsWith(prefix)) continue;
      const idx = Number(k.slice(prefix.length));
      if (maxIndex === null || idx > maxIndex) maxIndex = idx;
      if (size < MAX_ENCRYPTED_CHUNK_BYTES) {
        if (finalIndex === null || idx < finalIndex) finalIndex = idx;
      }
    }
    return { maxIndex, finalIndex };
  }
  finalizeContainer(id: string): void {
    const c = this.containers.get(id);
    if (c) {
      c.finalized = true;
      c.uploadToken = null;
      c.uploaderClientHash = null;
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
    for (const k of keys) this.pendingBlobDeletes.add(k);
    this.containers.delete(id);
    this.chunks.delete(id);
    this.reports.delete(id);
    return keys;
  }
  listPendingBlobDeletes(limit: number): string[] {
    return [...this.pendingBlobDeletes].sort().slice(0, limit);
  }
  ackPendingBlobDeletes(keys: string[]): void {
    for (const k of keys) this.pendingBlobDeletes.delete(k);
  }
  hasPendingBlobDeletes(): boolean {
    return this.pendingBlobDeletes.size > 0;
  }
  recordReport(id: string, reporterHash: string, category: string): number {
    if (!this.containers.has(id)) return 0;
    const map = this.reports.get(id) ?? new Map<string, string>();
    if (!map.has(reporterHash) && map.size < MAX_REPORTS_PER_CONTAINER) {
      map.set(reporterHash, category);
    }
    this.reports.set(id, map);
    return map.size;
  }
  containerCount(): number {
    return this.containers.size;
  }
  chunkRowCount(): number {
    let total = 0;
    for (const m of this.chunks.values()) total += m.size;
    return total;
  }
  finalizedBytes(): number {
    let sum = 0;
    for (const c of this.containers.values()) {
      if (c.finalized) sum += c.manifestBytes + c.uploadedChunkBytes;
    }
    return sum;
  }
  unfinalizedReservedBytes(): number {
    let sum = 0;
    for (const c of this.containers.values()) {
      if (!c.finalized) sum += c.declaredBytes + c.manifestBytes;
    }
    return sum;
  }
  clientUnfinalizedBytes(clientHash: string): number {
    let sum = 0;
    for (const c of this.containers.values()) {
      if (!c.finalized && c.uploaderClientHash === clientHash) {
        sum += c.declaredBytes + c.manifestBytes;
      }
    }
    return sum;
  }
  listExpiredContainers(nowSec: number): string[] {
    const expired: string[] = [];
    for (const [id, c] of this.containers.entries()) {
      if (effectiveExpiry(c) <= nowSec) expired.push(id);
    }
    return expired;
  }
  sweepUsedNonces(nowSec: number): void {
    for (const [n, exp] of [...this.nonces.entries()]) {
      if (exp <= nowSec) this.nonces.delete(n);
    }
  }
  sweepExpired(nowSec: number): string[] {
    const keys: string[] = [];
    for (const id of this.listExpiredContainers(nowSec)) {
      keys.push(...this.deleteContainer(id));
    }
    this.sweepUsedNonces(nowSec);
    return keys;
  }
  nextExpirySec(): number | null {
    let min: number | null = null;
    for (const c of this.containers.values()) {
      const exp = effectiveExpiry(c);
      if (min === null || exp < min) min = exp;
    }
    return min;
  }
}

class MemoryBlobs implements BlobStore {
  readonly map = new Map<string, Uint8Array>();
  async putStream(
    key: string,
    body: ReadableStream<Uint8Array>,
    contentLength: number,
  ): Promise<void> {
    const data = await collectStream(body);
    assert.equal(data.byteLength, contentLength);
    this.map.set(key, data);
  }
  async getStream(key: string): Promise<BlobStream | null> {
    const data = this.map.get(key);
    return data ? bytesToStream(data) : null;
  }
  async deleteMany(keys: string[]): Promise<void> {
    for (const k of keys) this.map.delete(k);
  }
}

class DeferredBlobs implements BlobStore {
  readonly map = new Map<string, Uint8Array>();
  private readonly pending: Array<{ key: string; resolve: () => void; reject: (err: Error) => void }> = [];
  private readonly waiters: Array<() => void> = [];
  private onPutHook: ((key: string) => void) | null = null;

  setOnPutHook(hook: ((key: string) => void) | null): void {
    this.onPutHook = hook;
  }

  async putStream(
    key: string,
    body: ReadableStream<Uint8Array>,
    contentLength: number,
  ): Promise<void> {
    const data = await collectStream(body);
    assert.equal(data.byteLength, contentLength);
    this.map.set(key, data);
    if (this.onPutHook) {
      this.onPutHook(key);
    }
    const done = new Promise<void>((resolve, reject) => {
      this.pending.push({ key, resolve, reject });
    });
    while (this.waiters.length > 0) {
      this.waiters.shift()?.();
    }
    await done;
  }

  async waitForPut(): Promise<void> {
    if (this.pending.length > 0) return;
    await new Promise<void>((resolve) => {
      this.waiters.push(resolve);
    });
  }

  async getStream(key: string): Promise<BlobStream | null> {
    const data = this.map.get(key);
    return data ? bytesToStream(data) : null;
  }

  async deleteMany(keys: string[]): Promise<void> {
    for (const k of keys) this.map.delete(k);
  }

  get pendingCount(): number {
    return this.pending.length;
  }

  releaseNext(): string | null {
    const item = this.pending.shift();
    if (!item) return null;
    item.resolve();
    return item.key;
  }

  rejectNext(message: string): string | null {
    const item = this.pending.shift();
    if (!item) return null;
    item.reject(new Error(message));
    return item.key;
  }
}

function makeRuntime(
  overrides: Partial<StoreConfig> = {},
  burst = 50,
  customBlobs?: BlobStore,
) {
  let clockMs = 1_800_000_000_000;
  const index = new MemoryIndex();
  const blobs = customBlobs ?? new MemoryBlobs();
  const limiter = new RateLimiter({ burst, intervalMs: 60_000, maxClients: 100 });
  const containerLocks = new Map<string, Promise<void>>();
  const pendingPuts = new Map<string, PendingPut>();
  const rt: StoreRuntime = {
    config: { ...STORE_DEFAULTS, powDifficulty: 4, ...overrides },
    index,
    blobs,
    limiter,
    nowMs: () => clockMs,
    containerLocks,
    pendingPuts,
  };
  return {
    rt,
    index,
    blobs: blobs as MemoryBlobs,
    containerLocks,
    advanceSecs(s: number) {
      clockMs += s * 1000;
    },
  };
}

async function solveChallenge(rt: StoreRuntime, client: string): Promise<Map<number, CborValue>> {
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
    if (await verifyPow(nonce, diff, exp, mac, c)) {
      return new Map<number, CborValue>([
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
  const delHash = await hashDeleteToken(delTok);
  const allocBody = encodeMap([
    [1, pow],
    [2, BigInt(MIN_TTL_SECS)],
    [3, delHash],
    [4, 64n],
    [5, 64n],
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
  const manifestCt = new Uint8Array(64).fill(0xaa);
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

  // Abuse reports: duplicate report from the same client is deduplicated
  // idempotently without triggering auto-takedown; a second distinct client
  // triggers auto-takedown and deletes R2 blobs!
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
  assert.equal(blobs.map.size, 2, "duplicate report from same client must not trigger takedown");
  assert.equal(index.containerCount(), 1);
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/report`, {
          method: "POST",
          body: repBody,
        }),
        clientOf("198.51.100.99"),
        rt,
      )
    ).status,
    202,
  );
  assert.equal(blobs.map.size, 0);
  assert.equal(index.containerCount(), 0);

  // Second container: test unfinalized report 404 and DELETE with wrong vs valid delete token.
  const pow2 = await solveChallenge(rt, client);
  const alloc2 = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      body: encodeMap([
        [1, pow2],
        [2, BigInt(MIN_TTL_SECS)],
        [3, delHash],
        [4, 32n],
        [5, 64n],
      ]),
    }),
    client,
    rt,
  );
  const m2 = decodeMap(new Uint8Array(await alloc2.arrayBuffer()));
  const id2 = encodeB64Url(reqBytes(m2, 1, 16));
  const up2 = `Bearer ${encodeB64Url(reqBytes(m2, 2, 32))}`;
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id2}/report`, {
          method: "POST",
          body: repBody,
        }),
        client,
        rt,
      )
    ).status,
    404,
    "unfinalized container must not accept abuse reports",
  );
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
        [5, 64n],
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

async function settleTurns(): Promise<void> {
  // Yield a few macrotasks so queued requests reach the per-container lock.
  for (let i = 0; i < 4; i++) {
    await new Promise<void>((resolve) => setTimeout(resolve, 2));
  }
}

async function allocTestContainer(
  rt: StoreRuntime,
  client: string,
  declaredBytes: bigint,
  manifestBytes: bigint,
  delTok: Uint8Array,
) {
  const pow = await solveChallenge(rt, client);
  const allocResp = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      body: encodeMap([
        [1, pow],
        [2, BigInt(MIN_TTL_SECS)],
        [3, await hashDeleteToken(delTok)],
        [4, declaredBytes],
        [5, manifestBytes],
      ]),
    }),
    client,
    rt,
  );
  assert.equal(allocResp.status, 201);
  const m = decodeMap(new Uint8Array(await allocResp.arrayBuffer()));
  const id = encodeB64Url(reqBytes(m, 1, 16));
  const upBearer = `Bearer ${encodeB64Url(reqBytes(m, 2, 32))}`;
  return { id, upBearer };
}

test("concurrent PUT /chunks exceeding declaredBytes cannot bypass quota or leave orphan blobs", async () => {
  const deferred = new DeferredBlobs();
  const { rt, index, containerLocks } = makeRuntime({}, 100, deferred);
  const client = clientOf("198.51.100.10");
  const delTok = new Uint8Array(32).fill(0x71);
  const { id, upBearer } = await allocTestContainer(rt, client, 64n, 64n, delTok);

  const chunkA = new Uint8Array(48).fill(0x11);
  const chunkB = new Uint8Array(48).fill(0x22);
  const chunkC = new Uint8Array(48).fill(0x33);

  // Fire three 48-byte concurrent chunk uploads (with Content-Length, across
  // distinct entries) against declaredBytes=64. authorizePut reserves pending
  // bytes so only one enters R2 streaming while the other two reject 413 immediately.
  const p0 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "48" },
      body: chunkA,
    }),
    client,
    rt,
  );
  const p1 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/1/0`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "48" },
      body: chunkB,
    }),
    client,
    rt,
  );
  const p2 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/2/0`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "48" },
      body: chunkC,
    }),
    client,
    rt,
  );

  await deferred.waitForPut();
  await settleTurns();
  assert.equal(deferred.pendingCount, 1);
  const winnerKey = deferred.releaseNext();
  assert.ok(winnerKey !== null);

  const [r0, r1, r2] = await Promise.all([p0, p1, p2]);
  const statuses = [r0.status, r1.status, r2.status].sort((a, b) => a - b);
  assert.deepEqual(statuses, [204, 413, 413]);
  assert.equal(deferred.map.size, 1);
  assert.ok(deferred.map.has(winnerKey));
  assert.equal(index.getContainer(id)?.uploadedChunkBytes, 48);
  assert.equal(index.chunkRowCount(), 1);
  assert.equal(containerLocks.size, 0);

  // Also test headerless concurrent PUTs (cl === null): all three stream without
  // blocking the DO, then commitPut enforces quota and cleans up both orphans!
  const c2 = await allocTestContainer(rt, client, 64n, 64n, delTok);
  const q0 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: c2.upBearer },
      body: chunkA,
    }),
    client,
    rt,
  );
  const q1 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/chunks/1/0`, {
      method: "PUT",
      headers: { authorization: c2.upBearer },
      body: chunkB,
    }),
    client,
    rt,
  );
  const q2 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/chunks/2/0`, {
      method: "PUT",
      headers: { authorization: c2.upBearer },
      body: chunkC,
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  await settleTurns();
  while (deferred.pendingCount > 0) {
    deferred.releaseNext();
    await settleTurns();
  }
  const [s0, s1, s2] = await Promise.all([q0, q1, q2]);
  assert.deepEqual([s0.status, s1.status, s2.status].sort((a, b) => a - b), [204, 413, 413]);
  assert.equal(index.getContainer(c2.id)?.uploadedChunkBytes, 48);
  assert.equal(deferred.map.size, 2); // 1 from first container + 1 from c2 (0 orphans!)
});

test("DELETE racing in-flight PUT /chunks and PUT /manifest leaves zero orphan blobs or rows", async () => {
  const deferred = new DeferredBlobs();
  const { rt, index, containerLocks } = makeRuntime({}, 100, deferred);
  const client = clientOf("198.51.100.11");
  const delTok = new Uint8Array(32).fill(0x72);
  const delBearer = `Bearer ${encodeB64Url(delTok)}`;

  // Case 1: DELETE completes immediately while PUT /chunks is streaming to R2;
  // when PUT finishes and calls commitPut, commitPut returns 404 and deletes the orphan!
  const c1 = await allocTestContainer(rt, client, 64n, 64n, delTok);
  const putChunk = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c1.id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: c1.upBearer, "content-length": "32" },
      body: new Uint8Array(32).fill(0xaa),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  assert.equal(deferred.pendingCount, 1);

  const del1 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c1.id}`, {
      method: "DELETE",
      headers: { authorization: delBearer },
    }),
    client,
    rt,
  );
  const delRes1 = await del1;
  assert.equal(delRes1.status, 204);
  assert.equal(deferred.releaseNext(), chunkBlobKey(c1.id, 0, 0));
  const putRes1 = await putChunk;
  assert.equal(putRes1.status, 404);
  assert.equal(deferred.map.size, 0);
  assert.equal(index.containerCount(), 0);
  assert.equal(index.chunkRowCount(), 0);
  assert.equal(containerLocks.size, 0);

  // Case 2: DELETE completes immediately while PUT /manifest is streaming to R2.
  const c2 = await allocTestContainer(rt, client, 64n, 64n, delTok);
  const putMan = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/manifest`, {
      method: "PUT",
      headers: { authorization: c2.upBearer, "content-length": "64" },
      body: new Uint8Array(64).fill(0xbb),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  assert.equal(deferred.pendingCount, 1);

  const del2 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}`, {
      method: "DELETE",
      headers: { authorization: delBearer },
    }),
    client,
    rt,
  );
  const delRes2 = await del2;
  assert.equal(delRes2.status, 204);
  assert.equal(deferred.releaseNext(), manifestBlobKey(c2.id));
  const putManRes = await putMan;
  assert.equal(putManRes.status, 404);
  assert.equal(deferred.map.size, 0);
  assert.equal(index.containerCount(), 0);
  assert.equal(containerLocks.size, 0);

  // Case 3: Defense-in-depth post-blobs.put check cleans up if container vanishes during R2 I/O.
  const c3 = await allocTestContainer(rt, client, 64n, 64n, delTok);
  deferred.setOnPutHook(() => {
    index.deleteContainer(c3.id);
  });
  const putVanished = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c3.id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: c3.upBearer, "content-length": "32" },
      body: new Uint8Array(32).fill(0xcc),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  deferred.setOnPutHook(null);
  assert.equal(deferred.releaseNext(), chunkBlobKey(c3.id, 0, 0));
  const vanishedRes = await putVanished;
  assert.equal(vanishedRes.status, 404);
  assert.equal(deferred.map.size, 0);
  assert.equal(index.containerCount(), 0);
  assert.equal(index.chunkRowCount(), 0);
  assert.equal(containerLocks.size, 0);
});

test("POST /finalize racing in-flight PUT /chunks cannot mutate finalized container or expose late chunks", async () => {
  const deferred = new DeferredBlobs();
  const { rt, index, containerLocks } = makeRuntime({}, 100, deferred);
  const client = clientOf("198.51.100.12");
  const delTok = new Uint8Array(32).fill(0x73);
  const { id, upBearer } = await allocTestContainer(rt, client, 128n, 64n, delTok);

  // Upload manifest first.
  const manPut = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "64" },
      body: new Uint8Array(64).fill(0xdd),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  assert.equal(deferred.releaseNext(), manifestBlobKey(id));
  assert.equal((await manPut).status, 204);

  // Start chunk 0/0 (paused in R2 stream), then concurrently issue POST /finalize and PUT chunk 0/1.
  const put0 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "32" },
      body: new Uint8Array(32).fill(0x01),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  assert.equal(deferred.pendingCount, 1);

  // Finalize runs immediately without blocking on R2 I/O -> 204.
  const finRes = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/finalize`, {
      method: "POST",
      headers: { authorization: upBearer },
    }),
    client,
    rt,
  );
  assert.equal(finRes.status, 204);

  // Subsequent PUT 0/1 is rejected 409 immediately before touching R2.
  const r1 = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/1`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "32" },
      body: new Uint8Array(32).fill(0x02),
    }),
    client,
    rt,
  );
  assert.equal(r1.status, 409);

  // When in-flight PUT 0/0 finishes streaming, commitPut rejects 409 and deletes the orphan!
  assert.equal(deferred.releaseNext(), chunkBlobKey(id, 0, 0));
  const r0 = await put0;
  assert.equal(r0.status, 409);
  assert.ok(!deferred.map.has(chunkBlobKey(id, 0, 0)));
  assert.ok(!deferred.map.has(chunkBlobKey(id, 0, 1)));
  assert.equal(
    (await handleStoreRequest(new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`), client, rt)).status,
    404,
  );
  assert.equal(
    (await handleStoreRequest(new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/1`), client, rt)).status,
    404,
  );
  assert.equal(containerLocks.size, 0);

  // Defense-in-depth: if container becomes finalized mid-R2 put, chunk is rolled back and not exposed.
  const c2 = await allocTestContainer(rt, client, 128n, 64n, delTok);
  const m2 = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/manifest`, {
      method: "PUT",
      headers: { authorization: c2.upBearer },
      body: new Uint8Array(64).fill(0xee),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  assert.equal(deferred.releaseNext(), manifestBlobKey(c2.id));
  assert.equal((await m2).status, 204);

  deferred.setOnPutHook(() => {
    index.finalizeContainer(c2.id);
  });
  const lateChunk = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: c2.upBearer },
      body: new Uint8Array(32).fill(0x09),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  deferred.setOnPutHook(null);
  assert.equal(deferred.releaseNext(), chunkBlobKey(c2.id, 0, 0));
  assert.equal((await lateChunk).status, 409);
  assert.ok(!deferred.map.has(chunkBlobKey(c2.id, 0, 0)));
  assert.equal(
    (await handleStoreRequest(new Request(`https://store.totaldrop.app/v0/store/${c2.id}/chunks/0/0`), client, rt)).status,
    404,
  );

  // Clean handling of R2 put error leaves SQLite and R2 clean.
  const c3 = await allocTestContainer(rt, client, 128n, 64n, delTok);
  const failPut = handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c3.id}/manifest`, {
      method: "PUT",
      headers: { authorization: c3.upBearer },
      body: new Uint8Array(64).fill(0xff),
    }),
    client,
    rt,
  );
  await deferred.waitForPut();
  assert.equal(deferred.rejectNext("r2 unavailable"), manifestBlobKey(c3.id));
  assert.equal((await failPut).status, 503);
  assert.ok(!deferred.map.has(manifestBlobKey(c3.id)));
  assert.equal(index.getContainer(c3.id)?.hasManifest, false);
  assert.equal(containerLocks.size, 0);
});

test("unauthenticated PUT /manifest rejects without draining or buffering multi-MiB body stream", async () => {
  const { rt } = makeRuntime({}, 100);
  const client = clientOf("198.51.100.13");
  const missingId = encodeB64Url(new Uint8Array(16).fill(0x5a));

  const makeLazyStream = () => {
    let pulledBytes = 0;
    let emitted = 0;
    const stream = new ReadableStream<Uint8Array<ArrayBuffer>>(
      {
        pull(controller) {
          if (emitted >= 4) {
            controller.close();
            return;
          }
          const chunk = new Uint8Array(1024 * 1024);
          pulledBytes += chunk.byteLength;
          emitted++;
          controller.enqueue(chunk);
        },
      },
      { highWaterMark: 0 },
    );
    return { stream, getPulledBytes: () => pulledBytes };
  };

  // Nonexistent container -> 404 without pulling a single byte from the stream.
  const s1 = makeLazyStream();
  const req1 = new Request(`https://store.totaldrop.app/v0/store/${missingId}/manifest`, {
    method: "PUT",
    body: s1.stream,
    duplex: "half",
  });
  const resp1 = await handleStoreRequest(req1, client, rt);
  assert.equal(resp1.status, 404);
  assert.equal(req1.bodyUsed, false);
  assert.equal(s1.getPulledBytes(), 0);
  await s1.stream.cancel();

  // Existing container with missing/wrong upload token -> 403 without pulling a single byte.
  const delTok = new Uint8Array(32).fill(0x75);
  const { id } = await allocTestContainer(rt, client, 64n, 64n, delTok);
  const s2 = makeLazyStream();
  const req2 = new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
    method: "PUT",
    headers: { authorization: `Bearer ${encodeB64Url(new Uint8Array(32))}` },
    body: s2.stream,
    duplex: "half",
  });
  const resp2 = await handleStoreRequest(req2, client, rt);
  assert.equal(resp2.status, 403);
  assert.equal(req2.bodyUsed, false);
  assert.equal(s2.getPulledBytes(), 0);
  await s2.stream.cancel();
});

test("HTTP contract parity: query strings, disallowed methods with body, finalize body, oversized alloc, and Content-Length", async () => {
  const { rt } = makeRuntime({}, 100);
  const client = clientOf("198.51.100.14");
  const delTok = new Uint8Array(32).fill(0x74);

  // Health with query string -> 404; without query -> 200 with explicit Content-Length.
  const okBanner = await handleStoreRequest(new Request("https://store.totaldrop.app/"), client, rt);
  assert.equal(okBanner.status, 200);
  assert.equal(okBanner.headers.get("content-length"), String(new TextEncoder().encode(BANNER).byteLength));
  assert.equal(
    (await handleStoreRequest(new Request("https://store.totaldrop.app/?foo=bar"), client, rt)).status,
    404,
  );
  assert.equal(
    (await handleStoreRequest(new Request("https://store.totaldrop.app/v0?foo=bar"), client, rt)).status,
    404,
  );

  // Origin 403 carries explicit Content-Length.
  const originResp = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/challenge", {
      headers: { Origin: "https://evil.example" },
    }),
    client,
    rt,
  );
  assert.equal(originResp.status, 403);
  assert.equal(
    originResp.headers.get("content-length"),
    String(new TextEncoder().encode(ORIGIN_REJECTED).byteLength),
  );

  // Disallowed methods with non-empty body -> 405.
  assert.equal(
    (
      await handleStoreRequest(
        new Request("https://store.totaldrop.app/", { method: "POST", body: "x" }),
        client,
        rt,
      )
    ).status,
    405,
  );
  assert.equal(
    (
      await handleStoreRequest(
        new Request("https://store.totaldrop.app/v0/store/challenge", { method: "DELETE", body: "x" }),
        client,
        rt,
      )
    ).status,
    405,
  );

  // Oversized declared_bytes (> 1 GiB) and manifest_bytes (> MAX_ENCRYPTED_MANIFEST_BYTES) -> 413.
  const powBigDecl = await solveChallenge(rt, client);
  assert.equal(
    (
      await handleStoreRequest(
        new Request("https://store.totaldrop.app/v0/store/alloc", {
          method: "POST",
          body: encodeMap([
            [1, powBigDecl],
            [2, BigInt(MIN_TTL_SECS)],
            [3, await hashDeleteToken(delTok)],
            [4, 1_073_741_825n],
            [5, 64n],
          ]),
        }),
        client,
        rt,
      )
    ).status,
    413,
  );
  const powBigMan = await solveChallenge(rt, client);
  assert.equal(
    (
      await handleStoreRequest(
        new Request("https://store.totaldrop.app/v0/store/alloc", {
          method: "POST",
          body: encodeMap([
            [1, powBigMan],
            [2, BigInt(MIN_TTL_SECS)],
            [3, await hashDeleteToken(delTok)],
            [4, 32n],
            [5, BigInt(MAX_ENCRYPTED_MANIFEST_BYTES + 1)],
          ]),
        }),
        client,
        rt,
      )
    ).status,
    413,
  );
  // Undersized manifest_bytes (< MIN_ENCRYPTED_MANIFEST_BYTES = 40) -> 400.
  const powSmallMan = await solveChallenge(rt, client);
  assert.equal(
    (
      await handleStoreRequest(
        new Request("https://store.totaldrop.app/v0/store/alloc", {
          method: "POST",
          body: encodeMap([
            [1, powSmallMan],
            [2, BigInt(MIN_TTL_SECS)],
            [3, await hashDeleteToken(delTok)],
            [4, 32n],
            [5, BigInt(MIN_ENCRYPTED_MANIFEST_BYTES - 1)],
          ]),
        }),
        client,
        rt,
      )
    ).status,
    400,
  );

  // POST /finalize with non-empty body -> 400.
  const { id, upBearer } = await allocTestContainer(rt, client, 64n, 64n, delTok);
  const finNonEmpty = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/finalize`, {
      method: "POST",
      headers: { authorization: upBearer },
      body: "x",
    }),
    client,
    rt,
  );
  assert.equal(finNonEmpty.status, 400);
  const errBytes = new Uint8Array(await finNonEmpty.arrayBuffer());
  assert.equal(finNonEmpty.headers.get("content-length"), String(errBytes.byteLength));
});

test("rejects non-OWS Unicode whitespace in Content-Length and Authorization, bare trailing '?', and non-empty DELETE bodies", async () => {
  const { rt } = makeRuntime({}, 100);
  const client = clientOf("198.51.100.15");
  const delTok = new Uint8Array(32).fill(0x76);
  const delBearer = `Bearer ${encodeB64Url(delTok)}`;
  const { id, upBearer } = await allocTestContainer(rt, client, 64n, 64n, delTok);

  // 1. Non-OWS Unicode whitespace in Content-Length (U+00A0 NBSP) -> 400 ("malformed content-length").
  const nbspPutCl = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
      method: "PUT",
      headers: {
        authorization: upBearer,
        "content-length": "\u00A064\u00A0",
      },
      body: new Uint8Array(64).fill(0x11),
    }),
    client,
    rt,
  );
  assert.equal(nbspPutCl.status, 400);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await nbspPutCl.arrayBuffer())), 1),
    "malformed content-length",
  );

  // Also reject non-OWS Content-Length on POST /alloc before CBOR decoding.
  const nbspAllocCl = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      headers: { "content-length": "\u00A01\u00A0" },
      body: new Uint8Array([0xff]),
    }),
    client,
    rt,
  );
  assert.equal(nbspAllocCl.status, 400);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await nbspAllocCl.arrayBuffer())), 1),
    "malformed content-length",
  );

  // 2. Non-OWS Unicode whitespace in Authorization (U+00A0 NBSP) -> 403 ("invalid upload token").
  const nbspAuth = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
      method: "PUT",
      headers: { authorization: `\u00A0${upBearer}` },
      body: new Uint8Array(64).fill(0x11),
    }),
    client,
    rt,
  );
  assert.equal(nbspAuth.status, 403);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await nbspAuth.arrayBuffer())), 1),
    "invalid upload token",
  );

  // Valid ASCII OWS (SP / HTAB) on Content-Length & Authorization still succeeds.
  const asciiOwsPut = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
      method: "PUT",
      headers: {
        authorization: `\t${upBearer}\t`,
        "content-length": " 64 ",
      },
      body: new Uint8Array(64).fill(0x22),
    }),
    client,
    rt,
  );
  assert.equal(asciiOwsPut.status, 204);

  const finResp = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/finalize`, {
      method: "POST",
      headers: { authorization: upBearer },
    }),
    client,
    rt,
  );
  assert.equal(finResp.status, 204);

  // 3. Bare trailing '?' query delimiter returns 404 on /, /v0, and /v0/store/challenge.
  for (const bareUrl of [
    "https://store.totaldrop.app/?",
    "https://store.totaldrop.app/v0?",
    "https://store.totaldrop.app/v0/store/challenge?",
  ]) {
    assert.equal((await handleStoreRequest(new Request(bareUrl), client, rt)).status, 404);
  }

  // 4. DELETE /v0/store/<id> with non-empty body -> 413 preserving container (matches Rust).
  const delWithBody = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}`, {
      method: "DELETE",
      headers: { authorization: delBearer },
      body: "x",
    }),
    client,
    rt,
  );
  assert.equal(delWithBody.status, 413);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await delWithBody.arrayBuffer())), 1),
    "payload too large",
  );

  // DELETE /v0/store/<id> with Content-Length > 0 and lazy stream rejects 413 without pulling bytes.
  let pulledBytes = 0;
  let emitted = 0;
  const lazyStream = new ReadableStream<Uint8Array<ArrayBuffer>>(
    {
      pull(controller) {
        if (emitted >= 1) {
          controller.close();
          return;
        }
        const chunk = new Uint8Array(64);
        pulledBytes += chunk.byteLength;
        emitted++;
        controller.enqueue(chunk);
      },
    },
    { highWaterMark: 0 },
  );
  const delLazyReq = new Request(`https://store.totaldrop.app/v0/store/${id}`, {
    method: "DELETE",
    headers: {
      authorization: delBearer,
      "content-length": "64",
    },
    body: lazyStream,
    duplex: "half",
  });
  const delLazyResp = await handleStoreRequest(delLazyReq, client, rt);
  assert.equal(delLazyResp.status, 413);
  assert.equal(delLazyReq.bodyUsed, false);
  assert.equal(pulledBytes, 0);
  await lazyStream.cancel();

  // Container MUST still be preserved and readable after rejected DELETEs.
  assert.equal(
    (await handleStoreRequest(new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`), client, rt)).status,
    200,
  );

  // Empty DELETE with valid token still deletes cleanly (204).
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}`, {
          method: "DELETE",
          headers: { authorization: delBearer },
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
});

test("write-once rejects duplicate puts with 409 while cleaning up failed or raced first-time writes", async () => {
  class FlakyBlobs implements BlobStore {
    readonly map = new Map<string, Uint8Array>();
    readonly deleteLog: string[][] = [];
    failNextPut = false;
    onPut: (() => void) | null = null;

    async putStream(
      key: string,
      body: ReadableStream<Uint8Array>,
      contentLength: number,
    ): Promise<void> {
      const data = await collectStream(body);
      assert.equal(data.byteLength, contentLength);
      if (this.failNextPut) {
        this.failNextPut = false;
        throw new Error("R2 transient failure before write");
      }
      this.map.set(key, data);
      if (this.onPut) {
        const hook = this.onPut;
        this.onPut = null;
        hook();
      }
    }

    async getStream(key: string): Promise<BlobStream | null> {
      const data = this.map.get(key);
      return data ? bytesToStream(data) : null;
    }

    async deleteMany(keys: string[]): Promise<void> {
      this.deleteLog.push([...keys]);
      for (const k of keys) this.map.delete(k);
    }
  }

  const flaky = new FlakyBlobs();
  const { rt, index } = makeRuntime({}, 100, flaky);
  const client = clientOf("198.51.100.16");
  const delTok = new Uint8Array(32).fill(0x77);
  const { id, upBearer } = await allocTestContainer(rt, client, 128n, 64n, delTok);

  const manifestCt = new Uint8Array(64).fill(0xaa);
  const chunkCt = new Uint8Array(32).fill(0xbb);

  // Commit manifest and chunk 0/0 first.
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

  // Write-once invariant: second PUT for chunk 0/0 or manifest is rejected 409 Conflict
  // BEFORE touching R2, preserving the original committed ciphertext untouched.
  flaky.failNextPut = true;
  const dupChunk = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: upBearer },
      body: new Uint8Array(32).fill(0xcc),
    }),
    client,
    rt,
  );
  assert.equal(dupChunk.status, 409);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await dupChunk.arrayBuffer())), 1),
    "chunk already uploaded",
  );
  assert.equal(flaky.failNextPut, true); // R2 putStream was never even invoked!
  assert.equal(flaky.deleteLog.length, 0);
  assert.deepEqual(flaky.map.get(chunkBlobKey(id, 0, 0)), chunkCt);

  const dupManifest = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
      method: "PUT",
      headers: { authorization: upBearer },
      body: new Uint8Array(64).fill(0xdd),
    }),
    client,
    rt,
  );
  assert.equal(dupManifest.status, 409);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await dupManifest.arrayBuffer())), 1),
    "manifest already uploaded",
  );
  assert.equal(flaky.failNextPut, true);
  assert.equal(flaky.deleteLog.length, 0);
  assert.deepEqual(flaky.map.get(manifestBlobKey(id)), manifestCt);
  flaky.failNextPut = false;

  // Finalize and read back both committed blobs with their exact original ciphertext.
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
  const gotManifest = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`),
    client,
    rt,
  );
  assert.equal(gotManifest.status, 200);
  assert.deepEqual(new Uint8Array(await gotManifest.arrayBuffer()), manifestCt);

  const gotChunk = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`),
    client,
    rt,
  );
  assert.equal(gotChunk.status, 200);
  assert.deepEqual(new Uint8Array(await gotChunk.arrayBuffer()), chunkCt);

  // First-time R2 putStream() failures MUST run best-effort delete cleanup and release pending lock.
  const c2 = await allocTestContainer(rt, client, 128n, 64n, delTok);
  flaky.failNextPut = true;
  const firstManFail = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/manifest`, {
      method: "PUT",
      headers: { authorization: c2.upBearer },
      body: manifestCt,
    }),
    client,
    rt,
  );
  assert.equal(firstManFail.status, 503);
  assert.deepEqual(flaky.deleteLog, [[manifestBlobKey(c2.id)]]);
  assert.equal(flaky.map.has(manifestBlobKey(c2.id)), false);
  assert.equal(index.getContainer(c2.id)?.hasManifest, false);

  flaky.failNextPut = true;
  const firstChunkFail = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${c2.id}/chunks/0/0`, {
      method: "PUT",
      headers: { authorization: c2.upBearer },
      body: chunkCt,
    }),
    client,
    rt,
  );
  assert.equal(firstChunkFail.status, 503);
  assert.deepEqual(flaky.deleteLog, [[manifestBlobKey(c2.id)], [chunkBlobKey(c2.id, 0, 0)]]);
  assert.equal(flaky.map.has(chunkBlobKey(c2.id, 0, 0)), false);
  assert.equal(index.hasChunk(c2.id, 0, 0), false);

  // Post-put defense-in-depth rejection when container finalizes mid-stream cleans up the orphaned new blob.
  const c3 = await allocTestContainer(rt, client, 128n, 64n, delTok);
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${c3.id}/manifest`, {
          method: "PUT",
          headers: { authorization: c3.upBearer },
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
        new Request(`https://store.totaldrop.app/v0/store/${c3.id}/chunks/0/0`, {
          method: "PUT",
          headers: { authorization: c3.upBearer },
          body: chunkCt,
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
  const deleteCallsBefore = flaky.deleteLog.length;
  flaky.onPut = () => {
    index.finalizeContainer(c3.id);
  };
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${c3.id}/chunks/1/0`, {
          method: "PUT",
          headers: { authorization: c3.upBearer },
          body: chunkCt,
        }),
        client,
        rt,
      )
    ).status,
    409,
  );
  // Orphaned chunk 1/0 is deleted, while committed chunk 0/0 remains intact and readable.
  assert.equal(flaky.deleteLog.length, deleteCallsBefore + 1);
  assert.deepEqual(flaky.deleteLog[flaky.deleteLog.length - 1], [chunkBlobKey(c3.id, 1, 0)]);
  assert.equal(flaky.map.has(chunkBlobKey(c3.id, 1, 0)), false);
  assert.equal(flaky.map.has(chunkBlobKey(c3.id, 0, 0)), true);
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${c3.id}/chunks/0/0`),
        client,
        rt,
      )
    ).status,
    200,
  );
});

test("edge precheck and DO enforce Content-Length parity on all GET routes and preserve Origin 403 precedence", async () => {
  const { rt } = makeRuntime({}, 100);
  const client = clientOf("198.51.100.17");
  const delTok = new Uint8Array(32).fill(0x78);
  const { id, upBearer } = await allocTestContainer(rt, client, 128n, 64n, delTok);

  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
          method: "PUT",
          headers: { authorization: upBearer },
          body: new Uint8Array(64).fill(0xaa),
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
          body: new Uint8Array(32).fill(0xbb),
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

  // 1. Malformed Content-Length on GET / and GET /v0 -> 400 at BOTH edge and DO.
  assert.equal(parseContentLength("\u00A00"), "invalid");
  for (const healthUrl of ["https://store.totaldrop.app/", "https://store.totaldrop.app/v0"]) {
    for (const badCl of ["\u00A00", "+0", "abc", "", "   ", "0, 0", "9007199254740992"]) {
      const edgeResp = edgePrecheck(new Request(healthUrl, { headers: { "content-length": badCl } }));
      assert.ok(edgeResp !== null);
      assert.equal(edgeResp.status, 400);
      assert.equal(
        reqText(decodeMap(new Uint8Array(await edgeResp.arrayBuffer())), 1),
        "malformed content-length",
      );

      const doResp = await handleStoreRequest(
        new Request(healthUrl, { headers: { "content-length": badCl } }),
        client,
        rt,
      );
      assert.equal(doResp.status, 400);
      assert.equal(
        reqText(decodeMap(new Uint8Array(await doResp.arrayBuffer())), 1),
        "malformed content-length",
      );
    }

    // Origin 403 MUST take precedence over malformed Content-Length and positive Content-Length.
    for (const clVal of ["\u00A00", "+0", "abc", "10"]) {
      const edgeOrigin = edgePrecheck(
        new Request(healthUrl, {
          headers: { origin: "https://evil.example", "content-length": clVal },
        }),
      );
      assert.ok(edgeOrigin !== null);
      assert.equal(edgeOrigin.status, 403);
      assert.equal(await edgeOrigin.text(), ORIGIN_REJECTED);

      const doOrigin = await handleStoreRequest(
        new Request(healthUrl, {
          headers: { origin: "https://evil.example", "content-length": clVal },
        }),
        client,
        rt,
      );
      assert.equal(doOrigin.status, 403);
      assert.equal(await doOrigin.text(), ORIGIN_REJECTED);
    }
  }

  // Origin 403 also takes precedence over bare '?'.
  for (const bareUrl of ["https://store.totaldrop.app/?", "https://store.totaldrop.app/v0?"]) {
    const edgeOrigin = edgePrecheck(
      new Request(bareUrl, { headers: { origin: "https://evil.example" } }),
    );
    assert.ok(edgeOrigin !== null);
    assert.equal(edgeOrigin.status, 403);

    // Without Origin, bare '?' falls through edgePrecheck (null) to DO 404 ("not found").
    assert.equal(edgePrecheck(new Request(bareUrl)), null);
    assert.equal(edgePrecheck(new Request(bareUrl, { headers: { "content-length": "10" } })), null);
    assert.equal(
      (
        await handleStoreRequest(
          new Request(bareUrl, { headers: { "content-length": "10" } }),
          client,
          rt,
        )
      ).status,
      404,
    );
  }

  // 2. Positive Content-Length: 10 on ALL matched GET routes -> 413 ("payload too large").
  for (const healthUrl of ["https://store.totaldrop.app/", "https://store.totaldrop.app/v0"]) {
    const edgePos = edgePrecheck(new Request(healthUrl, { headers: { "content-length": "10" } }));
    assert.ok(edgePos !== null);
    assert.equal(edgePos.status, 413);
    assert.equal(
      reqText(decodeMap(new Uint8Array(await edgePos.arrayBuffer())), 1),
      "payload too large",
    );
  }
  for (const getUrl of [
    "https://store.totaldrop.app/",
    "https://store.totaldrop.app/v0",
    "https://store.totaldrop.app/v0/store/challenge",
    `https://store.totaldrop.app/v0/store/${id}/manifest`,
    `https://store.totaldrop.app/v0/store/${id}/chunks/0/0`,
  ]) {
    const resp = await handleStoreRequest(
      new Request(getUrl, { headers: { "content-length": "10" } }),
      client,
      rt,
    );
    assert.equal(resp.status, 413, `expected 413 for GET ${getUrl} with Content-Length: 10`);
    assert.equal(
      reqText(decodeMap(new Uint8Array(await resp.arrayBuffer())), 1),
      "payload too large",
    );
  }

  // Valid Content-Length: 0 (with ASCII OWS) continues to succeed with 200 on GET routes.
  const edgeOk = edgePrecheck(
    new Request("https://store.totaldrop.app/", { headers: { "content-length": "\t0\t" } }),
  );
  assert.ok(edgeOk !== null);
  assert.equal(edgeOk.status, 200);
  assert.equal(await edgeOk.text(), BANNER);
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
          headers: { "content-length": " 0 " },
        }),
        client,
        rt,
      )
    ).status,
    200,
  );
});

test("query-bearing URLs consume rate-limit tokens and return 429 once exhausted", async () => {
  const { rt } = makeRuntime({}, 2);

  const cases: Array<{ label: string; ip: string; url: string; method: string }> = [
    {
      label: "GET /unknown",
      ip: "198.51.100.50",
      url: "https://store.totaldrop.app/unknown",
      method: "GET",
    },
    {
      label: "GET /?",
      ip: "198.51.100.51",
      url: "https://store.totaldrop.app/?",
      method: "GET",
    },
    {
      label: "GET /v0?foo=bar",
      ip: "198.51.100.52",
      url: "https://store.totaldrop.app/v0?foo=bar",
      method: "GET",
    },
    {
      label: "GET /v0/store/challenge?x=1",
      ip: "198.51.100.53",
      url: "https://store.totaldrop.app/v0/store/challenge?x=1",
      method: "GET",
    },
    {
      label: "POST /v0/store/alloc?",
      ip: "198.51.100.54",
      url: "https://store.totaldrop.app/v0/store/alloc?",
      method: "POST",
    },
  ];

  for (const tc of cases) {
    const client = clientOf(tc.ip);
    const statuses: number[] = [];
    const reasons: string[] = [];
    for (let i = 0; i < 4; i++) {
      const resp = await handleStoreRequest(
        new Request(tc.url, { method: tc.method }),
        client,
        rt,
      );
      statuses.push(resp.status);
      reasons.push(reqText(decodeMap(new Uint8Array(await resp.arrayBuffer())), 1));
    }
    assert.deepEqual(statuses, [404, 404, 429, 429], `unexpected status sequence for ${tc.label}`);
    assert.deepEqual(
      reasons,
      ["not found", "not found", TOO_MANY, TOO_MANY],
      `unexpected error reasons for ${tc.label}`,
    );
  }

  // An already-exhausted client receives 429 (not 404) on GET /?, while Origin 403 and
  // malformed Content-Length 400 remain ahead of rate limiting without consuming tokens.
  const client = clientOf("198.51.100.55");

  // Pre-exhaustion: Origin 403 and malformed Content-Length 400 on GET /? do not burn tokens.
  for (let i = 0; i < 3; i++) {
    const oEdge = edgePrecheck(
      new Request("https://store.totaldrop.app/?", {
        headers: { origin: "https://evil.example", "content-length": "\u00A00" },
      }),
    );
    assert.ok(oEdge !== null);
    assert.equal(oEdge.status, 403);
    assert.equal(await oEdge.text(), ORIGIN_REJECTED);

    const oDo = await handleStoreRequest(
      new Request("https://store.totaldrop.app/?", {
        headers: { origin: "https://evil.example", "content-length": "\u00A00" },
      }),
      client,
      rt,
    );
    assert.equal(oDo.status, 403);
    assert.equal(await oDo.text(), ORIGIN_REJECTED);

    const clEdge = edgePrecheck(
      new Request("https://store.totaldrop.app/?", {
        headers: { "content-length": "\u00A00" },
      }),
    );
    assert.ok(clEdge !== null);
    assert.equal(clEdge.status, 400);
    assert.equal(
      reqText(decodeMap(new Uint8Array(await clEdge.arrayBuffer())), 1),
      "malformed content-length",
    );

    const clDo = await handleStoreRequest(
      new Request("https://store.totaldrop.app/?", {
        headers: { "content-length": "\u00A00" },
      }),
      client,
      rt,
    );
    assert.equal(clDo.status, 400);
    assert.equal(
      reqText(decodeMap(new Uint8Array(await clDo.arrayBuffer())), 1),
      "malformed content-length",
    );
  }

  // Full burst of 2 is still intact; exhausting it makes GET /? return 429 (not 404).
  for (let i = 0; i < 2; i++) {
    const ok = await handleStoreRequest(
      new Request("https://store.totaldrop.app/v0/store/challenge"),
      client,
      rt,
    );
    assert.equal(ok.status, 200);
  }
  const exhaustedQuery = await handleStoreRequest(
    new Request("https://store.totaldrop.app/?"),
    client,
    rt,
  );
  assert.equal(exhaustedQuery.status, 429);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await exhaustedQuery.arrayBuffer())), 1),
    TOO_MANY,
  );

  // Post-exhaustion: Origin 403 and malformed Content-Length 400 still precede 429.
  const postOrigin = await handleStoreRequest(
    new Request("https://store.totaldrop.app/?", {
      headers: { origin: "https://evil.example", "content-length": "\u00A00" },
    }),
    client,
    rt,
  );
  assert.equal(postOrigin.status, 403);
  assert.equal(await postOrigin.text(), ORIGIN_REJECTED);

  const postBadCl = await handleStoreRequest(
    new Request("https://store.totaldrop.app/?", {
      headers: { "content-length": "\u00A00" },
    }),
    client,
    rt,
  );
  assert.equal(postBadCl.status, 400);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await postBadCl.arrayBuffer())), 1),
    "malformed content-length",
  );
});

test("abandoned 10x100MiB allocations expire at 1h upload deadline and per-client cap blocks hoarding", async () => {
  // Part A: single client is capped at maxClientUnfinalizedBytes (120 MiB -> 2nd 100 MiB alloc gets 429).
  const single = makeRuntime(
    {
      maxContainerBytes: 100 * 1024 * 1024,
      maxTotalBytes: 1024 * 1024 * 1024,
      maxUnfinalizedBytes: 1024 * 1024 * 1024,
      maxClientUnfinalizedBytes: 120 * 1024 * 1024,
      uploadTtlSecs: 3_600,
    },
    500,
  );
  const attacker = clientOf("203.0.113.10");
  const delHash = await hashDeleteToken(new Uint8Array(32).fill(0x51));

  async function tryAlloc100M(rt: StoreRuntime, client: string): Promise<Response> {
    const pow = await solveChallenge(rt, client);
    const body = encodeMap([
      [1, pow],
      [2, BigInt(MAX_TTL_SECS)],
      [3, delHash],
      [4, BigInt(100 * 1024 * 1024)],
      [5, 64n],
    ]);
    return handleStoreRequest(
      new Request("https://store.totaldrop.app/v0/store/alloc", { method: "POST", body }),
      client,
      rt,
    );
  }

  assert.equal((await tryAlloc100M(single.rt, attacker)).status, 201);
  const second = await tryAlloc100M(single.rt, attacker);
  assert.equal(second.status, 429);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await second.arrayBuffer())), 1),
    "too many pending uploads",
  );

  // Advance clock past uploadTtlSecs (1h << 7-day container TTL) -> reservation releases immediately!
  single.advanceSecs(3_601);
  assert.equal((await tryAlloc100M(single.rt, attacker)).status, 201);

  // Part B (ADR 0028 review point 1): 10 distinct clients allocate 10 x 100 MiB
  // with 7-day TTL and never upload; 11th client gets 503 while reservations are
  // active, then immediately gets 201 once the 1-hour upload deadline passes!
  const multi = makeRuntime(
    {
      maxContainerBytes: 100 * 1024 * 1024,
      maxTotalBytes: 1024 * 1024 * 1024,
      maxUnfinalizedBytes: 1024 * 1024 * 1024,
      maxClientUnfinalizedBytes: 120 * 1024 * 1024,
      uploadTtlSecs: 3_600,
    },
    500,
  );
  for (let i = 1; i <= 10; i++) {
    const c = clientOf(`198.51.100.${i}`);
    assert.equal((await tryAlloc100M(multi.rt, c)).status, 201);
  }
  assert.equal(multi.index.containerCount(), 10);

  const client11 = clientOf("198.51.100.11");
  assert.equal((await tryAlloc100M(multi.rt, client11)).status, 503);

  // Advance 1 hour + 1 second (still ~167 hours short of 7-day TTL).
  multi.advanceSecs(3_601);
  assert.equal((await tryAlloc100M(multi.rt, client11)).status, 201);
  assert.equal(multi.index.containerCount(), 1);
});

test("enforces fixed chunk size (1 MiB + 16 except final chunk) and maxChunksPerContainer", async () => {
  const { rt } = makeRuntime({ maxChunksPerContainer: 3 }, 200);
  const client = clientOf("203.0.113.20");
  const { id, upBearer } = await allocTestContainer(
    rt,
    client,
    BigInt(MAX_ENCRYPTED_CHUNK_BYTES * 4),
    64n,
    new Uint8Array(32).fill(0x52),
  );

  const fullChunk = new Uint8Array(MAX_ENCRYPTED_CHUNK_BYTES).fill(0x21);
  // Full 1 MiB + 16 chunk at (0, 0) -> 204.
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`, {
          method: "PUT",
          headers: {
            authorization: upBearer,
            "content-length": String(fullChunk.byteLength),
          },
          body: fullChunk,
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
  // Short final chunk at (0, 1) -> 204.
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/1`, {
          method: "PUT",
          headers: { authorization: upBearer, "content-length": "32" },
          body: new Uint8Array(32).fill(0x22),
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
  // Any chunk at (0, 2) past the final short chunk -> 400!
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/2`, {
          method: "PUT",
          headers: { authorization: upBearer, "content-length": "32" },
          body: new Uint8Array(32).fill(0x23),
        }),
        client,
        rt,
      )
    ).status,
    400,
  );
  // Entry 1: chunk 0 of 16 bytes reaches maxChunksPerContainer (3), then entry 2 fails 413!
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/1/0`, {
          method: "PUT",
          headers: { authorization: upBearer, "content-length": "16" },
          body: new Uint8Array(16).fill(0x24),
        }),
        client,
        rt,
      )
    ).status,
    204,
  );
  const tooMany = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/2/0`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "16" },
      body: new Uint8Array(16).fill(0x25),
    }),
    client,
    rt,
  );
  assert.equal(tooMany.status, 413);
  assert.equal(
    reqText(decodeMap(new Uint8Array(await tooMany.arrayBuffer())), 1),
    "too many chunks",
  );
});

test("streaming isolation: Durable Object coordinator never calls putStream or getStream", async () => {
  // Simulates production index.ts split: DO gets a delete-only BlobStore (throws on putStream/getStream),
  // while Worker edge streams directly into R2 via MemoryBlobs.
  const edgeBlobs = new MemoryBlobs();
  const deleteOnlyDoBlobs: BlobStore = {
    async putStream() {
      throw new Error("DO must never put blobs");
    },
    async getStream() {
      throw new Error("DO must never get blobs");
    },
    async deleteMany(keys) {
      await edgeBlobs.deleteMany(keys);
    },
  };
  const { rt } = makeRuntime({}, 100, deleteOnlyDoBlobs);
  const coordinator = createStoreCoordinator(rt);
  const client = clientOf("203.0.113.30");

  // Alloc via coordinator (control path).
  const chalResp = await handleWorkerRequest(
    new Request("https://store.totaldrop.app/v0/store/challenge"),
    client,
    coordinator,
    edgeBlobs,
  );
  assert.equal(chalResp.status, 200);
  const chalMap = decodeMap(new Uint8Array(await chalResp.arrayBuffer()));
  const nonce = reqBytes(chalMap, 1, 32);
  const diff = Number(reqU64(chalMap, 2));
  const exp = reqU64(chalMap, 3);
  const mac = reqBytes(chalMap, 4, 32);
  let counter = 0n;
  while (!(await verifyPow(nonce, diff, exp, mac, counter))) counter += 1n;
  const delTok = new Uint8Array(32).fill(0x91);
  const allocResp = await handleWorkerRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      body: encodeMap([
        [
          1,
          new Map<number, CborValue>([
            [1, nonce],
            [2, BigInt(diff)],
            [3, exp],
            [4, mac],
            [5, counter],
          ]),
        ],
        [2, BigInt(MIN_TTL_SECS)],
        [3, await hashDeleteToken(delTok)],
        [4, 64n],
        [5, 64n],
      ]),
    }),
    client,
    coordinator,
    edgeBlobs,
  );
  assert.equal(allocResp.status, 201);
  const allocMap = decodeMap(new Uint8Array(await allocResp.arrayBuffer()));
  const id = encodeB64Url(reqBytes(allocMap, 1, 16));
  const upBearer = `Bearer ${encodeB64Url(reqBytes(allocMap, 2, 32))}`;

  // Stream manifest & chunk PUT with explicit Content-Length -> MUST NOT touch DO blobs!
  const man = new Uint8Array(64).fill(0xaa);
  const chk = new Uint8Array(48).fill(0xbb);
  assert.equal(
    (
      await handleWorkerRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
          method: "PUT",
          headers: { authorization: upBearer, "content-length": "64" },
          body: man,
        }),
        client,
        coordinator,
        edgeBlobs,
      )
    ).status,
    204,
  );
  assert.equal(
    (
      await handleWorkerRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`, {
          method: "PUT",
          headers: { authorization: upBearer, "content-length": "48" },
          body: chk,
        }),
        client,
        coordinator,
        edgeBlobs,
      )
    ).status,
    204,
  );
  assert.equal(
    (
      await handleWorkerRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/finalize`, {
          method: "POST",
          headers: { authorization: upBearer },
        }),
        client,
        coordinator,
        edgeBlobs,
      )
    ).status,
    204,
  );

  // Stream manifest & chunk GET -> MUST stream directly from edgeBlobs without touching DO blobs!
  const gotM = await handleWorkerRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`),
    client,
    coordinator,
    edgeBlobs,
  );
  assert.equal(gotM.status, 200);
  assert.equal(gotM.headers.get("content-length"), "64");
  assert.deepEqual(new Uint8Array(await gotM.arrayBuffer()), man);

  const gotC = await handleWorkerRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/chunks/0/0`),
    client,
    coordinator,
    edgeBlobs,
  );
  assert.equal(gotC.status, 200);
  assert.equal(gotC.headers.get("content-length"), "48");
  assert.deepEqual(new Uint8Array(await gotC.arrayBuffer()), chk);
});

test("transient R2 deleteMany failure queues pending_blob_deletes and retries on next sweep (Y8)", async () => {
  let failDeletes = true;
  let alarmScheduled = 0;
  const inner = new MemoryBlobs();
  const flakyBlobs: BlobStore = {
    putStream: (k, b, n) => inner.putStream(k, b, n),
    getStream: (k) => inner.getStream(k),
    async deleteMany(keys) {
      if (failDeletes) {
        throw new Error("simulated transient R2 503");
      }
      await inner.deleteMany(keys);
    },
  };
  const { rt, index } = makeRuntime({}, 100, flakyBlobs);
  rt.onStateMutated = async () => {
    alarmScheduled += 1;
  };
  const client = clientOf("198.51.100.77");
  const delTok = new Uint8Array(32).fill(0x55);
  const delBearer = `Bearer ${encodeB64Url(delTok)}`;
  const { id, upBearer } = await allocTestContainer(rt, client, 64n, 64n, delTok);

  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
          method: "PUT",
          headers: { authorization: upBearer, "content-length": "64" },
          body: new Uint8Array(64).fill(0xaa),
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
          headers: { authorization: upBearer, "content-length": "32" },
          body: new Uint8Array(32).fill(0xbb),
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

  // DELETE succeeds with 204 and immediately hides the container (404),
  // while leaving the blob keys durably queued in pending_blob_deletes!
  const beforeAlarm = alarmScheduled;
  assert.equal(
    (
      await handleStoreRequest(
        new Request(`https://store.totaldrop.app/v0/store/${id}`, {
          method: "DELETE",
          headers: { authorization: delBearer },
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
        new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`),
        client,
        rt,
      )
    ).status,
    404,
  );
  assert.equal(inner.map.size, 2, "R2 still holds blobs while deleteMany is failing");
  assert.equal(index.pendingBlobDeletes.size, 2, "blob keys must remain queued for retry");
  assert.ok(alarmScheduled > beforeAlarm, "retry alarm must be scheduled on R2 delete failure");

  // Once R2 recovers, the next alarm sweep drains the queue and deletes both blobs!
  failDeletes = false;
  await runSweep(rt);
  assert.equal(inner.map.size, 0, "retry sweep must delete queued R2 blobs");
  assert.equal(index.pendingBlobDeletes.size, 0, "pending delete queue must be acked empty");
});

test("rejects unknown CBOR keys on alloc and report endpoints (D3)", async () => {
  const { rt } = makeRuntime({ autoTakedownReports: 2 }, 100);
  const client = clientOf("198.51.100.88");
  const delTok = new Uint8Array(32).fill(0x66);
  const pow = await solveChallenge(rt, client);

  // Unknown key 99 on StoreAllocRequest -> 400
  const badAlloc = await handleStoreRequest(
    new Request("https://store.totaldrop.app/v0/store/alloc", {
      method: "POST",
      body: encodeMap([
        [1, pow],
        [2, BigInt(MIN_TTL_SECS)],
        [3, await hashDeleteToken(delTok)],
        [4, 32n],
        [5, 64n],
        [99, "extra"],
      ]),
    }),
    client,
    rt,
  );
  assert.equal(badAlloc.status, 400);

  // Unknown key 99 on AbuseReport -> 400
  const { id, upBearer } = await allocTestContainer(rt, client, 32n, 64n, delTok);
  await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/manifest`, {
      method: "PUT",
      headers: { authorization: upBearer, "content-length": "64" },
      body: new Uint8Array(64).fill(0xaa),
    }),
    client,
    rt,
  );
  await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/finalize`, {
      method: "POST",
      headers: { authorization: upBearer },
    }),
    client,
    rt,
  );
  const badRep = await handleStoreRequest(
    new Request(`https://store.totaldrop.app/v0/store/${id}/report`, {
      method: "POST",
      body: encodeMap([
        [1, "spam"],
        [99, "unexpected"],
      ]),
    }),
    client,
    rt,
  );
  assert.equal(badRep.status, 400);
});

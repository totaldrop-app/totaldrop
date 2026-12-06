// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// TotalDrop store server on Cloudflare Workers, SQLite Durable Objects, and R2
// (Protocol v0 section 9, ADR 0028). Logs nothing about clients, rejects any
// browser Origin header with HTTP 403 at the edge, uses the Durable Object
// strictly for authorization/quota/metadata, streams manifest and chunk bytes
// directly between the Worker edge and R2 (never buffering blobs in DO memory),
// and hard-deletes expired blobs via Durable Object alarms.

import { DurableObject } from "cloudflare:workers";
import { RateLimiter, clientOf, rateConfig } from "./limit.ts";
import { MAX_POW_DIFFICULTY } from "./pow.ts";
import {
  MAX_ENCRYPTED_CHUNK_BYTES,
  MAX_REPORTS_PER_CONTAINER,
  MAX_TTL_SECS,
  STORE_DEFAULTS,
  type AuthorizeGetInput,
  type AuthorizeGetResult,
  type AuthorizePutInput,
  type AuthorizePutResult,
  type BlobStore,
  type BlobStream,
  type CommitPutInput,
  type CommitPutResult,
  type ContainerMeta,
  type EntryChunkStats,
  type PendingPut,
  type StoreConfig,
  type StoreCoordinator,
  type StoreIndexBackend,
  chunkBlobKey,
  createStoreCoordinator,
  edgePrecheck,
  handleWorkerRequest,
  manifestBlobKey,
  runSweep,
} from "./store_logic.ts";

export interface Env {
  STORE_INDEX: DurableObjectNamespace<StoreIndex>;
  BLOBS: R2Bucket;
  RATE_BURST?: string;
  RATE_INTERVAL_MS?: string;
  POW_DIFFICULTY?: string;
  AUTO_TAKEDOWN_REPORTS?: string;
  UPLOAD_TTL_SECS?: string;
}

const ALARM_RATE_INTERVAL_MS = 60_000;

function parseUintEnv(raw: unknown, fallback: number, min: number, max: number): number {
  if (typeof raw !== "string" || !/^(0|[1-9][0-9]{0,8})$/.test(raw)) return fallback;
  const n = Number(raw);
  if (!Number.isSafeInteger(n) || n < min || n > max) return fallback;
  return n;
}

function storeConfig(env: Env): StoreConfig {
  return {
    ...STORE_DEFAULTS,
    powDifficulty: parseUintEnv(
      env.POW_DIFFICULTY,
      STORE_DEFAULTS.powDifficulty,
      0,
      MAX_POW_DIFFICULTY,
    ),
    autoTakedownReports: parseUintEnv(
      env.AUTO_TAKEDOWN_REPORTS,
      STORE_DEFAULTS.autoTakedownReports,
      0,
      MAX_REPORTS_PER_CONTAINER,
    ),
    uploadTtlSecs: parseUintEnv(
      env.UPLOAD_TTL_SECS,
      STORE_DEFAULTS.uploadTtlSecs,
      1,
      MAX_TTL_SECS,
    ),
  };
}

function toBytes(v: unknown): Uint8Array {
  if (v instanceof Uint8Array) return v;
  if (v instanceof ArrayBuffer) return new Uint8Array(v);
  return new Uint8Array(0);
}

class SqliteStoreIndex implements StoreIndexBackend {
  private readonly sql: SqlStorage;
  private macSecret: Uint8Array;

  constructor(sql: SqlStorage) {
    this.sql = sql;
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS meta (
        k TEXT PRIMARY KEY,
        v BLOB NOT NULL
      );
      CREATE TABLE IF NOT EXISTS containers (
        id TEXT PRIMARY KEY,
        upload_token BLOB,
        delete_token_hash BLOB NOT NULL,
        expires_at INTEGER NOT NULL,
        upload_expires_at INTEGER NOT NULL,
        uploader_client_hash TEXT,
        declared_bytes INTEGER NOT NULL,
        manifest_bytes INTEGER NOT NULL,
        uploaded_chunk_bytes INTEGER NOT NULL,
        has_manifest INTEGER NOT NULL,
        finalized INTEGER NOT NULL
      );
      CREATE INDEX IF NOT EXISTS idx_containers_exp ON containers (finalized, expires_at);
      CREATE INDEX IF NOT EXISTS idx_containers_up_exp ON containers (finalized, upload_expires_at);
      CREATE INDEX IF NOT EXISTS idx_containers_client ON containers (finalized, uploader_client_hash);
      CREATE TABLE IF NOT EXISTS chunks (
        container_id TEXT NOT NULL,
        entry_idx INTEGER NOT NULL,
        chunk_idx INTEGER NOT NULL,
        size INTEGER NOT NULL,
        PRIMARY KEY (container_id, entry_idx, chunk_idx)
      );
      CREATE TABLE IF NOT EXISTS used_nonces (
        nonce_hex TEXT PRIMARY KEY,
        expires_at INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS reports (
        container_id TEXT NOT NULL,
        reporter_hash TEXT NOT NULL,
        category TEXT NOT NULL,
        PRIMARY KEY (container_id, reporter_hash)
      );
      CREATE INDEX IF NOT EXISTS idx_reports_cid ON reports (container_id);
      CREATE TABLE IF NOT EXISTS pending_blob_deletes (
        blob_key TEXT PRIMARY KEY
      );
    `);

    const rows = this.sql.exec<{ v: ArrayBuffer }>("SELECT v FROM meta WHERE k = 'mac_secret'").toArray();
    const existing = rows[0];
    if (existing) {
      this.macSecret = toBytes(existing.v);
    } else {
      this.macSecret = crypto.getRandomValues(new Uint8Array(32));
      this.sql.exec("INSERT INTO meta (k, v) VALUES ('mac_secret', ?)", this.macSecret);
    }
  }

  getMacSecret(): Uint8Array {
    return this.macSecret;
  }

  hasUsedNonce(nonceHex: string): boolean {
    const rows = this.sql
      .exec<{ nonce_hex: string }>("SELECT nonce_hex FROM used_nonces WHERE nonce_hex = ?", nonceHex)
      .toArray();
    return rows.length > 0;
  }

  recordUsedNonce(nonceHex: string, expiresAt: number): void {
    this.sql.exec(
      "INSERT OR REPLACE INTO used_nonces (nonce_hex, expires_at) VALUES (?, ?)",
      nonceHex,
      expiresAt,
    );
  }

  getContainer(id: string): ContainerMeta | null {
    const rows = this.sql
      .exec<{
        id: string;
        upload_token: ArrayBuffer | null;
        delete_token_hash: ArrayBuffer;
        expires_at: number;
        upload_expires_at: number;
        uploader_client_hash: string | null;
        declared_bytes: number;
        manifest_bytes: number;
        uploaded_chunk_bytes: number;
        has_manifest: number;
        finalized: number;
      }>(
        "SELECT id, upload_token, delete_token_hash, expires_at, upload_expires_at, uploader_client_hash, declared_bytes, manifest_bytes, uploaded_chunk_bytes, has_manifest, finalized FROM containers WHERE id = ?",
        id,
      )
      .toArray();
    const row = rows[0];
    if (!row) return null;
    return {
      id: row.id,
      uploadToken: row.upload_token ? toBytes(row.upload_token) : null,
      deleteTokenHash: toBytes(row.delete_token_hash),
      expiresAt: row.expires_at,
      uploadExpiresAt: row.upload_expires_at,
      uploaderClientHash: row.uploader_client_hash,
      declaredBytes: row.declared_bytes,
      manifestBytes: row.manifest_bytes,
      uploadedChunkBytes: row.uploaded_chunk_bytes,
      hasManifest: row.has_manifest !== 0,
      finalized: row.finalized !== 0,
    };
  }

  createContainer(meta: ContainerMeta): void {
    this.sql.exec(
      "INSERT INTO containers (id, upload_token, delete_token_hash, expires_at, upload_expires_at, uploader_client_hash, declared_bytes, manifest_bytes, uploaded_chunk_bytes, has_manifest, finalized) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
      meta.id,
      meta.uploadToken,
      meta.deleteTokenHash,
      meta.expiresAt,
      meta.uploadExpiresAt,
      meta.uploaderClientHash,
      meta.declaredBytes,
      meta.manifestBytes,
      meta.uploadedChunkBytes,
      meta.hasManifest ? 1 : 0,
      meta.finalized ? 1 : 0,
    );
  }

  setManifestUploaded(id: string): void {
    if (!this.getContainer(id)) return;
    this.sql.exec("UPDATE containers SET has_manifest = 1 WHERE id = ?", id);
  }

  insertChunk(id: string, entry: number, index: number, size: number, nextTotal: number): void {
    if (!this.getContainer(id)) return;
    this.sql.exec(
      "INSERT INTO chunks (container_id, entry_idx, chunk_idx, size) VALUES (?, ?, ?, ?)",
      id,
      entry,
      index,
      size,
    );
    this.sql.exec("UPDATE containers SET uploaded_chunk_bytes = ? WHERE id = ?", nextTotal, id);
  }

  getChunkSize(id: string, entry: number, index: number): number | null {
    const rows = this.sql
      .exec<{ size: number }>(
        "SELECT size FROM chunks WHERE container_id = ? AND entry_idx = ? AND chunk_idx = ?",
        id,
        entry,
        index,
      )
      .toArray();
    const row = rows[0];
    return row ? row.size : null;
  }

  hasChunk(id: string, entry: number, index: number): boolean {
    return this.getChunkSize(id, entry, index) !== null;
  }

  chunkCount(id: string): number {
    const rows = this.sql
      .exec<{ c: number }>("SELECT COUNT(*) AS c FROM chunks WHERE container_id = ?", id)
      .toArray();
    return rows[0]?.c ?? 0;
  }

  getEntryChunkStats(id: string, entry: number): EntryChunkStats {
    const rows = this.sql
      .exec<{ max_idx: number | null; final_idx: number | null }>(
        "SELECT MAX(chunk_idx) AS max_idx, MIN(CASE WHEN size < ? THEN chunk_idx ELSE NULL END) AS final_idx FROM chunks WHERE container_id = ? AND entry_idx = ?",
        MAX_ENCRYPTED_CHUNK_BYTES,
        id,
        entry,
      )
      .toArray();
    const row = rows[0];
    return {
      maxIndex: typeof row?.max_idx === "number" ? row.max_idx : null,
      finalIndex: typeof row?.final_idx === "number" ? row.final_idx : null,
    };
  }

  finalizeContainer(id: string): void {
    this.sql.exec(
      "UPDATE containers SET finalized = 1, upload_token = NULL, uploader_client_hash = NULL WHERE id = ?",
      id,
    );
  }

  deleteContainer(id: string): string[] {
    const keys: string[] = [];
    const meta = this.getContainer(id);
    if (!meta) return keys;
    if (meta.hasManifest) {
      keys.push(manifestBlobKey(id));
    }
    const chunkRows = this.sql
      .exec<{ entry_idx: number; chunk_idx: number }>(
        "SELECT entry_idx, chunk_idx FROM chunks WHERE container_id = ?",
        id,
      )
      .toArray();
    for (const c of chunkRows) {
      keys.push(chunkBlobKey(id, c.entry_idx, c.chunk_idx));
    }
    for (const k of keys) {
      this.sql.exec("INSERT OR IGNORE INTO pending_blob_deletes (blob_key) VALUES (?)", k);
    }
    this.sql.exec("DELETE FROM chunks WHERE container_id = ?", id);
    this.sql.exec("DELETE FROM reports WHERE container_id = ?", id);
    this.sql.exec("DELETE FROM containers WHERE id = ?", id);
    return keys;
  }

  listPendingBlobDeletes(limit: number): string[] {
    const rows = this.sql
      .exec<{ blob_key: string }>(
        "SELECT blob_key FROM pending_blob_deletes ORDER BY blob_key LIMIT ?",
        limit,
      )
      .toArray();
    return rows.map((r) => r.blob_key);
  }

  ackPendingBlobDeletes(keys: string[]): void {
    for (const k of keys) {
      this.sql.exec("DELETE FROM pending_blob_deletes WHERE blob_key = ?", k);
    }
  }

  hasPendingBlobDeletes(): boolean {
    const rows = this.sql
      .exec<{ blob_key: string }>("SELECT blob_key FROM pending_blob_deletes LIMIT 1")
      .toArray();
    return rows.length > 0;
  }

  recordReport(id: string, reporterHash: string, category: string): number {
    if (!this.getContainer(id)) return 0;
    const already = this.sql
      .exec<{ reporter_hash: string }>(
        "SELECT reporter_hash FROM reports WHERE container_id = ? AND reporter_hash = ?",
        id,
        reporterHash,
      )
      .toArray();
    const countRows = this.sql
      .exec<{ c: number }>("SELECT COUNT(*) AS c FROM reports WHERE container_id = ?", id)
      .toArray();
    const existing = countRows[0]?.c ?? 0;
    if (already.length > 0) {
      return existing;
    }
    if (existing < MAX_REPORTS_PER_CONTAINER) {
      this.sql.exec(
        "INSERT INTO reports (container_id, reporter_hash, category) VALUES (?, ?, ?)",
        id,
        reporterHash,
        category,
      );
      return existing + 1;
    }
    return existing;
  }

  containerCount(): number {
    const rows = this.sql.exec<{ c: number }>("SELECT COUNT(*) AS c FROM containers").toArray();
    return rows[0]?.c ?? 0;
  }

  finalizedBytes(): number {
    const rows = this.sql
      .exec<{ s: number | null }>(
        "SELECT SUM(manifest_bytes + uploaded_chunk_bytes) AS s FROM containers WHERE finalized = 1",
      )
      .toArray();
    return rows[0]?.s ?? 0;
  }

  unfinalizedReservedBytes(): number {
    const rows = this.sql
      .exec<{ s: number | null }>(
        "SELECT SUM(declared_bytes + manifest_bytes) AS s FROM containers WHERE finalized = 0",
      )
      .toArray();
    return rows[0]?.s ?? 0;
  }

  clientUnfinalizedBytes(clientHash: string): number {
    const rows = this.sql
      .exec<{ s: number | null }>(
        "SELECT SUM(declared_bytes + manifest_bytes) AS s FROM containers WHERE finalized = 0 AND uploader_client_hash = ?",
        clientHash,
      )
      .toArray();
    return rows[0]?.s ?? 0;
  }

  listExpiredContainers(nowSec: number): string[] {
    const expired = this.sql
      .exec<{ id: string }>(
        "SELECT id FROM containers WHERE (finalized = 1 AND expires_at <= ?) OR (finalized = 0 AND upload_expires_at <= ?)",
        nowSec,
        nowSec,
      )
      .toArray();
    return expired.map((row) => row.id);
  }

  sweepUsedNonces(nowSec: number): void {
    this.sql.exec("DELETE FROM used_nonces WHERE expires_at <= ?", nowSec);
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
    const rows = this.sql
      .exec<{ m: number | null }>(
        "SELECT MIN(CASE WHEN finalized = 1 THEN expires_at ELSE upload_expires_at END) AS m FROM containers",
      )
      .toArray();
    const m = rows[0]?.m;
    return typeof m === "number" ? m : null;
  }
}

/**
 * Streaming R2 adapter executed at the Worker edge (never inside the DO):
 * pipes PUT streams via `FixedLengthStream(contentLength)` directly into R2 and
 * returns `R2ObjectBody.body` directly on GET with zero in-memory buffering.
 */
class R2StreamingBlobStore implements BlobStore {
  private readonly bucket: R2Bucket;

  constructor(bucket: R2Bucket) {
    this.bucket = bucket;
  }

  async putStream(
    key: string,
    body: ReadableStream<Uint8Array>,
    contentLength: number,
  ): Promise<void> {
    const fixed = new FixedLengthStream(contentLength);
    const pipePromise = body.pipeTo(fixed.writable);
    const putPromise = this.bucket.put(key, fixed.readable);
    await Promise.all([pipePromise, putPromise]);
  }

  async getStream(key: string): Promise<BlobStream | null> {
    const obj = await this.bucket.get(key);
    if (!obj) return null;
    return {
      body: obj.body,
      size: obj.size,
    };
  }

  async deleteMany(keys: string[]): Promise<void> {
    if (keys.length === 0) return;
    for (let i = 0; i < keys.length; i += 1000) {
      await this.bucket.delete(keys.slice(i, i + 1000));
    }
  }
}

/**
 * Delete-only R2 adapter used inside `StoreIndex` for DELETE, auto-takedown,
 * and expiry alarm sweeps. Never reads or writes payload bytes inside the DO.
 */
class R2DeleteOnlyBlobStore implements BlobStore {
  private readonly bucket: R2Bucket;

  constructor(bucket: R2Bucket) {
    this.bucket = bucket;
  }

  async putStream(): Promise<void> {
    throw new Error("StoreIndex DO must never buffer or write blob payloads");
  }

  async getStream(): Promise<BlobStream | null> {
    throw new Error("StoreIndex DO must never buffer or read blob payloads");
  }

  async deleteMany(keys: string[]): Promise<void> {
    if (keys.length === 0) return;
    for (let i = 0; i < keys.length; i += 1000) {
      await this.bucket.delete(keys.slice(i, i + 1000));
    }
  }
}

export class StoreIndex extends DurableObject<Env> {
  private readonly index: SqliteStoreIndex;
  private readonly blobs: R2DeleteOnlyBlobStore;
  private readonly limiter: RateLimiter;
  private readonly config: StoreConfig;
  private readonly containerLocks = new Map<string, Promise<void>>();
  private readonly pendingPuts = new Map<string, PendingPut>();
  private readonly coordinator: StoreCoordinator;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.index = new SqliteStoreIndex(ctx.storage.sql);
    this.blobs = new R2DeleteOnlyBlobStore(env.BLOBS);
    this.limiter = new RateLimiter(rateConfig(env.RATE_BURST, env.RATE_INTERVAL_MS));
    this.config = storeConfig(env);
    this.coordinator = createStoreCoordinator({
      config: this.config,
      index: this.index,
      blobs: this.blobs,
      limiter: this.limiter,
      nowMs: () => Date.now(),
      containerLocks: this.containerLocks,
      pendingPuts: this.pendingPuts,
      onStateMutated: () => this.ensureAlarm(),
    });
  }

  private async ensureAlarm(): Promise<void> {
    const now = Date.now();
    const nextExp = this.index.nextExpirySec();
    let target: number | null = null;
    if (nextExp !== null) {
      target = Math.max(now + 1_000, nextExp * 1_000);
    }
    if (this.limiter.size > 0 || this.index.hasPendingBlobDeletes()) {
      const retryAt = now + ALARM_RATE_INTERVAL_MS;
      target = target === null ? retryAt : Math.min(target, retryAt);
    }
    if (target === null) return;
    const current = await this.ctx.storage.getAlarm();
    if (current === null || current > target) {
      await this.ctx.storage.setAlarm(target);
    }
  }

  async authorizePut(input: AuthorizePutInput): Promise<AuthorizePutResult> {
    return this.coordinator.authorizePut(input);
  }

  async commitPut(input: CommitPutInput): Promise<CommitPutResult> {
    return this.coordinator.commitPut(input);
  }

  async abortPut(id: string, blobKey: string): Promise<void> {
    return this.coordinator.abortPut(id, blobKey);
  }

  async authorizeGet(input: AuthorizeGetInput): Promise<AuthorizeGetResult> {
    return this.coordinator.authorizeGet(input);
  }

  async fetch(request: Request): Promise<Response> {
    const clientKey = request.headers.get("X-TotalDrop-Client") ?? "";
    return this.coordinator.handleControl(request, clientKey);
  }

  async alarm(): Promise<void> {
    await runSweep({
      config: this.config,
      index: this.index,
      blobs: this.blobs,
      limiter: this.limiter,
      nowMs: () => Date.now(),
      containerLocks: this.containerLocks,
      pendingPuts: this.pendingPuts,
    });
    await this.ensureAlarm();
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    // Reject browser Origin (T9), validate Content-Length, and handle GET /|/v0
    // health banner at the edge before touching the Durable Object.
    const early = edgePrecheck(request);
    if (early) return early;

    const clientKey = clientOf(request.headers.get("CF-Connecting-IP"));
    const stub = env.STORE_INDEX.getByName("store-index");
    const blobs = new R2StreamingBlobStore(env.BLOBS);

    const coordinator: StoreCoordinator = {
      authorizePut: (input) => stub.authorizePut(input),
      commitPut: (input) => stub.commitPut(input),
      abortPut: (id, blobKey) => stub.abortPut(id, blobKey),
      authorizeGet: (input) => stub.authorizeGet(input),
      handleControl: (req, client) => {
        const headers = new Headers(req.headers);
        headers.set("X-TotalDrop-Client", client);
        return stub.fetch(new Request(req, { headers }));
      },
    };

    return handleWorkerRequest(request, clientKey, coordinator, blobs);
  },
} satisfies ExportedHandler<Env>;

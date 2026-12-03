// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// TotalDrop store server on Cloudflare Workers, SQLite Durable Objects, and R2
// (Protocol v0 section 9). Logs nothing about clients, rejects any browser
// Origin header with HTTP 403 at the edge before invoking the Durable Object,
// and hard-deletes expired blobs in R2 via Durable Object alarms.

import { DurableObject } from "cloudflare:workers";
import { RateLimiter, clientOf, rateConfig } from "./limit.ts";
import { MAX_POW_DIFFICULTY } from "./pow.ts";
import {
  BANNER,
  MAX_REPORTS_PER_CONTAINER,
  ORIGIN_REJECTED,
  STORE_DEFAULTS,
  type BlobStore,
  type ContainerMeta,
  type StoreConfig,
  type StoreIndexBackend,
  chunkBlobKey,
  handleStoreRequest,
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
}

const ALARM_RATE_INTERVAL_MS = 60_000;
const utf8 = new TextEncoder();
const ORIGIN_REJECTED_LENGTH = String(utf8.encode(ORIGIN_REJECTED).byteLength);
const BANNER_LENGTH = String(utf8.encode(BANNER).byteLength);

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
        declared_bytes INTEGER NOT NULL,
        manifest_bytes INTEGER NOT NULL,
        uploaded_chunk_bytes INTEGER NOT NULL,
        has_manifest INTEGER NOT NULL,
        finalized INTEGER NOT NULL
      );
      CREATE INDEX IF NOT EXISTS idx_containers_exp ON containers (expires_at);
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
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        container_id TEXT NOT NULL,
        category TEXT NOT NULL
      );
      CREATE INDEX IF NOT EXISTS idx_reports_cid ON reports (container_id);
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
      .exec<{ c: number }>("SELECT COUNT(*) AS c FROM used_nonces WHERE nonce_hex = ?", nonceHex)
      .toArray();
    return (rows[0]?.c ?? 0) > 0;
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
        declared_bytes: number;
        manifest_bytes: number;
        uploaded_chunk_bytes: number;
        has_manifest: number;
        finalized: number;
      }>(
        "SELECT id, upload_token, delete_token_hash, expires_at, declared_bytes, manifest_bytes, uploaded_chunk_bytes, has_manifest, finalized FROM containers WHERE id = ?",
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
      declaredBytes: row.declared_bytes,
      manifestBytes: row.manifest_bytes,
      uploadedChunkBytes: row.uploaded_chunk_bytes,
      hasManifest: row.has_manifest !== 0,
      finalized: row.finalized !== 0,
    };
  }

  createContainer(meta: ContainerMeta): void {
    this.sql.exec(
      "INSERT INTO containers (id, upload_token, delete_token_hash, expires_at, declared_bytes, manifest_bytes, uploaded_chunk_bytes, has_manifest, finalized) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
      meta.id,
      meta.uploadToken,
      meta.deleteTokenHash,
      meta.expiresAt,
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

  upsertChunk(id: string, entry: number, index: number, size: number, nextTotal: number): void {
    if (!this.getContainer(id)) return;
    this.sql.exec(
      "INSERT OR REPLACE INTO chunks (container_id, entry_idx, chunk_idx, size) VALUES (?, ?, ?, ?)",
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

  finalizeContainer(id: string): void {
    this.sql.exec("UPDATE containers SET finalized = 1, upload_token = NULL WHERE id = ?", id);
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
    this.sql.exec("DELETE FROM chunks WHERE container_id = ?", id);
    this.sql.exec("DELETE FROM reports WHERE container_id = ?", id);
    this.sql.exec("DELETE FROM containers WHERE id = ?", id);
    return keys;
  }

  recordReport(id: string, category: string): number {
    if (!this.getContainer(id)) return 0;
    const countRows = this.sql
      .exec<{ c: number }>("SELECT COUNT(*) AS c FROM reports WHERE container_id = ?", id)
      .toArray();
    const existing = countRows[0]?.c ?? 0;
    if (existing < MAX_REPORTS_PER_CONTAINER) {
      this.sql.exec("INSERT INTO reports (container_id, category) VALUES (?, ?)", id, category);
      return existing + 1;
    }
    return existing;
  }

  containerCount(): number {
    const rows = this.sql.exec<{ c: number }>("SELECT COUNT(*) AS c FROM containers").toArray();
    return rows[0]?.c ?? 0;
  }

  totalReservedBytes(): number {
    const rows = this.sql
      .exec<{ s: number | null }>(
        "SELECT SUM(declared_bytes + manifest_bytes) AS s FROM containers",
      )
      .toArray();
    return rows[0]?.s ?? 0;
  }

  listExpiredContainers(nowSec: number): string[] {
    const expired = this.sql
      .exec<{ id: string }>("SELECT id FROM containers WHERE expires_at <= ?", nowSec)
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
      .exec<{ m: number | null }>("SELECT MIN(expires_at) AS m FROM containers")
      .toArray();
    const m = rows[0]?.m;
    return typeof m === "number" ? m : null;
  }
}

class R2BlobStore implements BlobStore {
  private readonly bucket: R2Bucket;

  constructor(bucket: R2Bucket) {
    this.bucket = bucket;
  }

  async put(key: string, data: Uint8Array): Promise<void> {
    await this.bucket.put(key, data.slice());
  }

  async get(key: string): Promise<Uint8Array | null> {
    const obj = await this.bucket.get(key);
    if (!obj) return null;
    return new Uint8Array(await obj.arrayBuffer());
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
  private readonly blobs: R2BlobStore;
  private readonly limiter: RateLimiter;
  private readonly config: StoreConfig;
  private readonly containerLocks = new Map<string, Promise<void>>();

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.index = new SqliteStoreIndex(ctx.storage.sql);
    this.blobs = new R2BlobStore(env.BLOBS);
    this.limiter = new RateLimiter(rateConfig(env.RATE_BURST, env.RATE_INTERVAL_MS));
    this.config = storeConfig(env);
  }

  private async ensureAlarm(): Promise<void> {
    const now = Date.now();
    const nextExp = this.index.nextExpirySec();
    let target: number | null = null;
    if (nextExp !== null) {
      target = Math.max(now + 1_000, nextExp * 1_000);
    }
    if (this.limiter.size > 0) {
      const rateAt = now + ALARM_RATE_INTERVAL_MS;
      target = target === null ? rateAt : Math.min(target, rateAt);
    }
    if (target === null) return;
    const current = await this.ctx.storage.getAlarm();
    if (current === null || current > target) {
      await this.ctx.storage.setAlarm(target);
    }
  }

  async fetch(request: Request): Promise<Response> {
    const clientKey = request.headers.get("X-TotalDrop-Client") ?? "";
    return handleStoreRequest(request, clientKey, {
      config: this.config,
      index: this.index,
      blobs: this.blobs,
      limiter: this.limiter,
      nowMs: () => Date.now(),
      containerLocks: this.containerLocks,
      onStateMutated: () => this.ensureAlarm(),
    });
  }

  async alarm(): Promise<void> {
    await runSweep({
      config: this.config,
      index: this.index,
      blobs: this.blobs,
      limiter: this.limiter,
      nowMs: () => Date.now(),
      containerLocks: this.containerLocks,
    });
    await this.ensureAlarm();
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    // Reject browser Origin at the edge before touching the Durable Object (T9).
    if (request.headers.has("origin")) {
      return new Response(ORIGIN_REJECTED, {
        status: 403,
        headers: {
          "content-type": "text/plain; charset=utf-8",
          "content-length": ORIGIN_REJECTED_LENGTH,
        },
      });
    }
    const url = new URL(request.url);
    if (
      request.method === "GET" &&
      url.search.length === 0 &&
      !request.url.includes("?") &&
      (url.pathname === "/" || url.pathname === "/v0")
    ) {
      return new Response(BANNER, {
        status: 200,
        headers: {
          "content-type": "text/plain; charset=utf-8",
          "content-length": BANNER_LENGTH,
        },
      });
    }

    const client = clientOf(request.headers.get("CF-Connecting-IP"));
    const headers = new Headers(request.headers);
    headers.set("X-TotalDrop-Client", client);
    const forwarded = new Request(request, { headers });
    return env.STORE_INDEX.getByName("store-index").fetch(forwarded);
  },
} satisfies ExportedHandler<Env>;

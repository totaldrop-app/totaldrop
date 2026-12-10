// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Pure, runtime-agnostic HTTP handler and storage interfaces for the TotalDrop
// store Worker (Protocol v0 section 9). Mirrors `server/totaldrop-store`
// endpoint-for-endpoint and runs directly under `node --test` without
// Cloudflare-only runtime APIs.
//
// Architectural split (ADR 0028):
// - `StoreCoordinator` (implemented inside the `StoreIndex` SQLite Durable
//   Object) handles ONLY authorization, rate limiting, PoW verification,
//   reservation accounting, locking, and metadata — zero manifest/chunk payload
//   bytes ever enter or buffer inside the Durable Object isolate.
// - `handleWorkerRequest` (executed at the Worker edge) streams `PUT` payloads
//   directly to `BlobStore.putStream` and streams `GET` payloads directly from
//   `BlobStore.getStream` to the client response.

import {
  assertKnownKeys,
  decodeMap,
  encodeMap,
  optText,
  reqBytes,
  reqMap,
  reqText,
  reqU64,
} from "./cbor.ts";
import { RateLimiter, TOO_MANY } from "./limit.ts";
import {
  MAX_POW_DIFFICULTY,
  computeClientHash,
  computePowMac,
  encodeB64Url,
  hex,
  parseBearer,
  parseRoute,
  sameBytes,
  verifyDeleteToken,
  verifyPow,
  verifyPowMac,
} from "./pow.ts";

export const BANNER = "TotalDrop store server. https://totaldrop.app\n";
export const ORIGIN_REJECTED = "browsers are not served\n";

export const MIN_TTL_SECS = 3_600;
export const MAX_TTL_SECS = 604_800;
export const DEFAULT_UPLOAD_TTL_SECS = 3_600;
export const MAX_STORE_CONTROL_BYTES = 16 * 1024;
export const ENCRYPTED_MANIFEST_SALT_BYTES = 24;
export const MIN_ENCRYPTED_MANIFEST_BYTES = ENCRYPTED_MANIFEST_SALT_BYTES + 16;
export const MIN_ENCRYPTED_BLOB_BYTES = 16;
export const MAX_ENCRYPTED_MANIFEST_BYTES = 16 * 1024 * 1024 + MIN_ENCRYPTED_MANIFEST_BYTES;
export const MAX_ENCRYPTED_CHUNK_BYTES = 1_048_576 + 16;
export const MAX_ABUSE_NOTE_BYTES = 512;
export const MAX_REPORTS_PER_CONTAINER = 64;
const PENDING_PUT_TTL_MS = 120_000;

const CBOR_MIME = "application/cbor";
const OCTET_MIME = "application/octet-stream";
const TEXT_MIME = "text/plain; charset=utf-8";

const ABUSE_CATEGORIES = new Set(["malware", "illegal", "harassment", "spam", "other"]);
// eslint-disable-next-line no-control-regex
const FORBIDDEN_NOTE_RE = /[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/;
const utf8 = new TextEncoder();

export interface StoreConfig {
  powDifficulty: number;
  challengeTtlSecs: number;
  minTtlSecs: number;
  maxTtlSecs: number;
  /** Short upload deadline for unfinalized containers (clamped <= ttlSecs). */
  uploadTtlSecs: number;
  maxContainerBytes: number;
  maxTotalBytes: number;
  /** Global cap on unfinalized reservation bytes. */
  maxUnfinalizedBytes: number;
  /** Per-client (IPv4 / IPv6 /64) cap on unfinalized reservation bytes. */
  maxClientUnfinalizedBytes: number;
  /** Maximum encrypted chunk objects permitted in one container. */
  maxChunksPerContainer: number;
  maxContainers: number;
  autoTakedownReports: number;
}

export const STORE_DEFAULTS: StoreConfig = {
  powDifficulty: 16,
  challengeTtlSecs: 300,
  minTtlSecs: MIN_TTL_SECS,
  maxTtlSecs: MAX_TTL_SECS,
  uploadTtlSecs: DEFAULT_UPLOAD_TTL_SECS,
  maxContainerBytes: 100 * 1024 * 1024,
  maxTotalBytes: 1024 * 1024 * 1024,
  maxUnfinalizedBytes: 256 * 1024 * 1024,
  // Allows one full 100 MiB container + manifest in flight per client while
  // blocking a single client from hoarding multiple unfinalized reservations.
  maxClientUnfinalizedBytes: 120 * 1024 * 1024,
  maxChunksPerContainer: 4_096,
  maxContainers: 10_000,
  autoTakedownReports: 0,
};

export interface ContainerMeta {
  id: string;
  uploadToken: Uint8Array | null;
  deleteTokenHash: Uint8Array;
  expiresAt: number;
  uploadExpiresAt: number;
  uploaderClientHash: string | null;
  declaredBytes: number;
  manifestBytes: number;
  uploadedChunkBytes: number;
  hasManifest: boolean;
  finalized: boolean;
}

export function effectiveExpiry(meta: ContainerMeta): number {
  return meta.finalized ? meta.expiresAt : meta.uploadExpiresAt;
}

export interface EntryChunkStats {
  maxIndex: number | null;
  finalIndex: number | null;
}

export interface StoreIndexBackend {
  getMacSecret(): Uint8Array;
  hasUsedNonce(nonceHex: string): boolean;
  recordUsedNonce(nonceHex: string, expiresAt: number): void;
  getContainer(id: string): ContainerMeta | null;
  createContainer(meta: ContainerMeta): void;
  setManifestUploaded(id: string): void;
  insertChunk(id: string, entry: number, index: number, size: number, nextTotal: number): void;
  getChunkSize(id: string, entry: number, index: number): number | null;
  hasChunk(id: string, entry: number, index: number): boolean;
  chunkCount(id: string): number;
  getEntryChunkStats(id: string, entry: number): EntryChunkStats;
  finalizeContainer(id: string): void;
  deleteContainer(id: string): string[];
  listPendingBlobDeletes?(limit: number): string[];
  ackPendingBlobDeletes?(keys: string[]): void;
  hasPendingBlobDeletes?(): boolean;
  recordReport(id: string, reporterHash: string, category: string): number;
  containerCount(): number;
  finalizedBytes(): number;
  unfinalizedReservedBytes(): number;
  clientUnfinalizedBytes(clientHash: string): number;
  sweepExpired(nowSec: number): string[];
  listExpiredContainers?(nowSec: number): string[];
  sweepUsedNonces?(nowSec: number): void;
  nextExpirySec(): number | null;
}

export interface BlobStream {
  body: ReadableStream<Uint8Array>;
  size: number;
}

export interface BlobStore {
  putStream(key: string, body: ReadableStream<Uint8Array>, contentLength: number): Promise<void>;
  getStream(key: string): Promise<BlobStream | null>;
  deleteMany(keys: string[]): Promise<void>;
}

export interface PendingPut {
  blobKey: string;
  containerId: string;
  kind: "manifest" | "chunk";
  entry?: number;
  index?: number;
  declaredBytes: number | null;
  startedAtMs: number;
}

export interface StoreRuntime {
  config: StoreConfig;
  index: StoreIndexBackend;
  blobs: BlobStore;
  limiter: RateLimiter;
  nowMs: () => number;
  containerLocks?: Map<string, Promise<void>>;
  pendingPuts?: Map<string, PendingPut>;
  onStateMutated?: () => Promise<void>;
}

export type AuthorizePutInput =
  | {
      kind: "manifest";
      id: string;
      clientKey: string;
      authorization: string | null;
      contentLength: number | null;
    }
  | {
      kind: "chunk";
      id: string;
      entry: number;
      index: number;
      clientKey: string;
      authorization: string | null;
      contentLength: number | null;
    };

export type AuthorizePutResult =
  | {
      ok: true;
      blobKey: string;
      expectedBytes: number | null;
      maxBytes: number;
    }
  | {
      ok: false;
      status: number;
      reason: string;
    };

export type CommitPutInput =
  | {
      kind: "manifest";
      id: string;
      blobKey: string;
      bytes: number;
    }
  | {
      kind: "chunk";
      id: string;
      entry: number;
      index: number;
      blobKey: string;
      bytes: number;
    };

export type CommitPutResult =
  | { ok: true }
  | {
      ok: false;
      status: number;
      reason: string;
      discardBlobKey?: string;
    };

export type AuthorizeGetInput =
  | { kind: "manifest"; id: string; clientKey: string }
  | { kind: "chunk"; id: string; entry: number; index: number; clientKey: string };

export type AuthorizeGetResult =
  | { ok: true; blobKey: string }
  | { ok: false; status: number; reason: string };

/**
 * Pure metadata & authorization coordinator implemented by the `StoreIndex`
 * Durable Object. Manifest and chunk payload bytes NEVER cross this boundary.
 */
export interface StoreCoordinator {
  authorizePut(input: AuthorizePutInput): Promise<AuthorizePutResult>;
  commitPut(input: CommitPutInput): Promise<CommitPutResult>;
  abortPut(id: string, blobKey: string): Promise<void>;
  authorizeGet(input: AuthorizeGetInput): Promise<AuthorizeGetResult>;
  handleControl(request: Request, clientKey: string): Promise<Response>;
}

const fallbackContainerLocks = new WeakMap<StoreIndexBackend, Map<string, Promise<void>>>();
const fallbackPendingPuts = new WeakMap<StoreIndexBackend, Map<string, PendingPut>>();

function containerLockMap(rt: StoreRuntime): Map<string, Promise<void>> {
  if (rt.containerLocks) return rt.containerLocks;
  let map = fallbackContainerLocks.get(rt.index);
  if (!map) {
    map = new Map<string, Promise<void>>();
    fallbackContainerLocks.set(rt.index, map);
  }
  return map;
}

function pendingPutMap(rt: StoreRuntime): Map<string, PendingPut> {
  if (rt.pendingPuts) return rt.pendingPuts;
  let map = fallbackPendingPuts.get(rt.index);
  if (!map) {
    map = new Map<string, PendingPut>();
    fallbackPendingPuts.set(rt.index, map);
  }
  return map;
}

function pruneStalePendingPuts(pending: Map<string, PendingPut>, nowMs: number): void {
  for (const [k, p] of pending.entries()) {
    if (nowMs - p.startedAtMs >= PENDING_PUT_TTL_MS) {
      pending.delete(k);
    }
  }
}

function clearPendingForContainer(pending: Map<string, PendingPut>, id: string): void {
  for (const [k, p] of pending.entries()) {
    if (p.containerId === id) {
      pending.delete(k);
    }
  }
}

/**
 * Serialize mutating metadata operations for a given `container_id` inside the
 * Durable Object so async cleanup cannot interleave state transitions.
 */
async function withContainerLock<T>(
  rt: StoreRuntime,
  id: string,
  fn: () => Promise<T>,
): Promise<T> {
  const locks = containerLockMap(rt);
  const prev = locks.get(id) ?? Promise.resolve();
  let release: () => void = () => {};
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const tail = prev.then(() => gate);
  locks.set(id, tail);
  await prev;
  try {
    return await fn();
  } finally {
    release();
    if (locks.get(id) === tail) {
      locks.delete(id);
    }
  }
}

async function deleteBlobsBatched(blobs: BlobStore, keys: string[]): Promise<void> {
  for (let i = 0; i < keys.length; i += 1000) {
    await blobs.deleteMany(keys.slice(i, i + 1000));
  }
}

export function manifestBlobKey(id: string): string {
  return `${id}/manifest`;
}

export function chunkBlobKey(id: string, entry: number, index: number): string {
  return `${id}/chunks/${entry}/${index}`;
}

function textResponse(status: number, body: string): Response {
  return new Response(body, {
    status,
    headers: {
      "content-type": TEXT_MIME,
      "content-length": String(utf8.encode(body).byteLength),
    },
  });
}

function cborResponse(status: number, body: Uint8Array): Response {
  const copy = body.slice();
  return new Response(copy, {
    status,
    headers: {
      "content-type": CBOR_MIME,
      "content-length": String(copy.byteLength),
    },
  });
}

export function errResponse(status: number, reason: string): Response {
  return cborResponse(status, encodeMap([[1, reason]]));
}

export function parseContentLength(header: string | null): number | null | "invalid" {
  if (header === null) return null;
  // RFC 9110 §5.6.3 / §8.6: strip HTTP OWS (SP / HTAB) only; require 1*DIGIT.
  const trimmed = header.replace(/^[ \t]+|[ \t]+$/g, "");
  if (!/^[0-9]+$/.test(trimmed)) return "invalid";
  const n = Number(trimmed);
  if (!Number.isSafeInteger(n) || n < 0) return "invalid";
  return n;
}

/**
 * Edge fast-path executed before contacting the Durable Object:
 * 1. Reject browser Origin headers with HTTP 403 (T9).
 * 2. Reject malformed Content-Length headers with HTTP 400 (RFC 9110 §5.6.3 / §8.6).
 * 3. Serve GET / and GET /v0 (with no '?' query delimiter) directly at the edge,
 *    rejecting positive Content-Length with HTTP 413 to match Rust `totaldrop-store`.
 */
export function edgePrecheck(request: Request): Response | null {
  if (request.headers.has("origin")) {
    return textResponse(403, ORIGIN_REJECTED);
  }
  const cl = parseContentLength(request.headers.get("content-length"));
  if (cl === "invalid") {
    return errResponse(400, "malformed content-length");
  }
  let url: URL;
  try {
    url = new URL(request.url);
  } catch {
    return errResponse(400, "malformed url");
  }
  if (
    request.method === "GET" &&
    url.search.length === 0 &&
    !request.url.includes("?") &&
    (url.pathname === "/" || url.pathname === "/v0")
  ) {
    if (cl !== null && cl > 0) {
      return errResponse(413, "payload too large");
    }
    return textResponse(200, BANNER);
  }
  return null;
}

async function readBoundedBody(
  request: Request,
  maxBytes: number,
): Promise<Uint8Array<ArrayBuffer> | null> {
  const cl = parseContentLength(request.headers.get("content-length"));
  if (cl === "invalid" || (cl !== null && cl > maxBytes)) {
    return null;
  }
  const reader = request.body?.getReader();
  if (!reader) return new Uint8Array(0);
  const parts: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (!value) continue;
    total += value.byteLength;
    if (total > maxBytes) {
      await reader.cancel();
      return null;
    }
    parts.push(value);
  }
  const out = new Uint8Array(total);
  let off = 0;
  for (const p of parts) {
    out.set(p, off);
    off += p.byteLength;
  }
  return out;
}

class BodyLengthError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "BodyLengthError";
  }
}

/**
 * Zero-buffering pass-through TransformStream that aborts immediately if a
 * streaming PUT body delivers more or fewer bytes than its authorized length.
 */
function exactLengthStream(
  source: ReadableStream<Uint8Array> | null,
  expectedBytes: number,
): ReadableStream<Uint8Array> {
  if (!source) {
    return new ReadableStream<Uint8Array>({
      start(controller) {
        if (expectedBytes === 0) {
          controller.close();
        } else {
          controller.error(new BodyLengthError("missing request body"));
        }
      },
    });
  }
  let seen = 0;
  const counter = new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, controller) {
      seen += chunk.byteLength;
      if (seen > expectedBytes) {
        controller.error(new BodyLengthError("body exceeds content-length"));
        return;
      }
      controller.enqueue(chunk);
    },
    flush(controller) {
      if (seen !== expectedBytes) {
        controller.error(new BodyLengthError("body shorter than content-length"));
      }
    },
  });
  return source.pipeThrough(counter);
}

function streamFromBytes(bytes: Uint8Array): ReadableStream<Uint8Array> {
  return new ReadableStream<Uint8Array>({
    start(controller) {
      if (bytes.byteLength > 0) {
        controller.enqueue(bytes);
      }
      controller.close();
    },
  });
}

function checkChunkPolicy(
  meta: ContainerMeta,
  entryStats: EntryChunkStats,
  totalChunkCount: number,
  effectiveUploadedBytes: number,
  index: number,
  len: number | null,
  maxChunksPerContainer: number,
): { status: number; reason: string } | null {
  if (len !== null) {
    if (len > MAX_ENCRYPTED_CHUNK_BYTES) {
      return { status: 413, reason: "payload too large" };
    }
    if (len < MIN_ENCRYPTED_BLOB_BYTES) {
      return { status: 400, reason: "invalid chunk size" };
    }
    if (effectiveUploadedBytes + len > meta.declaredBytes) {
      return { status: 413, reason: "container too large" };
    }
  } else if (effectiveUploadedBytes >= meta.declaredBytes) {
    return { status: 413, reason: "container too large" };
  }
  if (totalChunkCount >= maxChunksPerContainer) {
    return { status: 413, reason: "too many chunks" };
  }
  if (entryStats.finalIndex !== null) {
    if (index > entryStats.finalIndex) {
      return { status: 400, reason: "chunk index exceeds final chunk" };
    }
    if (len !== null && len < MAX_ENCRYPTED_CHUNK_BYTES) {
      return { status: 400, reason: "only final chunk may be smaller than 1 MiB" };
    }
  } else if (
    len !== null &&
    len < MAX_ENCRYPTED_CHUNK_BYTES &&
    entryStats.maxIndex !== null &&
    entryStats.maxIndex > index
  ) {
    return { status: 400, reason: "only final chunk may be smaller than 1 MiB" };
  }
  return null;
}

function mergePendingEntryStats(
  committed: EntryChunkStats,
  pending: Map<string, PendingPut>,
  id: string,
  entry: number,
  excludeBlobKey?: string,
): EntryChunkStats {
  let maxIndex = committed.maxIndex;
  let finalIndex = committed.finalIndex;
  for (const p of pending.values()) {
    if (p.containerId !== id || p.kind !== "chunk" || p.entry !== entry) continue;
    if (excludeBlobKey && p.blobKey === excludeBlobKey) continue;
    if (p.index === undefined) continue;
    if (maxIndex === null || p.index > maxIndex) maxIndex = p.index;
    if (p.declaredBytes !== null && p.declaredBytes < MAX_ENCRYPTED_CHUNK_BYTES) {
      if (finalIndex === null || p.index < finalIndex) finalIndex = p.index;
    }
  }
  return { maxIndex, finalIndex };
}

function pendingChunkTotals(
  pending: Map<string, PendingPut>,
  id: string,
  excludeBlobKey?: string,
): { count: number; bytes: number } {
  let count = 0;
  let bytes = 0;
  for (const p of pending.values()) {
    if (p.containerId !== id || p.kind !== "chunk") continue;
    if (excludeBlobKey && p.blobKey === excludeBlobKey) continue;
    count += 1;
    bytes += p.declaredBytes ?? 0;
  }
  return { count, bytes };
}

async function drainPendingBlobDeletes(rt: StoreRuntime, fallbackKeys: string[] = []): Promise<number> {
  if (rt.index.listPendingBlobDeletes && rt.index.ackPendingBlobDeletes) {
    let drained = 0;
    for (;;) {
      const batch = rt.index.listPendingBlobDeletes(1000);
      if (batch.length === 0) break;
      try {
        await deleteBlobsBatched(rt.blobs, batch);
      } catch {
        if (rt.onStateMutated) {
          await rt.onStateMutated();
        }
        break;
      }
      rt.index.ackPendingBlobDeletes(batch);
      drained += batch.length;
    }
    return drained;
  }
  if (fallbackKeys.length > 0) {
    await deleteBlobsBatched(rt.blobs, fallbackKeys);
  }
  return fallbackKeys.length;
}

async function expireExpiredContainers(rt: StoreRuntime, nowSec: number): Promise<string[]> {
  const pending = pendingPutMap(rt);
  if (rt.index.listExpiredContainers) {
    const expiredIds = rt.index.listExpiredContainers(nowSec);
    const keys: string[] = [];
    for (const id of expiredIds) {
      const containerKeys = await withContainerLock(rt, id, async () => {
        const meta = rt.index.getContainer(id);
        const lockedNowSec = Math.floor(rt.nowMs() / 1000);
        if (!meta || lockedNowSec < effectiveExpiry(meta)) return [] as string[];
        clearPendingForContainer(pending, id);
        return rt.index.deleteContainer(id);
      });
      keys.push(...containerKeys);
    }
    if (rt.index.sweepUsedNonces) {
      rt.index.sweepUsedNonces(nowSec);
    } else {
      keys.push(...rt.index.sweepExpired(nowSec));
    }
    await drainPendingBlobDeletes(rt, keys);
    return keys;
  }
  const keys = rt.index.sweepExpired(nowSec);
  await drainPendingBlobDeletes(rt, keys);
  return keys;
}

/**
 * Create the pure metadata/authorization coordinator backed by a `StoreRuntime`.
 * Used inside `StoreIndex` (Durable Object) and directly in Node unit tests.
 */
export function createStoreCoordinator(rt: StoreRuntime): StoreCoordinator {
  const pending = pendingPutMap(rt);

  async function admitClient(clientKey: string): Promise<boolean> {
    const nowMs = rt.nowMs();
    const admitted = await rt.limiter.admit(clientKey, nowMs);
    if (admitted && rt.onStateMutated) {
      await rt.onStateMutated();
    }
    return admitted;
  }

  return {
    async authorizePut(input: AuthorizePutInput): Promise<AuthorizePutResult> {
      if (!(await admitClient(input.clientKey))) {
        return { ok: false, status: 429, reason: TOO_MANY };
      }
      return withContainerLock(rt, input.id, async () => {
        const nowMs = rt.nowMs();
        const nowSec = Math.floor(nowMs / 1000);
        pruneStalePendingPuts(pending, nowMs);

        const meta = rt.index.getContainer(input.id);
        if (!meta) return { ok: false, status: 404, reason: "not found" };
        if (nowSec >= effectiveExpiry(meta)) {
          clearPendingForContainer(pending, input.id);
          const keys = rt.index.deleteContainer(input.id);
          await drainPendingBlobDeletes(rt, keys);
          return { ok: false, status: 404, reason: "expired" };
        }
        if (meta.finalized) {
          return { ok: false, status: 409, reason: "already finalized" };
        }
        const bearer = parseBearer(input.authorization);
        if (!bearer || !meta.uploadToken || !sameBytes(bearer, meta.uploadToken)) {
          return { ok: false, status: 403, reason: "invalid upload token" };
        }

        if (input.kind === "manifest") {
          const blobKey = manifestBlobKey(input.id);
          if (meta.hasManifest || pending.has(blobKey)) {
            return { ok: false, status: 409, reason: "manifest already uploaded" };
          }
          if (input.contentLength !== null) {
            if (input.contentLength > MAX_ENCRYPTED_MANIFEST_BYTES) {
              return { ok: false, status: 413, reason: "payload too large" };
            }
            if (
              input.contentLength !== meta.manifestBytes ||
              input.contentLength < MIN_ENCRYPTED_MANIFEST_BYTES
            ) {
              return { ok: false, status: 400, reason: "manifest length mismatch" };
            }
          }
          pending.set(blobKey, {
            blobKey,
            containerId: input.id,
            kind: "manifest",
            declaredBytes: meta.manifestBytes,
            startedAtMs: nowMs,
          });
          return {
            ok: true,
            blobKey,
            expectedBytes: meta.manifestBytes,
            maxBytes: Math.min(MAX_ENCRYPTED_MANIFEST_BYTES, meta.manifestBytes),
          };
        }

        const blobKey = chunkBlobKey(input.id, input.entry, input.index);
        if (rt.index.hasChunk(input.id, input.entry, input.index) || pending.has(blobKey)) {
          return { ok: false, status: 409, reason: "chunk already uploaded" };
        }
        const pendTotals = pendingChunkTotals(pending, input.id);
        const committedCount = rt.index.chunkCount(input.id);
        const entryStats = mergePendingEntryStats(
          rt.index.getEntryChunkStats(input.id, input.entry),
          pending,
          input.id,
          input.entry,
        );
        const policyErr = checkChunkPolicy(
          meta,
          entryStats,
          committedCount + pendTotals.count,
          meta.uploadedChunkBytes + pendTotals.bytes,
          input.index,
          input.contentLength,
          rt.config.maxChunksPerContainer,
        );
        if (policyErr) {
          return { ok: false, status: policyErr.status, reason: policyErr.reason };
        }

        pending.set(blobKey, {
          blobKey,
          containerId: input.id,
          kind: "chunk",
          entry: input.entry,
          index: input.index,
          declaredBytes: input.contentLength,
          startedAtMs: nowMs,
        });
        const remaining = Math.max(0, meta.declaredBytes - (meta.uploadedChunkBytes + pendTotals.bytes));
        return {
          ok: true,
          blobKey,
          expectedBytes: input.contentLength,
          maxBytes: Math.min(MAX_ENCRYPTED_CHUNK_BYTES, remaining),
        };
      });
    },

    async commitPut(input: CommitPutInput): Promise<CommitPutResult> {
      return withContainerLock(rt, input.id, async () => {
        pending.delete(input.blobKey);
        const nowSec = Math.floor(rt.nowMs() / 1000);
        const fresh = rt.index.getContainer(input.id);
        if (!fresh) {
          return {
            ok: false,
            status: 404,
            reason: "not found",
            discardBlobKey: input.blobKey,
          };
        }
        if (nowSec >= effectiveExpiry(fresh)) {
          clearPendingForContainer(pending, input.id);
          const keys = rt.index.deleteContainer(input.id);
          await deleteBlobsBatched(rt.blobs, keys);
          return {
            ok: false,
            status: 404,
            reason: "expired",
            discardBlobKey: input.blobKey,
          };
        }
        if (fresh.finalized) {
          return {
            ok: false,
            status: 409,
            reason: "already finalized",
            discardBlobKey: input.blobKey,
          };
        }

        if (input.kind === "manifest") {
          if (fresh.hasManifest) {
            return {
              ok: false,
              status: 409,
              reason: "manifest already uploaded",
              discardBlobKey: input.blobKey,
            };
          }
          if (input.bytes !== fresh.manifestBytes || input.bytes < MIN_ENCRYPTED_MANIFEST_BYTES) {
            return {
              ok: false,
              status: 400,
              reason: "manifest length mismatch",
              discardBlobKey: input.blobKey,
            };
          }
          rt.index.setManifestUploaded(input.id);
          return { ok: true };
        }

        if (rt.index.hasChunk(input.id, input.entry, input.index)) {
          return {
            ok: false,
            status: 409,
            reason: "chunk already uploaded",
            discardBlobKey: input.blobKey,
          };
        }
        const committedCount = rt.index.chunkCount(input.id);
        const entryStats = rt.index.getEntryChunkStats(input.id, input.entry);
        const policyErr = checkChunkPolicy(
          fresh,
          entryStats,
          committedCount,
          fresh.uploadedChunkBytes,
          input.index,
          input.bytes,
          rt.config.maxChunksPerContainer,
        );
        if (policyErr) {
          return {
            ok: false,
            status: policyErr.status,
            reason: policyErr.reason,
            discardBlobKey: input.blobKey,
          };
        }
        rt.index.insertChunk(
          input.id,
          input.entry,
          input.index,
          input.bytes,
          fresh.uploadedChunkBytes + input.bytes,
        );
        return { ok: true };
      });
    },

    async abortPut(id: string, blobKey: string): Promise<void> {
      await withContainerLock(rt, id, async () => {
        pending.delete(blobKey);
      });
    },

    async authorizeGet(input: AuthorizeGetInput): Promise<AuthorizeGetResult> {
      if (!(await admitClient(input.clientKey))) {
        return { ok: false, status: 429, reason: TOO_MANY };
      }
      const nowSec = Math.floor(rt.nowMs() / 1000);
      const meta = rt.index.getContainer(input.id);
      if (!meta || !meta.finalized || nowSec >= meta.expiresAt) {
        return { ok: false, status: 404, reason: "not found or expired" };
      }
      if (input.kind === "manifest") {
        if (!meta.hasManifest) {
          return { ok: false, status: 404, reason: "not found" };
        }
        return { ok: true, blobKey: manifestBlobKey(input.id) };
      }
      if (!rt.index.hasChunk(input.id, input.entry, input.index)) {
        return { ok: false, status: 404, reason: "not found" };
      }
      return { ok: true, blobKey: chunkBlobKey(input.id, input.entry, input.index) };
    },

    async handleControl(request: Request, clientKey: string): Promise<Response> {
      if (request.headers.has("origin")) {
        return textResponse(403, ORIGIN_REJECTED);
      }
      const cl = parseContentLength(request.headers.get("content-length"));
      if (cl === "invalid") {
        return errResponse(400, "malformed content-length");
      }
      let url: URL;
      try {
        url = new URL(request.url);
      } catch {
        return errResponse(400, "malformed url");
      }
      const hasQuery = url.search.length > 0 || request.url.includes("?");
      const route = hasQuery ? null : parseRoute(url.pathname);
      const method = request.method.toUpperCase();

      if (method === "GET" && route?.kind === "health") {
        if (cl !== null && cl > 0) {
          return errResponse(413, "payload too large");
        }
        return textResponse(200, BANNER);
      }

      if (!(await admitClient(clientKey))) {
        return errResponse(429, TOO_MANY);
      }

      if (!route) {
        return errResponse(404, "not found");
      }

      const nowSec = Math.floor(rt.nowMs() / 1000);

      switch (route.kind) {
        case "health":
        case "manifest":
        case "chunk":
          return errResponse(405, "method not allowed");

        case "challenge": {
          if (method !== "GET") return errResponse(405, "method not allowed");
          if (cl !== null && cl > 0) return errResponse(413, "payload too large");
          const nonce = crypto.getRandomValues(new Uint8Array(32));
          const diff = Math.min(Math.max(0, rt.config.powDifficulty), MAX_POW_DIFFICULTY);
          const expiresAt = BigInt(nowSec + rt.config.challengeTtlSecs);
          const mac = await computePowMac(rt.index.getMacSecret(), nonce, diff, expiresAt);
          return cborResponse(
            200,
            encodeMap([
              [1, nonce],
              [2, BigInt(diff)],
              [3, expiresAt],
              [4, mac],
            ]),
          );
        }

        case "alloc": {
          if (method !== "POST") return errResponse(405, "method not allowed");
          const body = await readBoundedBody(request, MAX_STORE_CONTROL_BYTES);
          if (body === null) return errResponse(413, "payload too large");

          let powNonce: Uint8Array;
          let powDiff: number;
          let powExpBig: bigint;
          let powMac: Uint8Array;
          let powCounter: bigint;
          let ttlSecs: number;
          let deleteTokenHash: Uint8Array;
          let declaredBytes: number;
          let manifestBytes: number;
          try {
            const root = decodeMap(body, MAX_STORE_CONTROL_BYTES);
            assertKnownKeys(root, new Set([1, 2, 3, 4, 5]));
            const powMap = reqMap(root, 1);
            assertKnownKeys(powMap, new Set([1, 2, 3, 4, 5]));
            powNonce = reqBytes(powMap, 1, 32);
            const diffBig = reqU64(powMap, 2);
            if (diffBig > BigInt(MAX_POW_DIFFICULTY)) throw new Error("diff");
            powDiff = Number(diffBig);
            powExpBig = reqU64(powMap, 3);
            powMac = reqBytes(powMap, 4, 32);
            powCounter = reqU64(powMap, 5);

            const ttlBig = reqU64(root, 2);
            if (ttlBig < BigInt(MIN_TTL_SECS) || ttlBig > BigInt(MAX_TTL_SECS)) {
              return errResponse(400, "invalid ttl");
            }
            ttlSecs = Number(ttlBig);
            deleteTokenHash = reqBytes(root, 3, 32);

            const declBig = reqU64(root, 4);
            if (declBig > BigInt(rt.config.maxContainerBytes)) {
              return errResponse(413, "container too large");
            }
            declaredBytes = Number(declBig);

            const manBig = reqU64(root, 5);
            if (manBig < BigInt(MIN_ENCRYPTED_MANIFEST_BYTES)) {
              return errResponse(400, "invalid manifest size");
            }
            if (manBig > BigInt(MAX_ENCRYPTED_MANIFEST_BYTES)) {
              return errResponse(413, "manifest too large");
            }
            manifestBytes = Number(manBig);
          } catch {
            return errResponse(400, "invalid alloc request");
          }

          if (ttlSecs < rt.config.minTtlSecs || ttlSecs > rt.config.maxTtlSecs) {
            return errResponse(400, "invalid ttl");
          }
          const expectedDiff = Math.min(Math.max(0, rt.config.powDifficulty), MAX_POW_DIFFICULTY);
          if (powDiff < expectedDiff || powDiff > MAX_POW_DIFFICULTY) {
            return errResponse(403, "invalid proof of work");
          }
          if (BigInt(nowSec) >= powExpBig) {
            return errResponse(403, "challenge expired");
          }
          if (!(await verifyPowMac(rt.index.getMacSecret(), powNonce, powDiff, powExpBig, powMac))) {
            return errResponse(403, "invalid challenge mac");
          }
          if (!(await verifyPow(powNonce, powDiff, powExpBig, powMac, powCounter))) {
            return errResponse(403, "insufficient proof of work");
          }

          // Compute keyed client hash before synchronous capacity checks so no
          // await sits between nonce check, capacity check, and container insert.
          const clientHash = await computeClientHash(rt.index.getMacSecret(), clientKey);

          // Reclaim expired finalized containers and abandoned unfinalized
          // reservations (past upload_expires_at) before checking capacity!
          const freshNowSec = Math.floor(rt.nowMs() / 1000);
          await expireExpiredContainers(rt, freshNowSec);

          const nonceHex = hex(powNonce);
          if (rt.index.hasUsedNonce(nonceHex)) {
            return errResponse(403, "challenge already used");
          }
          const reserve = declaredBytes + manifestBytes;
          if (rt.index.containerCount() >= rt.config.maxContainers) {
            return errResponse(503, "store capacity full");
          }
          if (
            rt.index.clientUnfinalizedBytes(clientHash) + reserve >
            rt.config.maxClientUnfinalizedBytes
          ) {
            return errResponse(429, "too many pending uploads");
          }
          const nextUnfinalized = rt.index.unfinalizedReservedBytes() + reserve;
          const nextTotal = rt.index.finalizedBytes() + nextUnfinalized;
          if (
            nextUnfinalized > rt.config.maxUnfinalizedBytes ||
            nextTotal > rt.config.maxTotalBytes
          ) {
            return errResponse(503, "store capacity full");
          }

          const rawId = crypto.getRandomValues(new Uint8Array(16));
          const id = encodeB64Url(rawId);
          const uploadToken = crypto.getRandomValues(new Uint8Array(32));
          const expiresAt = freshNowSec + ttlSecs;
          const uploadWindow = Math.min(ttlSecs, Math.max(1, rt.config.uploadTtlSecs));
          const uploadExpiresAt = freshNowSec + uploadWindow;

          rt.index.recordUsedNonce(nonceHex, Number(powExpBig));
          rt.index.createContainer({
            id,
            uploadToken,
            deleteTokenHash,
            expiresAt,
            uploadExpiresAt,
            uploaderClientHash: clientHash,
            declaredBytes,
            manifestBytes,
            uploadedChunkBytes: 0,
            hasManifest: false,
            finalized: false,
          });
          if (rt.onStateMutated) {
            await rt.onStateMutated();
          }
          return cborResponse(
            201,
            encodeMap([
              [1, rawId],
              [2, uploadToken],
              [3, BigInt(expiresAt)],
            ]),
          );
        }

        case "finalize": {
          if (method !== "POST") return errResponse(405, "method not allowed");
          const body = await readBoundedBody(request, 0);
          if (body === null || body.byteLength !== 0) {
            return errResponse(400, "finalize body must be empty");
          }
          return withContainerLock(rt, route.id, async () => {
            const lockedNowSec = Math.floor(rt.nowMs() / 1000);
            const meta = rt.index.getContainer(route.id);
            if (!meta) return errResponse(404, "not found");
            if (lockedNowSec >= effectiveExpiry(meta)) {
              clearPendingForContainer(pending, route.id);
              const keys = rt.index.deleteContainer(route.id);
              await drainPendingBlobDeletes(rt, keys);
              return errResponse(404, "expired");
            }
            if (meta.finalized) return errResponse(409, "already finalized");
            const bearer = parseBearer(request.headers.get("authorization"));
            if (!bearer || !meta.uploadToken || !sameBytes(bearer, meta.uploadToken)) {
              return errResponse(403, "invalid upload token");
            }
            if (!meta.hasManifest) return errResponse(409, "manifest missing");
            clearPendingForContainer(pending, route.id);
            rt.index.finalizeContainer(route.id);
            if (rt.onStateMutated) {
              await rt.onStateMutated();
            }
            return new Response(null, { status: 204 });
          });
        }

        case "container": {
          if (method !== "DELETE") return errResponse(405, "method not allowed");
          if (cl !== null && cl > 0) return errResponse(413, "payload too large");
          const body = await readBoundedBody(request, 0);
          if (body === null || body.byteLength !== 0) {
            return errResponse(413, "payload too large");
          }
          const bearer = parseBearer(request.headers.get("authorization"));
          if (!bearer) return errResponse(403, "invalid delete token");
          return withContainerLock(rt, route.id, async () => {
            const lockedNowSec = Math.floor(rt.nowMs() / 1000);
            const meta = rt.index.getContainer(route.id);
            if (!meta) return errResponse(404, "not found");
            if (lockedNowSec >= effectiveExpiry(meta)) {
              clearPendingForContainer(pending, route.id);
              const keys = rt.index.deleteContainer(route.id);
              await drainPendingBlobDeletes(rt, keys);
              return errResponse(404, "expired");
            }
            if (!(await verifyDeleteToken(bearer, meta.deleteTokenHash))) {
              return errResponse(403, "invalid delete token");
            }
            clearPendingForContainer(pending, route.id);
            const keys = rt.index.deleteContainer(route.id);
            await drainPendingBlobDeletes(rt, keys);
            return new Response(null, { status: 204 });
          });
        }

        case "report": {
          if (method !== "POST") return errResponse(405, "method not allowed");
          const body = await readBoundedBody(request, MAX_STORE_CONTROL_BYTES);
          if (body === null) return errResponse(413, "payload too large");
          let category: string;
          try {
            const root = decodeMap(body, MAX_STORE_CONTROL_BYTES);
            assertKnownKeys(root, new Set([1, 2]));
            category = reqText(root, 1);
            if (!ABUSE_CATEGORIES.has(category)) throw new Error("category");
            const note = optText(root, 2);
            if (note !== undefined) {
              if (utf8.encode(note).byteLength > MAX_ABUSE_NOTE_BYTES) {
                return errResponse(400, "note too long");
              }
              if (FORBIDDEN_NOTE_RE.test(note)) {
                return errResponse(400, "invalid note");
              }
            }
          } catch {
            return errResponse(400, "invalid abuse report");
          }
          const reporterHash = await computeClientHash(
            rt.index.getMacSecret(),
            `report:${clientKey}`,
          );
          return withContainerLock(rt, route.id, async () => {
            const lockedNowSec = Math.floor(rt.nowMs() / 1000);
            const meta = rt.index.getContainer(route.id);
            if (!meta) return errResponse(404, "not found");
            if (lockedNowSec >= effectiveExpiry(meta)) {
              clearPendingForContainer(pending, route.id);
              const keys = rt.index.deleteContainer(route.id);
              await drainPendingBlobDeletes(rt, keys);
              return errResponse(404, "expired");
            }
            if (!meta.finalized) {
              return errResponse(404, "not found");
            }
            const count = rt.index.recordReport(route.id, reporterHash, category);
            if (rt.config.autoTakedownReports > 0 && count >= rt.config.autoTakedownReports) {
              clearPendingForContainer(pending, route.id);
              const keys = rt.index.deleteContainer(route.id);
              await drainPendingBlobDeletes(rt, keys);
            }
            return new Response(null, { status: 202, headers: { "content-length": "0" } });
          });
        }
      }
    },
  };
}

/**
 * Worker edge HTTP entrypoint: routes manifest & chunk `PUT`/`GET` directly
 * between the HTTP stream and `BlobStore` (zero blob bytes through the Durable
 * Object), while delegating authorization, metadata commits, and small control
 * endpoints to `StoreCoordinator`.
 */
export async function handleWorkerRequest(
  request: Request,
  clientKey: string,
  coordinator: StoreCoordinator,
  blobs: BlobStore,
): Promise<Response> {
  // 1. Browser Origin 403 gate BEFORE Content-Length, rate limit, or body reading!
  const early = edgePrecheck(request);
  if (early) return early;

  const cl = parseContentLength(request.headers.get("content-length"));
  if (cl === "invalid") {
    return errResponse(400, "malformed content-length");
  }

  let url: URL;
  try {
    url = new URL(request.url);
  } catch {
    return errResponse(400, "malformed url");
  }
  const hasQuery = url.search.length > 0 || request.url.includes("?");
  const route = hasQuery ? null : parseRoute(url.pathname);
  const method = request.method.toUpperCase();

  if (route && (route.kind === "manifest" || route.kind === "chunk")) {
    if (method === "PUT") {
      const auth = await coordinator.authorizePut(
        route.kind === "manifest"
          ? {
              kind: "manifest",
              id: route.id,
              clientKey,
              authorization: request.headers.get("authorization"),
              contentLength: cl,
            }
          : {
              kind: "chunk",
              id: route.id,
              entry: route.entry,
              index: route.index,
              clientKey,
              authorization: request.headers.get("authorization"),
              contentLength: cl,
            },
      );
      if (!auth.ok) {
        return errResponse(auth.status, auth.reason);
      }

      let uploadedBytes: number;
      if (cl !== null) {
        // Streaming zero-buffering path: pipe request.body directly to R2.
        uploadedBytes = cl;
        try {
          const stream = exactLengthStream(request.body, cl);
          await blobs.putStream(auth.blobKey, stream, cl);
        } catch (err) {
          await coordinator.abortPut(route.id, auth.blobKey);
          try {
            await blobs.deleteMany([auth.blobKey]);
          } catch {
            // Ignore best-effort cleanup failure.
          }
          if (err instanceof BodyLengthError) {
            return errResponse(
              400,
              route.kind === "manifest" ? "manifest length mismatch" : "body length mismatch",
            );
          }
          return errResponse(503, "storage error");
        }
      } else {
        // Chunked / headerless PUT fallback: bounded in Worker (never in DO).
        const body = await readBoundedBody(request, auth.maxBytes);
        if (body === null) {
          await coordinator.abortPut(route.id, auth.blobKey);
          if (route.kind === "manifest") {
            return auth.maxBytes >= MAX_ENCRYPTED_MANIFEST_BYTES
              ? errResponse(413, "payload too large")
              : errResponse(400, "manifest length mismatch");
          }
          return errResponse(
            413,
            auth.maxBytes < MAX_ENCRYPTED_CHUNK_BYTES ? "container too large" : "payload too large",
          );
        }
        if (
          route.kind === "manifest" &&
          (body.byteLength !== auth.expectedBytes || body.byteLength < MIN_ENCRYPTED_MANIFEST_BYTES)
        ) {
          await coordinator.abortPut(route.id, auth.blobKey);
          return errResponse(400, "manifest length mismatch");
        }
        if (route.kind === "chunk" && body.byteLength < MIN_ENCRYPTED_BLOB_BYTES) {
          await coordinator.abortPut(route.id, auth.blobKey);
          return errResponse(400, "invalid chunk size");
        }
        uploadedBytes = body.byteLength;
        try {
          await blobs.putStream(auth.blobKey, streamFromBytes(body), uploadedBytes);
        } catch {
          await coordinator.abortPut(route.id, auth.blobKey);
          try {
            await blobs.deleteMany([auth.blobKey]);
          } catch {
            // Ignore best-effort cleanup failure.
          }
          return errResponse(503, "storage error");
        }
      }

      const commit = await coordinator.commitPut(
        route.kind === "manifest"
          ? {
              kind: "manifest",
              id: route.id,
              blobKey: auth.blobKey,
              bytes: uploadedBytes,
            }
          : {
              kind: "chunk",
              id: route.id,
              entry: route.entry,
              index: route.index,
              blobKey: auth.blobKey,
              bytes: uploadedBytes,
            },
      );
      if (!commit.ok) {
        if (commit.discardBlobKey) {
          try {
            await blobs.deleteMany([commit.discardBlobKey]);
          } catch {
            // Ignore best-effort cleanup failure.
          }
        }
        return errResponse(commit.status, commit.reason);
      }
      return new Response(null, { status: 204 });
    }

    if (method === "GET") {
      if (cl !== null && cl > 0) {
        // Still apply rate-limit accounting? Matches previous behavior: positive
        // Content-Length on GET rejects 413 after rate limit — check via DO first
        // or return 413 immediately if we want exact parity with tests!
        // Note: existing tests check rate limit is applied on valid GETs and 413 on CL > 0.
        const authCheck = await coordinator.authorizeGet(
          route.kind === "manifest"
            ? { kind: "manifest", id: route.id, clientKey }
            : { kind: "chunk", id: route.id, entry: route.entry, index: route.index, clientKey },
        );
        if (!authCheck.ok && authCheck.status === 429) {
          return errResponse(429, authCheck.reason);
        }
        return errResponse(413, "payload too large");
      }
      const auth = await coordinator.authorizeGet(
        route.kind === "manifest"
          ? { kind: "manifest", id: route.id, clientKey }
          : { kind: "chunk", id: route.id, entry: route.entry, index: route.index, clientKey },
      );
      if (!auth.ok) {
        return errResponse(auth.status, auth.reason);
      }
      const obj = await blobs.getStream(auth.blobKey);
      if (!obj) {
        return errResponse(404, "not found");
      }
      return new Response(obj.body, {
        status: 200,
        headers: {
          "content-type": OCTET_MIME,
          "content-length": String(obj.size),
        },
      });
    }
  }

  return coordinator.handleControl(request, clientKey);
}

/** Convenience wrapper used by unit tests (combines coordinator + edge handler). */
export async function handleStoreRequest(
  request: Request,
  clientKey: string,
  rt: StoreRuntime,
): Promise<Response> {
  const coordinator = createStoreCoordinator(rt);
  return handleWorkerRequest(request, clientKey, coordinator, rt.blobs);
}

/** Sweep expired containers (finalized and unfinalized past upload deadline) and hard-delete blobs. */
export async function runSweep(rt: StoreRuntime): Promise<number> {
  const nowMs = rt.nowMs();
  const nowSec = Math.floor(nowMs / 1000);
  rt.limiter.sweep(nowMs);
  pruneStalePendingPuts(pendingPutMap(rt), nowMs);
  const keys = await expireExpiredContainers(rt, nowSec);
  return keys.length;
}

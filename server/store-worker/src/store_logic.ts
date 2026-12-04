// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Pure, runtime-agnostic HTTP handler and storage interfaces for the TotalDrop
// store Worker (Protocol v0 section 9). Mirrors `server/totaldrop-store`
// endpoint-for-endpoint and runs directly under `node --test` without
// Cloudflare-only runtime APIs.

import { decodeMap, encodeMap, optText, reqBytes, reqMap, reqText, reqU64 } from "./cbor.ts";
import { RateLimiter, TOO_MANY } from "./limit.ts";
import {
  MAX_POW_DIFFICULTY,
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
export const MAX_STORE_CONTROL_BYTES = 16 * 1024;
export const MIN_ENCRYPTED_BLOB_BYTES = 16;
export const MAX_ENCRYPTED_MANIFEST_BYTES = 16 * 1024 * 1024 + 16;
export const MAX_ENCRYPTED_CHUNK_BYTES = 1_048_576 + 16;
export const MAX_ABUSE_NOTE_BYTES = 512;
export const MAX_REPORTS_PER_CONTAINER = 64;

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
  maxContainerBytes: number;
  maxTotalBytes: number;
  maxContainers: number;
  autoTakedownReports: number;
}

export const STORE_DEFAULTS: StoreConfig = {
  powDifficulty: 16,
  challengeTtlSecs: 300,
  minTtlSecs: MIN_TTL_SECS,
  maxTtlSecs: MAX_TTL_SECS,
  maxContainerBytes: 100 * 1024 * 1024,
  maxTotalBytes: 1024 * 1024 * 1024,
  maxContainers: 10_000,
  autoTakedownReports: 0,
};

export interface ContainerMeta {
  id: string;
  uploadToken: Uint8Array | null;
  deleteTokenHash: Uint8Array;
  expiresAt: number;
  declaredBytes: number;
  manifestBytes: number;
  uploadedChunkBytes: number;
  hasManifest: boolean;
  finalized: boolean;
}

export interface StoreIndexBackend {
  getMacSecret(): Uint8Array;
  hasUsedNonce(nonceHex: string): boolean;
  recordUsedNonce(nonceHex: string, expiresAt: number): void;
  getContainer(id: string): ContainerMeta | null;
  createContainer(meta: ContainerMeta): void;
  setManifestUploaded(id: string): void;
  upsertChunk(id: string, entry: number, index: number, size: number, nextTotal: number): void;
  getChunkSize(id: string, entry: number, index: number): number | null;
  hasChunk(id: string, entry: number, index: number): boolean;
  finalizeContainer(id: string): void;
  deleteContainer(id: string): string[];
  recordReport(id: string, category: string): number;
  containerCount(): number;
  totalReservedBytes(): number;
  sweepExpired(nowSec: number): string[];
  listExpiredContainers?(nowSec: number): string[];
  sweepUsedNonces?(nowSec: number): void;
  nextExpirySec(): number | null;
}

export interface BlobStore {
  put(key: string, data: Uint8Array): Promise<void>;
  get(key: string): Promise<Uint8Array | null>;
  deleteMany(keys: string[]): Promise<void>;
}

export interface StoreRuntime {
  config: StoreConfig;
  index: StoreIndexBackend;
  blobs: BlobStore;
  limiter: RateLimiter;
  nowMs: () => number;
  containerLocks?: Map<string, Promise<void>>;
  onStateMutated?: () => Promise<void>;
}

const fallbackContainerLocks = new WeakMap<StoreIndexBackend, Map<string, Promise<void>>>();

function containerLockMap(rt: StoreRuntime): Map<string, Promise<void>> {
  if (rt.containerLocks) return rt.containerLocks;
  let map = fallbackContainerLocks.get(rt.index);
  if (!map) {
    map = new Map<string, Promise<void>>();
    fallbackContainerLocks.set(rt.index, map);
  }
  return map;
}

/**
 * Serialize all mutating operations for a given `container_id` inside the
 * Durable Object so external R2 `await`s cannot interleave quota accounting,
 * deletion, expiry sweeps, or finalization.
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

async function deleteIfExpiredLocked(
  rt: StoreRuntime,
  id: string,
): Promise<boolean> {
  return withContainerLock(rt, id, async () => {
    const meta = rt.index.getContainer(id);
    const nowSec = Math.floor(rt.nowMs() / 1000);
    if (!meta || nowSec < meta.expiresAt) return false;
    const keys = rt.index.deleteContainer(id);
    await deleteBlobsBatched(rt.blobs, keys);
    return true;
  });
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

function octetResponse(status: number, body: Uint8Array): Response {
  const copy = body.slice();
  return new Response(copy, {
    status,
    headers: {
      "content-type": OCTET_MIME,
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
 * Edge fast-path executed before forwarding requests to the Durable Object:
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

/** Handle one HTTP request against the store contract (shared by Worker & tests). */
export async function handleStoreRequest(
  request: Request,
  clientKey: string,
  rt: StoreRuntime,
): Promise<Response> {
  // 1. Browser Origin 403 gate BEFORE rate-limit accounting, PoW, or body reading!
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

  // 2. Health banner (no rate-limit deduction).
  if (method === "GET" && route?.kind === "health") {
    if (cl !== null && cl > 0) {
      return errResponse(413, "payload too large");
    }
    return textResponse(200, BANNER);
  }

  // 3. Per-client GCRA rate limiter (after Origin 403 gate).
  const nowMs = rt.nowMs();
  const nowSec = Math.floor(nowMs / 1000);
  const admitted = await rt.limiter.admit(clientKey, nowMs);
  if (!admitted) {
    return errResponse(429, TOO_MANY);
  }
  if (rt.onStateMutated) {
    await rt.onStateMutated();
  }

  if (!route) {
    return errResponse(404, "not found");
  }

  switch (route.kind) {
    case "health":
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
        const powMap = reqMap(root, 1);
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
        if (manBig < BigInt(MIN_ENCRYPTED_BLOB_BYTES)) {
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
      const nonceHex = hex(powNonce);
      if (rt.index.hasUsedNonce(nonceHex)) {
        return errResponse(403, "challenge already used");
      }
      const reserve = declaredBytes + manifestBytes;
      if (
        rt.index.containerCount() >= rt.config.maxContainers ||
        rt.index.totalReservedBytes() + reserve > rt.config.maxTotalBytes
      ) {
        return errResponse(503, "store capacity full");
      }

      const rawId = crypto.getRandomValues(new Uint8Array(16));
      const id = encodeB64Url(rawId);
      const uploadToken = crypto.getRandomValues(new Uint8Array(32));
      const expiresAt = nowSec + ttlSecs;

      rt.index.recordUsedNonce(nonceHex, Number(powExpBig));
      rt.index.createContainer({
        id,
        uploadToken,
        deleteTokenHash,
        expiresAt,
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

    case "manifest": {
      if (method === "PUT") {
        // Pre-body-read checks: reject nonexistent, expired, finalized,
        // unauthenticated, or wrong-length uploads BEFORE buffering body bytes.
        const preMeta = rt.index.getContainer(route.id);
        if (!preMeta) return errResponse(404, "not found");
        if (nowSec >= preMeta.expiresAt) {
          await deleteIfExpiredLocked(rt, route.id);
          return errResponse(404, "expired");
        }
        if (preMeta.finalized) return errResponse(409, "already finalized");
        const bearer = parseBearer(request.headers.get("authorization"));
        if (!bearer || !preMeta.uploadToken || !sameBytes(bearer, preMeta.uploadToken)) {
          return errResponse(403, "invalid upload token");
        }
        if (cl !== null) {
          if (cl > MAX_ENCRYPTED_MANIFEST_BYTES) {
            return errResponse(413, "payload too large");
          }
          if (cl !== preMeta.manifestBytes || cl < MIN_ENCRYPTED_BLOB_BYTES) {
            return errResponse(400, "manifest length mismatch");
          }
        }

        const maxRead = Math.min(MAX_ENCRYPTED_MANIFEST_BYTES, preMeta.manifestBytes);
        const body = await readBoundedBody(request, maxRead);
        if (body === null) {
          return maxRead >= MAX_ENCRYPTED_MANIFEST_BYTES
            ? errResponse(413, "payload too large")
            : errResponse(400, "manifest length mismatch");
        }
        if (body.byteLength !== preMeta.manifestBytes || body.byteLength < MIN_ENCRYPTED_BLOB_BYTES) {
          return errResponse(400, "manifest length mismatch");
        }

        return withContainerLock(rt, route.id, async () => {
          const lockedNowSec = Math.floor(rt.nowMs() / 1000);
          const meta = rt.index.getContainer(route.id);
          if (!meta) return errResponse(404, "not found");
          if (lockedNowSec >= meta.expiresAt) {
            const keys = rt.index.deleteContainer(route.id);
            await deleteBlobsBatched(rt.blobs, keys);
            return errResponse(404, "expired");
          }
          if (meta.finalized) return errResponse(409, "already finalized");
          if (!meta.uploadToken || !sameBytes(bearer, meta.uploadToken)) {
            return errResponse(403, "invalid upload token");
          }
          if (body.byteLength !== meta.manifestBytes || body.byteLength < MIN_ENCRYPTED_BLOB_BYTES) {
            return errResponse(400, "manifest length mismatch");
          }

          const hadManifest = meta.hasManifest;
          const blobKey = manifestBlobKey(route.id);
          try {
            await rt.blobs.put(blobKey, body);
          } catch {
            if (!hadManifest) {
              try {
                await rt.blobs.deleteMany([blobKey]);
              } catch {
                // Ignore best-effort cleanup failure.
              }
            }
            return errResponse(503, "storage error");
          }

          // Defense-in-depth: synchronously re-verify container state after R2 I/O.
          const postNowSec = Math.floor(rt.nowMs() / 1000);
          const fresh = rt.index.getContainer(route.id);
          if (!fresh) {
            await rt.blobs.deleteMany([blobKey]);
            return errResponse(404, "not found");
          }
          if (postNowSec >= fresh.expiresAt) {
            const keys = rt.index.deleteContainer(route.id);
            if (!keys.includes(blobKey)) keys.push(blobKey);
            await deleteBlobsBatched(rt.blobs, keys);
            return errResponse(404, "expired");
          }
          if (fresh.finalized) {
            if (!hadManifest) {
              await rt.blobs.deleteMany([blobKey]);
            }
            return errResponse(409, "already finalized");
          }

          rt.index.setManifestUploaded(route.id);
          return new Response(null, { status: 204 });
        });
      }
      if (method === "GET") {
        if (cl !== null && cl > 0) return errResponse(413, "payload too large");
        const meta = rt.index.getContainer(route.id);
        if (!meta || !meta.finalized || !meta.hasManifest || nowSec >= meta.expiresAt) {
          return errResponse(404, "not found or expired");
        }
        const blob = await rt.blobs.get(manifestBlobKey(route.id));
        if (!blob) return errResponse(404, "not found");
        return octetResponse(200, blob);
      }
      return errResponse(405, "method not allowed");
    }

    case "chunk": {
      if (method === "PUT") {
        // Pre-body-read checks: reject nonexistent, expired, finalized,
        // unauthenticated, invalid-size, or over-quota uploads BEFORE buffering.
        const preMeta = rt.index.getContainer(route.id);
        if (!preMeta) return errResponse(404, "not found");
        if (nowSec >= preMeta.expiresAt) {
          await deleteIfExpiredLocked(rt, route.id);
          return errResponse(404, "expired");
        }
        if (preMeta.finalized) return errResponse(409, "already finalized");
        const bearer = parseBearer(request.headers.get("authorization"));
        if (!bearer || !preMeta.uploadToken || !sameBytes(bearer, preMeta.uploadToken)) {
          return errResponse(403, "invalid upload token");
        }
        if (cl !== null) {
          if (cl > MAX_ENCRYPTED_CHUNK_BYTES) {
            return errResponse(413, "payload too large");
          }
          if (cl < MIN_ENCRYPTED_BLOB_BYTES) {
            return errResponse(400, "invalid chunk size");
          }
          const prePrev = rt.index.getChunkSize(route.id, route.entry, route.index) ?? 0;
          if (preMeta.uploadedChunkBytes - prePrev + cl > preMeta.declaredBytes) {
            return errResponse(413, "container too large");
          }
        }

        const body = await readBoundedBody(request, MAX_ENCRYPTED_CHUNK_BYTES);
        if (body === null) return errResponse(413, "payload too large");
        if (body.byteLength < MIN_ENCRYPTED_BLOB_BYTES) {
          return errResponse(400, "invalid chunk size");
        }

        return withContainerLock(rt, route.id, async () => {
          const lockedNowSec = Math.floor(rt.nowMs() / 1000);
          const meta = rt.index.getContainer(route.id);
          if (!meta) return errResponse(404, "not found");
          if (lockedNowSec >= meta.expiresAt) {
            const keys = rt.index.deleteContainer(route.id);
            await deleteBlobsBatched(rt.blobs, keys);
            return errResponse(404, "expired");
          }
          if (meta.finalized) return errResponse(409, "already finalized");
          if (!meta.uploadToken || !sameBytes(bearer, meta.uploadToken)) {
            return errResponse(403, "invalid upload token");
          }
          const prevSize = rt.index.getChunkSize(route.id, route.entry, route.index);
          const hadChunk = prevSize !== null;
          const prev = prevSize ?? 0;
          const nextTotal = meta.uploadedChunkBytes - prev + body.byteLength;
          if (nextTotal > meta.declaredBytes) {
            return errResponse(413, "container too large");
          }

          const blobKey = chunkBlobKey(route.id, route.entry, route.index);
          try {
            await rt.blobs.put(blobKey, body);
          } catch {
            if (!hadChunk) {
              try {
                await rt.blobs.deleteMany([blobKey]);
              } catch {
                // Ignore best-effort cleanup failure.
              }
            }
            return errResponse(503, "storage error");
          }

          // Defense-in-depth: synchronously re-verify container state & quota after R2 I/O.
          const postNowSec = Math.floor(rt.nowMs() / 1000);
          const fresh = rt.index.getContainer(route.id);
          if (!fresh) {
            await rt.blobs.deleteMany([blobKey]);
            return errResponse(404, "not found");
          }
          if (postNowSec >= fresh.expiresAt) {
            const keys = rt.index.deleteContainer(route.id);
            if (!keys.includes(blobKey)) keys.push(blobKey);
            await deleteBlobsBatched(rt.blobs, keys);
            return errResponse(404, "expired");
          }
          if (fresh.finalized) {
            if (!hadChunk) {
              await rt.blobs.deleteMany([blobKey]);
            }
            return errResponse(409, "already finalized");
          }
          const freshPrev = rt.index.getChunkSize(route.id, route.entry, route.index) ?? 0;
          const freshNextTotal = fresh.uploadedChunkBytes - freshPrev + body.byteLength;
          if (freshNextTotal > fresh.declaredBytes) {
            if (!hadChunk) {
              await rt.blobs.deleteMany([blobKey]);
            }
            return errResponse(413, "container too large");
          }

          rt.index.upsertChunk(route.id, route.entry, route.index, body.byteLength, freshNextTotal);
          return new Response(null, { status: 204 });
        });
      }
      if (method === "GET") {
        if (cl !== null && cl > 0) return errResponse(413, "payload too large");
        const meta = rt.index.getContainer(route.id);
        if (!meta || !meta.finalized || nowSec >= meta.expiresAt) {
          return errResponse(404, "not found or expired");
        }
        if (!rt.index.hasChunk(route.id, route.entry, route.index)) {
          return errResponse(404, "not found");
        }
        const blob = await rt.blobs.get(chunkBlobKey(route.id, route.entry, route.index));
        if (!blob) return errResponse(404, "not found");
        return octetResponse(200, blob);
      }
      return errResponse(405, "method not allowed");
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
        if (lockedNowSec >= meta.expiresAt) {
          const keys = rt.index.deleteContainer(route.id);
          await deleteBlobsBatched(rt.blobs, keys);
          return errResponse(404, "expired");
        }
        if (meta.finalized) return errResponse(409, "already finalized");
        const bearer = parseBearer(request.headers.get("authorization"));
        if (!bearer || !meta.uploadToken || !sameBytes(bearer, meta.uploadToken)) {
          return errResponse(403, "invalid upload token");
        }
        if (!meta.hasManifest) return errResponse(409, "manifest missing");
        rt.index.finalizeContainer(route.id);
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
        if (lockedNowSec >= meta.expiresAt) {
          const keys = rt.index.deleteContainer(route.id);
          await deleteBlobsBatched(rt.blobs, keys);
          return errResponse(404, "expired");
        }
        if (!(await verifyDeleteToken(bearer, meta.deleteTokenHash))) {
          return errResponse(403, "invalid delete token");
        }
        const keys = rt.index.deleteContainer(route.id);
        await deleteBlobsBatched(rt.blobs, keys);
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
      return withContainerLock(rt, route.id, async () => {
        const lockedNowSec = Math.floor(rt.nowMs() / 1000);
        const meta = rt.index.getContainer(route.id);
        if (!meta) return errResponse(404, "not found");
        if (lockedNowSec >= meta.expiresAt) {
          const keys = rt.index.deleteContainer(route.id);
          await deleteBlobsBatched(rt.blobs, keys);
          return errResponse(404, "expired");
        }
        const count = rt.index.recordReport(route.id, category);
        if (rt.config.autoTakedownReports > 0 && count >= rt.config.autoTakedownReports) {
          const keys = rt.index.deleteContainer(route.id);
          await deleteBlobsBatched(rt.blobs, keys);
        }
        return new Response(null, { status: 202, headers: { "content-length": "0" } });
      });
    }
  }
}

/** Sweep expired containers and hard-delete their blobs in batches of 1000. */
export async function runSweep(rt: StoreRuntime): Promise<number> {
  const nowMs = rt.nowMs();
  const nowSec = Math.floor(nowMs / 1000);
  rt.limiter.sweep(nowMs);
  if (rt.index.listExpiredContainers) {
    const expiredIds = rt.index.listExpiredContainers(nowSec);
    const keys: string[] = [];
    for (const id of expiredIds) {
      const containerKeys = await withContainerLock(rt, id, async () => {
        const meta = rt.index.getContainer(id);
        const lockedNowSec = Math.floor(rt.nowMs() / 1000);
        if (!meta || lockedNowSec < meta.expiresAt) return [] as string[];
        return rt.index.deleteContainer(id);
      });
      keys.push(...containerKeys);
    }
    if (rt.index.sweepUsedNonces) {
      rt.index.sweepUsedNonces(nowSec);
    } else {
      keys.push(...rt.index.sweepExpired(nowSec));
    }
    await deleteBlobsBatched(rt.blobs, keys);
    return keys.length;
  }
  const keys = rt.index.sweepExpired(nowSec);
  await deleteBlobsBatched(rt.blobs, keys);
  return keys.length;
}

// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Canonical RFC 4648 unpadded base64url, constant-time byte comparison,
// stateless WebCrypto HMAC-SHA-256 / SHA-256 PoW challenge/solution
// verification, delete-token hashing, and strict HTTP route parsing matching
// `totaldrop-proto::store` and `totaldrop-crypto::link`.

const enc = new TextEncoder();

/** Copy/view a Uint8Array backed by a concrete ArrayBuffer for WebCrypto BufferSource typing. */
function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  return copy.buffer;
}

async function sha256(input: Uint8Array): Promise<Uint8Array> {
  const digest = await crypto.subtle.digest("SHA-256", toArrayBuffer(input));
  return new Uint8Array(digest);
}

async function hmacSha256(keyBytes: Uint8Array, input: Uint8Array): Promise<Uint8Array> {
  if (keyBytes.length !== 32) {
    throw new RangeError("HMAC key must be 32 bytes");
  }
  const key = await crypto.subtle.importKey(
    "raw",
    toArrayBuffer(keyBytes),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const sig = await crypto.subtle.sign("HMAC", key, toArrayBuffer(input));
  return new Uint8Array(sig);
}

export const CHALLENGE_MAC_DOMAIN = enc.encode("totaldrop TD0 store challenge");
export const POW_DOMAIN = enc.encode("totaldrop TD0 store pow");
export const DELETE_TOKEN_DOMAIN = enc.encode("totaldrop TD0 store delete");

export const MAX_POW_DIFFICULTY = 32;
export const MAX_ENTRIES = 100_000;
export const MAX_CHUNKS = 0x1_0000_0000;
export const CONTAINER_ID_BYTES = 16;
export const TOKEN_BYTES = 32;
export const CONTAINER_ID_B64_LEN = 22;
export const TOKEN_B64_LEN = 43;

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

function b64Val(code: number): number {
  if (code >= 65 && code <= 90) return code - 65;
  if (code >= 97 && code <= 122) return code - 71;
  if (code >= 48 && code <= 57) return code + 4;
  if (code === 45) return 62;
  if (code === 95) return 63;
  return -1;
}

/** Encode bytes as canonical unpadded RFC 4648 base64url. */
export function encodeB64Url(bytes: Uint8Array): string {
  let out = "";
  let i = 0;
  for (; i + 2 < bytes.length; i += 3) {
    const n = ((bytes[i] ?? 0) << 16) | ((bytes[i + 1] ?? 0) << 8) | (bytes[i + 2] ?? 0);
    out +=
      ALPHABET.charAt((n >>> 18) & 0x3f) +
      ALPHABET.charAt((n >>> 12) & 0x3f) +
      ALPHABET.charAt((n >>> 6) & 0x3f) +
      ALPHABET.charAt(n & 0x3f);
  }
  const rem = bytes.length - i;
  if (rem === 1) {
    const b0 = bytes[i] ?? 0;
    out += ALPHABET.charAt(b0 >>> 2) + ALPHABET.charAt((b0 & 0x03) << 4);
  } else if (rem === 2) {
    const b0 = bytes[i] ?? 0;
    const b1 = bytes[i + 1] ?? 0;
    out +=
      ALPHABET.charAt(b0 >>> 2) +
      ALPHABET.charAt(((b0 & 0x03) << 4) | (b1 >>> 4)) +
      ALPHABET.charAt((b1 & 0x0f) << 2);
  }
  return out;
}

/** Decode strict canonical unpadded base64url (rejects padding & non-zero trailing bits). */
export function decodeB64Url(input: string): Uint8Array | null {
  const rem = input.length % 4;
  if (rem === 1) return null;
  const outLen = Math.floor(input.length / 4) * 3 + Math.max(0, rem - 1);
  const out = new Uint8Array(outLen);
  let pos = 0;
  let i = 0;
  for (; i + 3 < input.length; i += 4) {
    const v0 = b64Val(input.charCodeAt(i));
    const v1 = b64Val(input.charCodeAt(i + 1));
    const v2 = b64Val(input.charCodeAt(i + 2));
    const v3 = b64Val(input.charCodeAt(i + 3));
    if (v0 < 0 || v1 < 0 || v2 < 0 || v3 < 0) return null;
    out[pos++] = (v0 << 2) | (v1 >>> 4);
    out[pos++] = ((v1 << 4) | (v2 >>> 2)) & 0xff;
    out[pos++] = ((v2 << 6) | v3) & 0xff;
  }
  if (rem === 2) {
    const v0 = b64Val(input.charCodeAt(i));
    const v1 = b64Val(input.charCodeAt(i + 1));
    if (v0 < 0 || v1 < 0 || (v1 & 0x0f) !== 0) return null;
    out[pos++] = (v0 << 2) | (v1 >>> 4);
  } else if (rem === 3) {
    const v0 = b64Val(input.charCodeAt(i));
    const v1 = b64Val(input.charCodeAt(i + 1));
    const v2 = b64Val(input.charCodeAt(i + 2));
    if (v0 < 0 || v1 < 0 || v2 < 0 || (v2 & 0x03) !== 0) return null;
    out[pos++] = (v0 << 2) | (v1 >>> 4);
    out[pos++] = ((v1 << 4) | (v2 >>> 2)) & 0xff;
  }
  return out;
}

export function parseContainerId(text: string): Uint8Array | null {
  if (text.length !== CONTAINER_ID_B64_LEN) return null;
  const raw = decodeB64Url(text);
  return raw && raw.length === CONTAINER_ID_BYTES ? raw : null;
}

export function parseToken(text: string): Uint8Array | null {
  if (text.length !== TOKEN_B64_LEN) return null;
  const raw = decodeB64Url(text);
  return raw && raw.length === TOKEN_BYTES ? raw : null;
}

export function parseBearer(header: string | null): Uint8Array | null {
  if (!header) return null;
  // RFC 9110 §5.6.3: strip HTTP OWS (SP / HTAB) only, never Unicode whitespace.
  const trimmed = header.replace(/^[ \t]+|[ \t]+$/g, "");
  if (!trimmed.startsWith("Bearer ")) return null;
  return parseToken(trimmed.slice(7));
}

/** Constant-time equality over equal-length byte arrays. */
export function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) {
    diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  }
  return diff === 0;
}

function writeU64Be(dst: Uint8Array, offset: number, val: bigint): void {
  for (let i = 0; i < 8; i++) {
    const shift = BigInt((7 - i) * 8);
    dst[offset + i] = Number((val >> shift) & 0xffn);
  }
}

export function challengeMacInput(
  nonce: Uint8Array,
  difficultyBits: number,
  expiresAt: bigint,
): Uint8Array {
  const buf = new Uint8Array(70);
  buf.set(CHALLENGE_MAC_DOMAIN, 0);
  buf.set(nonce, 29);
  buf[61] = difficultyBits & 0xff;
  writeU64Be(buf, 62, expiresAt);
  return buf;
}

export async function computePowMac(
  serverSecret: Uint8Array,
  nonce: Uint8Array,
  difficultyBits: number,
  expiresAt: bigint,
): Promise<Uint8Array> {
  return hmacSha256(serverSecret, challengeMacInput(nonce, difficultyBits, expiresAt));
}

export async function verifyPowMac(
  serverSecret: Uint8Array,
  nonce: Uint8Array,
  difficultyBits: number,
  expiresAt: bigint,
  mac: Uint8Array,
): Promise<boolean> {
  if (nonce.length !== 32 || mac.length !== 32) return false;
  return sameBytes(await computePowMac(serverSecret, nonce, difficultyBits, expiresAt), mac);
}

export async function powHash(
  nonce: Uint8Array,
  difficultyBits: number,
  expiresAt: bigint,
  mac: Uint8Array,
  counter: bigint,
): Promise<Uint8Array> {
  const buf = new Uint8Array(104);
  buf.set(POW_DOMAIN, 0);
  buf.set(nonce, 23);
  buf[55] = difficultyBits & 0xff;
  writeU64Be(buf, 56, expiresAt);
  buf.set(mac, 64);
  writeU64Be(buf, 96, counter);
  return sha256(buf);
}

/** Count leading zero bits of a 32-byte digest (0..=256). */
export function leadingZeroBits(digest: Uint8Array): number {
  let total = 0;
  for (let i = 0; i < digest.length; i++) {
    const b = digest[i] ?? 0;
    if (b === 0) {
      total += 8;
    } else {
      total += Math.clz32(b) - 24;
      break;
    }
  }
  return total;
}

export async function verifyPow(
  nonce: Uint8Array,
  difficultyBits: number,
  expiresAt: bigint,
  mac: Uint8Array,
  counter: bigint,
): Promise<boolean> {
  if (difficultyBits < 0 || difficultyBits > MAX_POW_DIFFICULTY) return false;
  if (nonce.length !== 32 || mac.length !== 32) return false;
  const digest = await powHash(nonce, difficultyBits, expiresAt, mac, counter);
  return leadingZeroBits(digest) >= difficultyBits;
}

export async function hashDeleteToken(token: Uint8Array): Promise<Uint8Array> {
  const buf = new Uint8Array(58);
  buf.set(DELETE_TOKEN_DOMAIN, 0);
  buf.set(token, 26);
  return sha256(buf);
}

export async function verifyDeleteToken(
  token: Uint8Array,
  expectedHash: Uint8Array,
): Promise<boolean> {
  if (token.length !== 32 || expectedHash.length !== 32) return false;
  return sameBytes(await hashDeleteToken(token), expectedHash);
}

const CLIENT_HASH_DOMAIN = enc.encode("totaldrop TD0 store client:");

export async function computeClientHash(
  serverSecret: Uint8Array,
  clientKey: string,
): Promise<string> {
  const keyBytes = enc.encode(clientKey);
  const input = new Uint8Array(CLIENT_HASH_DOMAIN.byteLength + keyBytes.byteLength);
  input.set(CLIENT_HASH_DOMAIN, 0);
  input.set(keyBytes, CLIENT_HASH_DOMAIN.byteLength);
  return hex(await hmacSha256(serverSecret, input));
}

export function hex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

export type StoreRoute =
  | { kind: "health" }
  | { kind: "challenge" }
  | { kind: "alloc" }
  | { kind: "container"; id: string; rawId: Uint8Array }
  | { kind: "manifest"; id: string; rawId: Uint8Array }
  | { kind: "chunk"; id: string; rawId: Uint8Array; entry: number; index: number }
  | { kind: "finalize"; id: string; rawId: Uint8Array }
  | { kind: "report"; id: string; rawId: Uint8Array };

export function parseCanonicalU32(segment: string): number | null {
  if (!/^(0|[1-9][0-9]{0,9})$/.test(segment)) return null;
  const n = Number(segment);
  return Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff ? n : null;
}

export function parseRoute(pathname: string): StoreRoute | null {
  if (pathname === "/" || pathname === "/v0") return { kind: "health" };
  if (pathname === "/v0/store/challenge") return { kind: "challenge" };
  if (pathname === "/v0/store/alloc") return { kind: "alloc" };
  if (!pathname.startsWith("/v0/store/")) return null;
  const parts = pathname.slice("/v0/store/".length).split("/");
  const id = parts[0];
  if (!id) return null;
  const rawId = parseContainerId(id);
  if (!rawId) return null;
  if (parts.length === 1) return { kind: "container", id, rawId };
  if (parts.length === 2) {
    if (parts[1] === "manifest") return { kind: "manifest", id, rawId };
    if (parts[1] === "finalize") return { kind: "finalize", id, rawId };
    if (parts[1] === "report") return { kind: "report", id, rawId };
    return null;
  }
  if (parts.length === 4 && parts[1] === "chunks") {
    const entry = parseCanonicalU32(parts[2] ?? "");
    const index = parseCanonicalU32(parts[3] ?? "");
    if (entry === null || index === null) return null;
    if (entry >= MAX_ENTRIES || index >= MAX_CHUNKS) return null;
    return { kind: "chunk", id, rawId, entry, index };
  }
  return null;
}

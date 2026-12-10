// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Deterministic CBOR encoder and strict decoder for TotalDrop store control
// messages (Protocol v0 section 9). Supports unsigned 64-bit integers via
// bigint/number, byte strings, UTF-8 text strings, booleans, and ascending
// integer-keyed maps with depth, key-count, duplicate-key, and trailing-byte
// enforcement.

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

export const MAX_MAP_KEYS = 64;
export const MAX_DEPTH = 16;

export type CborValue = bigint | Uint8Array | string | boolean | Map<number, CborValue>;

const MAX_U64 = 0xffffffffffffffffn;

function writeHead(out: number[], major: number, value: bigint): void {
  if (value < 0n || value > MAX_U64) {
    throw new Error("CBOR integer out of u64 range");
  }
  const hi = (major & 0x07) << 5;
  if (value < 24n) {
    out.push(hi | Number(value));
  } else if (value <= 0xffn) {
    out.push(hi | 24, Number(value));
  } else if (value <= 0xffffn) {
    const n = Number(value);
    out.push(hi | 25, (n >>> 8) & 0xff, n & 0xff);
  } else if (value <= 0xffffffffn) {
    const n = Number(value);
    out.push(hi | 26, (n >>> 24) & 0xff, (n >>> 16) & 0xff, (n >>> 8) & 0xff, n & 0xff);
  } else {
    out.push(hi | 27);
    for (let shift = 56n; shift >= 0n; shift -= 8n) {
      out.push(Number((value >> shift) & 0xffn));
    }
  }
}

function encodeValue(out: number[], v: CborValue, depth: number): void {
  if (depth > MAX_DEPTH) throw new Error("CBOR depth limit");
  if (typeof v === "bigint") {
    writeHead(out, 0, v);
    return;
  }
  if (v instanceof Uint8Array) {
    writeHead(out, 2, BigInt(v.length));
    for (let i = 0; i < v.length; i++) {
      out.push(v[i] ?? 0);
    }
    return;
  }
  if (typeof v === "string") {
    const bytes = encoder.encode(v);
    writeHead(out, 3, BigInt(bytes.length));
    for (let i = 0; i < bytes.length; i++) {
      out.push(bytes[i] ?? 0);
    }
    return;
  }
  if (typeof v === "boolean") {
    out.push(v ? 0xf5 : 0xf4);
    return;
  }
  if (v instanceof Map) {
    const entries = Array.from(v.entries()).sort((a, b) => a[0] - b[0]);
    writeHead(out, 5, BigInt(entries.length));
    for (const [k, val] of entries) {
      if (!Number.isSafeInteger(k) || k < 0) {
        throw new Error("CBOR map key must be a non-negative safe integer");
      }
      writeHead(out, 0, BigInt(k));
      encodeValue(out, val, depth + 1);
    }
    return;
  }
  throw new Error("unsupported CBOR value");
}

/** Deterministically encode an integer-keyed CBOR map. */
export function encodeMap(
  entries: ReadonlyArray<readonly [number, CborValue]>,
): Uint8Array<ArrayBuffer> {
  const map = new Map<number, CborValue>();
  for (const [k, v] of entries) {
    map.set(k, v);
  }
  const out: number[] = [];
  encodeValue(out, map, 0);
  return new Uint8Array(out);
}

class Reader {
  private readonly data: Uint8Array;
  private pos = 0;

  constructor(data: Uint8Array) {
    this.data = data;
  }

  get remaining(): number {
    return this.data.length - this.pos;
  }

  private nextByte(): number {
    if (this.pos >= this.data.length) throw new Error("unexpected EOF");
    const b = this.data[this.pos];
    this.pos++;
    if (b === undefined) throw new Error("unexpected EOF");
    return b;
  }

  private readArg(info: number): bigint {
    if (info < 24) return BigInt(info);
    if (info === 24) {
      const val = BigInt(this.nextByte());
      if (val < 24n) throw new Error("non-canonical CBOR integer");
      return val;
    }
    if (info === 25) {
      const b0 = this.nextByte();
      const b1 = this.nextByte();
      const val = BigInt((b0 << 8) | b1);
      if (val <= 0xffn) throw new Error("non-canonical CBOR integer");
      return val;
    }
    if (info === 26) {
      let acc = 0n;
      for (let i = 0; i < 4; i++) {
        acc = (acc << 8n) | BigInt(this.nextByte());
      }
      if (acc <= 0xffffn) throw new Error("non-canonical CBOR integer");
      return acc;
    }
    if (info === 27) {
      let acc = 0n;
      for (let i = 0; i < 8; i++) {
        acc = (acc << 8n) | BigInt(this.nextByte());
      }
      if (acc <= 0xffffffffn) throw new Error("non-canonical CBOR integer");
      return acc;
    }
    throw new Error("unsupported CBOR additional info");
  }

  private readSlice(lenBig: bigint): Uint8Array {
    if (lenBig > BigInt(this.remaining)) throw new Error("truncated CBOR payload");
    const len = Number(lenBig);
    const slice = this.data.slice(this.pos, this.pos + len);
    this.pos += len;
    return slice;
  }

  readValue(depth: number): CborValue {
    if (depth > MAX_DEPTH) throw new Error("CBOR depth exceeded");
    const head = this.nextByte();
    const major = head >>> 5;
    const info = head & 0x1f;
    switch (major) {
      case 0:
        return this.readArg(info);
      case 2:
        return this.readSlice(this.readArg(info));
      case 3: {
        const bytes = this.readSlice(this.readArg(info));
        return decoder.decode(bytes);
      }
      case 5: {
        const countBig = this.readArg(info);
        if (countBig > BigInt(MAX_MAP_KEYS)) throw new Error("too many map keys");
        const count = Number(countBig);
        const map = new Map<number, CborValue>();
        let prevKey: number | null = null;
        for (let i = 0; i < count; i++) {
          const kHead = this.nextByte();
          if ((kHead >>> 5) !== 0) throw new Error("map key must be unsigned integer");
          const kBig = this.readArg(kHead & 0x1f);
          if (kBig > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error("map key out of range");
          const key = Number(kBig);
          if (map.has(key)) throw new Error("duplicate map key");
          if (prevKey !== null && key < prevKey) {
            throw new Error("non-canonical map key order");
          }
          prevKey = key;
          map.set(key, this.readValue(depth + 1));
        }
        return map;
      }
      case 7:
        if (info === 20) return false;
        if (info === 21) return true;
        throw new Error("unsupported CBOR simple value");
      default:
        throw new Error("unsupported CBOR major type");
    }
  }
}

/** Strictly decode a top-level CBOR map, rejecting trailing bytes, duplicates, and non-canonical order/integers. */
export function decodeMap(data: Uint8Array, maxBytes = 16 * 1024): Map<number, CborValue> {
  if (data.length > maxBytes) throw new Error("CBOR message too large");
  const reader = new Reader(data);
  const val = reader.readValue(0);
  if (reader.remaining !== 0) throw new Error("trailing bytes after CBOR message");
  if (!(val instanceof Map)) throw new Error("top-level CBOR value must be a map");
  return val;
}

/** Reject any integer keys outside the schema's permitted set. */
export function assertKnownKeys(map: Map<number, CborValue>, allowed: ReadonlySet<number>): void {
  for (const key of map.keys()) {
    if (!allowed.has(key)) {
      throw new Error(`unknown map key ${key}`);
    }
  }
}

export function reqU64(map: Map<number, CborValue>, key: number): bigint {
  const v = map.get(key);
  if (typeof v !== "bigint") throw new Error(`invalid u64 field ${key}`);
  return v;
}

export function reqBytes(map: Map<number, CborValue>, key: number, len: number): Uint8Array {
  const v = map.get(key);
  if (!(v instanceof Uint8Array) || v.length !== len) {
    throw new Error(`invalid bytes field ${key}`);
  }
  return v;
}

export function reqText(map: Map<number, CborValue>, key: number): string {
  const v = map.get(key);
  if (typeof v !== "string") throw new Error(`invalid text field ${key}`);
  return v;
}

export function optText(map: Map<number, CborValue>, key: number): string | undefined {
  const v = map.get(key);
  if (v === undefined) return undefined;
  if (typeof v !== "string") throw new Error(`invalid optional text field ${key}`);
  return v;
}

export function reqMap(map: Map<number, CborValue>, key: number): Map<number, CborValue> {
  const v = map.get(key);
  if (!(v instanceof Map)) throw new Error(`invalid map field ${key}`);
  return v;
}

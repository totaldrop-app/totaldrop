// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Zero-dependency BLAKE3 (hash and keyed_hash) in strict TypeScript, matching
// the official BLAKE3 specification and Rust `blake3 1.8.7`.

const IV = new Uint32Array([
  0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
  0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
]);

const MSG_PERMUTATION = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8] as const;

const BLOCK_LEN = 64;
const CHUNK_LEN = 1024;

const CHUNK_START = 1;
const CHUNK_END = 2;
const PARENT = 4;
const ROOT = 8;
const KEYED_HASH = 16;

function rotr32(x: number, n: number): number {
  return ((x >>> n) | (x << (32 - n))) >>> 0;
}

function g(
  state: Uint32Array,
  a: number,
  b: number,
  c: number,
  d: number,
  mx: number,
  my: number,
): void {
  let sa = state[a] ?? 0;
  let sb = state[b] ?? 0;
  let sc = state[c] ?? 0;
  let sd = state[d] ?? 0;

  sa = (sa + sb + mx) >>> 0;
  sd = rotr32(sd ^ sa, 16);
  sc = (sc + sd) >>> 0;
  sb = rotr32(sb ^ sc, 12);
  sa = (sa + sb + my) >>> 0;
  sd = rotr32(sd ^ sa, 8);
  sc = (sc + sd) >>> 0;
  sb = rotr32(sb ^ sc, 7);

  state[a] = sa;
  state[b] = sb;
  state[c] = sc;
  state[d] = sd;
}

function round(state: Uint32Array, m: Uint32Array): void {
  g(state, 0, 4, 8, 12, m[0] ?? 0, m[1] ?? 0);
  g(state, 1, 5, 9, 13, m[2] ?? 0, m[3] ?? 0);
  g(state, 2, 6, 10, 14, m[4] ?? 0, m[5] ?? 0);
  g(state, 3, 7, 11, 15, m[6] ?? 0, m[7] ?? 0);
  g(state, 0, 5, 10, 15, m[8] ?? 0, m[9] ?? 0);
  g(state, 1, 6, 11, 12, m[10] ?? 0, m[11] ?? 0);
  g(state, 2, 7, 8, 13, m[12] ?? 0, m[13] ?? 0);
  g(state, 3, 4, 9, 14, m[14] ?? 0, m[15] ?? 0);
}

function permute(m: Uint32Array): Uint32Array<ArrayBuffer> {
  const next = new Uint32Array(16);
  for (let i = 0; i < 16; i++) {
    const src = MSG_PERMUTATION[i] ?? 0;
    next[i] = m[src] ?? 0;
  }
  return next;
}

function compress(
  cv: Uint32Array,
  blockWords: Uint32Array,
  counter: bigint,
  blockLen: number,
  flags: number,
): Uint32Array {
  const state = new Uint32Array(16);
  for (let i = 0; i < 8; i++) {
    state[i] = cv[i] ?? 0;
  }
  state[8] = IV[0] ?? 0;
  state[9] = IV[1] ?? 0;
  state[10] = IV[2] ?? 0;
  state[11] = IV[3] ?? 0;
  state[12] = Number(counter & 0xffffffffn) >>> 0;
  state[13] = Number((counter >> 32n) & 0xffffffffn) >>> 0;
  state[14] = blockLen >>> 0;
  state[15] = flags >>> 0;

  let m = new Uint32Array(blockWords);
  round(state, m);
  m = permute(m);
  round(state, m);
  m = permute(m);
  round(state, m);
  m = permute(m);
  round(state, m);
  m = permute(m);
  round(state, m);
  m = permute(m);
  round(state, m);
  m = permute(m);
  round(state, m);

  for (let i = 0; i < 8; i++) {
    state[i] = ((state[i] ?? 0) ^ (state[i + 8] ?? 0)) >>> 0;
    state[i + 8] = ((state[i + 8] ?? 0) ^ (cv[i] ?? 0)) >>> 0;
  }
  return state;
}

function bytesToWords(bytes: Uint8Array, wordCount: number): Uint32Array {
  const words = new Uint32Array(wordCount);
  for (let i = 0; i < wordCount; i++) {
    const off = i * 4;
    const b0 = bytes[off] ?? 0;
    const b1 = bytes[off + 1] ?? 0;
    const b2 = bytes[off + 2] ?? 0;
    const b3 = bytes[off + 3] ?? 0;
    words[i] = (b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)) >>> 0;
  }
  return words;
}

function wordsToBytes(words: Uint32Array, byteLen: number): Uint8Array {
  const out = new Uint8Array(byteLen);
  for (let i = 0; i < byteLen; i++) {
    const w = words[i >>> 2] ?? 0;
    out[i] = (w >>> ((i & 3) * 8)) & 0xff;
  }
  return out;
}

interface Output {
  inputCv: Uint32Array;
  blockWords: Uint32Array;
  counter: bigint;
  blockLen: number;
  flags: number;
}

function chainingValue(out: Output): Uint32Array {
  return compress(out.inputCv, out.blockWords, out.counter, out.blockLen, out.flags).slice(0, 8);
}

function rootOutputBytes(out: Output): Uint8Array {
  const words = compress(out.inputCv, out.blockWords, 0n, out.blockLen, out.flags | ROOT);
  return wordsToBytes(words, 32);
}

function parentOutput(
  leftCv: Uint32Array,
  rightCv: Uint32Array,
  keyWords: Uint32Array,
  flags: number,
): Output {
  const blockWords = new Uint32Array(16);
  for (let i = 0; i < 8; i++) {
    blockWords[i] = leftCv[i] ?? 0;
    blockWords[i + 8] = rightCv[i] ?? 0;
  }
  return {
    inputCv: keyWords,
    blockWords,
    counter: 0n,
    blockLen: BLOCK_LEN,
    flags: flags | PARENT,
  };
}

function chunkOutput(
  chunk: Uint8Array,
  chunkCounter: bigint,
  keyWords: Uint32Array,
  flags: number,
): Output {
  let cv = new Uint32Array(keyWords);
  let pos = 0;
  let blocksCompressed = 0;
  while (chunk.length - pos > BLOCK_LEN) {
    const block = chunk.subarray(pos, pos + BLOCK_LEN);
    const blockWords = bytesToWords(block, 16);
    const startFlag = blocksCompressed === 0 ? CHUNK_START : 0;
    cv = compress(cv, blockWords, chunkCounter, BLOCK_LEN, flags | startFlag).slice(0, 8);
    pos += BLOCK_LEN;
    blocksCompressed++;
  }
  const rem = chunk.subarray(pos);
  const padded = new Uint8Array(BLOCK_LEN);
  padded.set(rem);
  const startFlag = blocksCompressed === 0 ? CHUNK_START : 0;
  return {
    inputCv: cv,
    blockWords: bytesToWords(padded, 16),
    counter: chunkCounter,
    blockLen: rem.length,
    flags: flags | startFlag | CHUNK_END,
  };
}

function blake3Internal(input: Uint8Array, keyWords: Uint32Array, flags: number): Uint8Array {
  if (input.length <= CHUNK_LEN) {
    return rootOutputBytes(chunkOutput(input, 0n, keyWords, flags));
  }

  const cvStack: Uint32Array[] = [];
  let chunkCounter = 0n;
  let pos = 0;

  while (input.length - pos > CHUNK_LEN) {
    const chunk = input.subarray(pos, pos + CHUNK_LEN);
    let newCv = chainingValue(chunkOutput(chunk, chunkCounter, keyWords, flags));
    chunkCounter += 1n;
    let totalChunks = chunkCounter;
    while ((totalChunks & 1n) === 0n) {
      const left = cvStack.pop();
      if (left === undefined) break;
      newCv = chainingValue(parentOutput(left, newCv, keyWords, flags));
      totalChunks >>= 1n;
    }
    cvStack.push(newCv);
    pos += CHUNK_LEN;
  }

  let out = chunkOutput(input.subarray(pos), chunkCounter, keyWords, flags);
  while (cvStack.length > 0) {
    const left = cvStack.pop();
    if (left === undefined) break;
    out = parentOutput(left, chainingValue(out), keyWords, flags);
  }
  return rootOutputBytes(out);
}

/** Standard 32-byte BLAKE3 hash. */
export function blake3Hash(input: Uint8Array): Uint8Array {
  return blake3Internal(input, IV, 0);
}

/** Keyed 32-byte BLAKE3 MAC (key MUST be 32 bytes). */
export function blake3KeyedHash(key: Uint8Array, input: Uint8Array): Uint8Array {
  if (key.length !== 32) {
    throw new Error("BLAKE3 keyed_hash requires a 32-byte key");
  }
  const keyWords = bytesToWords(key, 8);
  return blake3Internal(input, keyWords, KEYED_HASH);
}

// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Live TLS & post-quantum cryptography auditor (NSA CSA PP-26-4956 Action 6).
//
// Usage:
//   node server/tools/tls-audit.mjs <host[:port]> [--strict-pqc] [--check-tls12] [--json]
//
// Inspects a TLS endpoint for:
//   - TLS 1.3 enforcement (and optional active probe that TLS 1.2 is refused)
//   - 256-bit AEAD cipher suites (TLS_AES_256_GCM_SHA384 / TLS_CHACHA20_POLY1305_SHA256)
//   - RFC 10024 post-quantum hybrid key exchange (SecP384r1MLKEM1024 / X25519MLKEM768)
//     vs. residual classical-only or weak (P-256 / DH < 3072 / ML-KEM-512) key exchange
//   - Server certificate chain key types, sizes (FIPS 204 ML-DSA / FIPS 205
//     SLH-DSA post-quantum certs via direct ASN.1 DER SPKI OID inspection,
//     CNSA 1.0 RSA >= 3072 / P-384 baseline, or residual P-256 / RSA-2048),
//     and expiration window.

import { X509Certificate } from "node:crypto";
import { realpathSync } from "node:fs";
import net from "node:net";
import tls from "node:tls";
import { fileURLToPath } from "node:url";

const APPROVED_TLS13_CIPHERS = "TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256";
const PRIMARY_ECDH_CURVES = "SecP384r1MLKEM1024:X25519MLKEM768:P-384:X25519:P-256";
const PROBED_PQC_GROUPS = ["SecP384r1MLKEM1024", "X25519MLKEM768"];
const ALLOWED_FLAGS = new Set(["--strict-pqc", "--check-tls12", "--json"]);

const PQC_GROUPS = new Set([
  "x25519mlkem768",
  "secp384r1mlkem1024",
  "secp256r1mlkem768",
  "mlkem1024",
  "mlkem768",
]);

const WEAK_PQC_GROUPS = new Set(["mlkem512"]);
const CNSA1_GROUPS = new Set(["p-384", "secp384r1", "p-521", "secp521r1"]);
const CLASSICAL_STRONG_GROUPS = new Set(["x25519", "x448"]);
const WEAK_EC_GROUPS = new Set(["p-256", "prime256v1", "secp256r1", "p-224", "secp224r1"]);

// DER-encoded OID value bytes under NIST CSOR id-sigAlgs (2.16.840.1.101.3.4.3.*).
// Node 22's X509Certificate.publicKey.asymmetricKeyType returns `undefined` for
// ML-DSA / SLH-DSA SPKIs even on OpenSSL 3.5; inspecting the SPKI OID directly
// keeps post-deploy probes compatible with 2027 PQ-authenticated TLS certs.
const PQC_SPKI_OIDS = new Map([
  // NIST FIPS 204 ML-DSA (RFC 9881: 2.16.840.1.101.3.4.3.17..19)
  ["608648016503040311", "ML-DSA-44"],
  ["608648016503040312", "ML-DSA-65"],
  ["608648016503040313", "ML-DSA-87"],
  // NIST FIPS 205 SLH-DSA (RFC 9909: 2.16.840.1.101.3.4.3.20..31)
  ["608648016503040314", "SLH-DSA-SHA2-128s"],
  ["608648016503040315", "SLH-DSA-SHA2-128f"],
  ["608648016503040316", "SLH-DSA-SHA2-192s"],
  ["608648016503040317", "SLH-DSA-SHA2-192f"],
  ["608648016503040318", "SLH-DSA-SHA2-256s"],
  ["608648016503040319", "SLH-DSA-SHA2-256f"],
  ["60864801650304031a", "SLH-DSA-SHAKE-128s"],
  ["60864801650304031b", "SLH-DSA-SHAKE-128f"],
  ["60864801650304031c", "SLH-DSA-SHAKE-192s"],
  ["60864801650304031d", "SLH-DSA-SHAKE-192f"],
  ["60864801650304031e", "SLH-DSA-SHAKE-256s"],
  ["60864801650304031f", "SLH-DSA-SHAKE-256f"],
]);

const TLS12_REJECT_CODES = new Set([
  "ERR_SSL_TLSV1_ALERT_PROTOCOL_VERSION",
  "ERR_SSL_UNSUPPORTED_PROTOCOL",
  "ERR_SSL_NO_PROTOCOLS_AVAILABLE",
  "ERR_SSL_WRONG_VERSION_NUMBER",
  "ERR_SSL_TLSV1_ALERT_INAPPROPRIATE_FALLBACK",
]);

/**
 * Strip C0/C1 control characters and Unicode BiDi/invisible format controls
 * before logging or displaying untrusted peer-supplied text.
 * @param {unknown} value
 */
export function sanitizeText(value) {
  if (value === null || value === undefined) return "";
  return String(value)
    .replace(/[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * Classify a negotiated TLS protocol version string.
 * @param {string | null | undefined} protocol
 */
export function classifyProtocol(protocol) {
  const safe = sanitizeText(protocol) || "unknown";
  if (safe === "TLSv1.3") {
    return { status: "ok", protocol: safe, detail: "TLS 1.3 negotiated" };
  }
  return {
    status: "fail",
    protocol: safe,
    detail: `expected TLSv1.3, negotiated ${safe}`,
  };
}

/**
 * Classify a negotiated TLS cipher suite name against the 256-bit CNSA 2.0 /
 * TotalDrop TLS 1.3 floor.
 * @param {string | null | undefined} cipherName
 */
export function classifyCipher(cipherName) {
  const name = sanitizeText(cipherName) || "unknown";
  if (name === "TLS_AES_256_GCM_SHA384") {
    return { status: "cnsa2", cipher: name, bits: 256, detail: "CNSA 2.0 approved (AES-256-GCM-SHA384)" };
  }
  if (name === "TLS_CHACHA20_POLY1305_SHA256") {
    return { status: "ok", cipher: name, bits: 256, detail: "256-bit AEAD (ChaCha20-Poly1305)" };
  }
  if (name === "TLS_AES_128_GCM_SHA256") {
    return { status: "fail", cipher: name, bits: 128, detail: "128-bit cipher below CNSA 2.0 256-bit floor" };
  }
  return { status: "fail", cipher: name, bits: 0, detail: `unapproved or legacy cipher: ${name}` };
}

/**
 * Classify `socket.getEphemeralKeyInfo()` or explicit PQC probe output.
 * @param {{ type?: string, name?: string, size?: number } | null | undefined} info
 */
export function classifyKeyExchange(info) {
  if (!info || (!info.type && !info.name)) {
    return { status: "unknown", group: "unknown", detail: "ephemeral key exchange not reported by TLS runtime" };
  }
  const rawName = sanitizeText(info.name || info.type) || "unknown";
  const lower = rawName.toLowerCase();

  if (PQC_GROUPS.has(lower)) {
    return { status: "pqc", group: rawName, detail: `post-quantum key exchange (${rawName})` };
  }
  if (WEAK_PQC_GROUPS.has(lower)) {
    return {
      status: "weak",
      group: rawName,
      detail: `Category-1 PQC group (${rawName}) is excluded from RFC 10024 and CNSA 2.0`,
    };
  }
  if (CNSA1_GROUPS.has(lower)) {
    return { status: "cnsa1", group: rawName, detail: `classical CNSA 1.0 group (${rawName}); no PQC` };
  }
  if (CLASSICAL_STRONG_GROUPS.has(lower)) {
    return { status: "classical", group: rawName, detail: `classical ECDHE (${rawName}); no PQC` };
  }
  if (WEAK_EC_GROUPS.has(lower)) {
    return { status: "weak", group: rawName, detail: `weak/non-CNSA elliptic curve (${rawName})` };
  }
  if (lower === "dh") {
    const size = Number(info.size ?? 0);
    if (size >= 3072) {
      return { status: "cnsa1", group: `DH-${size}`, detail: `classical CNSA 1.0 DH (${size}-bit); no PQC` };
    }
    return { status: "weak", group: `DH-${size}`, detail: `deprecated DH group below 3072 bits (${size}-bit)` };
  }
  return { status: "unknown", group: rawName, detail: `unrecognized key exchange group (${rawName})` };
}

/**
 * Read a single strict DER TLV element within `[offset, end)`.
 * Rejects indefinite lengths, non-minimal long lengths, high-tag forms, and
 * out-of-bounds slices.
 * @param {Uint8Array} buf
 * @param {number} offset
 * @param {number} end
 */
function readDerTlv(buf, offset, end) {
  if (offset < 0 || offset + 2 > end) return null;
  const tag = buf[offset];
  if ((tag & 0x1f) === 0x1f) return null;

  const firstLen = buf[offset + 1];
  let len = 0;
  let valueStart = offset + 2;

  if (firstLen < 0x80) {
    len = firstLen;
  } else {
    const numOctets = firstLen & 0x7f;
    if (numOctets === 0 || numOctets > 4 || offset + 2 + numOctets > end) {
      return null;
    }
    // Strict DER: multi-octet lengths must be minimally encoded.
    if (buf[offset + 2] === 0x00) return null;
    for (let i = 0; i < numOctets; i += 1) {
      len = len * 256 + buf[offset + 2 + i];
    }
    if (len < 0x80) return null;
    valueStart = offset + 2 + numOctets;
  }

  const valueEnd = valueStart + len;
  if (valueEnd > end) return null;
  return { tag, valueStart, valueEnd, next: valueEnd };
}

/**
 * Extract the hex-encoded AlgorithmIdentifier OID value bytes strictly from
 * `Certificate.tbsCertificate.subjectPublicKeyInfo.algorithm.algorithm`
 * (RFC 5280 §4.1). Returns `null` on malformed DER so attacker-controlled
 * extensions or Subject fields can never spoof a post-quantum SPKI OID.
 * @param {Uint8Array} rawDer
 * @returns {string | null}
 */
export function extractSpkiOidHex(rawDer) {
  if (!(rawDer instanceof Uint8Array) || rawDer.length === 0) return null;

  const cert = readDerTlv(rawDer, 0, rawDer.length);
  if (!cert || cert.tag !== 0x30 || cert.next !== rawDer.length) return null;

  const tbs = readDerTlv(rawDer, cert.valueStart, cert.valueEnd);
  if (!tbs || tbs.tag !== 0x30) return null;

  let pos = tbs.valueStart;
  const tbsEnd = tbs.valueEnd;

  // Optional [0] EXPLICIT Version (present in v2/v3 certificates, omitted in v1).
  let field = readDerTlv(rawDer, pos, tbsEnd);
  if (!field) return null;
  if (field.tag === 0xa0) {
    pos = field.next;
    field = readDerTlv(rawDer, pos, tbsEnd);
    if (!field) return null;
  }

  // serialNumber (INTEGER)
  if (field.tag !== 0x02) return null;
  pos = field.next;

  // signature, issuer, validity, subject (4 mandatory SEQUENCEs)
  for (let i = 0; i < 4; i += 1) {
    const seq = readDerTlv(rawDer, pos, tbsEnd);
    if (!seq || seq.tag !== 0x30) return null;
    pos = seq.next;
  }

  // subjectPublicKeyInfo (SEQUENCE { algorithm AlgorithmIdentifier, subjectPublicKey BIT STRING })
  const spki = readDerTlv(rawDer, pos, tbsEnd);
  if (!spki || spki.tag !== 0x30) return null;

  const algId = readDerTlv(rawDer, spki.valueStart, spki.valueEnd);
  if (!algId || algId.tag !== 0x30) return null;

  const pubKeyBits = readDerTlv(rawDer, algId.next, spki.valueEnd);
  if (!pubKeyBits || pubKeyBits.tag !== 0x03 || pubKeyBits.next !== spki.valueEnd) {
    return null;
  }

  const oid = readDerTlv(rawDer, algId.valueStart, algId.valueEnd);
  if (!oid || oid.tag !== 0x06 || oid.valueEnd <= oid.valueStart) return null;

  return Buffer.from(rawDer.subarray(oid.valueStart, oid.valueEnd)).toString("hex");
}

/**
 * Classify a single X.509 certificate public key and validity window.
 * @param {Buffer | Uint8Array | string} rawCert
 * @param {number} [nowMs]
 */
export function classifyCertificateDer(rawCert, nowMs = Date.now()) {
  const x509 = new X509Certificate(rawCert);
  const validToMs = Date.parse(x509.validTo);
  const daysRemaining = Number.isFinite(validToMs)
    ? Math.floor((validToMs - nowMs) / 86_400_000)
    : null;

  const spkiOidHex = extractSpkiOidHex(x509.raw);
  const pqcSpkiAlg = spkiOidHex ? PQC_SPKI_OIDS.get(spkiOidHex) : undefined;

  let status = "unknown";
  let keySummary = "unknown";

  if (pqcSpkiAlg) {
    status = "pqc";
    keySummary = pqcSpkiAlg;
  } else {
    let pub = null;
    try {
      pub = x509.publicKey;
    } catch {
      pub = null;
    }
    const keyType = String(pub?.asymmetricKeyType ?? "unknown").toLowerCase();
    const details = pub?.asymmetricKeyDetails ?? {};
    keySummary = keyType;

    if (keyType.startsWith("ml-dsa") || keyType.startsWith("slh-dsa")) {
      status = "pqc";
      keySummary = keyType.toUpperCase();
    } else if (keyType === "ec") {
      const curve = String(details.namedCurve ?? "unknown").toLowerCase();
      keySummary = `ECDSA-${curve}`;
      if (curve === "secp384r1" || curve === "p-384" || curve === "secp521r1" || curve === "p-521") {
        status = "cnsa1";
      } else if (curve === "prime256v1" || curve === "secp256r1" || curve === "p-256") {
        status = "residual-p256";
      } else {
        status = "weak";
      }
    } else if (keyType === "rsa" || keyType === "rsa-pss") {
      const bits = Number(details.modulusLength ?? 0);
      keySummary = `RSA-${bits}`;
      if (bits >= 3072) {
        status = "cnsa1";
      } else if (bits >= 2048) {
        status = "residual-rsa2k";
      } else {
        status = "weak";
      }
    } else if (keyType === "ed25519" || keyType === "ed448") {
      status = "residual-eddsa";
      keySummary = keyType.toUpperCase();
    } else {
      status = "weak";
    }
  }

  return {
    subject: sanitizeText(x509.subject),
    issuer: sanitizeText(x509.issuer),
    keySummary: sanitizeText(keySummary),
    status,
    daysRemaining,
    expired: daysRemaining !== null && daysRemaining < 0,
  };
}

/**
 * Walk `socket.getPeerCertificate(true)` safely (capped at 10 certs) and
 * classify each certificate in the chain.
 * @param {import("node:tls").DetailedPeerCertificate | null | undefined} leaf
 * @param {number} [nowMs]
 */
export function inspectCertificateChain(leaf, nowMs = Date.now()) {
  const chain = [];
  const seen = new Set();
  let cur = leaf;
  while (cur && cur.raw && chain.length < 10) {
    const fp = cur.fingerprint256 ?? cur.raw.toString("hex");
    if (seen.has(fp)) break;
    seen.add(fp);
    chain.push(classifyCertificateDer(cur.raw, nowMs));
    if (!cur.issuerCertificate || cur.issuerCertificate === cur) break;
    cur = cur.issuerCertificate;
  }
  return chain;
}

function isTlsHandshakeFallbackCandidate(err) {
  const code = typeof err?.code === "string" ? err.code : "";
  return code.startsWith("ERR_SSL_") || code === "ECONNRESET";
}

export function isExplicitTls12Rejection(err) {
  const code = typeof err?.code === "string" ? err.code : "";
  if (TLS12_REJECT_CODES.has(code)) return true;
  const msg = typeof err?.message === "string" ? err.message.toLowerCase() : "";
  return (
    msg.includes("protocol version") ||
    msg.includes("unsupported protocol") ||
    msg.includes("no protocols available") ||
    msg.includes("inappropriate fallback")
  );
}

function connectOnce(tlsOptions, timeoutMs) {
  return new Promise((resolve, reject) => {
    let settled = false;
    let socket;
    const done = (fn, arg) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (socket) socket.destroy();
      fn(arg);
    };
    try {
      socket = tls.connect(tlsOptions);
    } catch (err) {
      reject(err);
      return;
    }
    const timer = setTimeout(() => done(reject, new Error(`TLS handshake timed out after ${timeoutMs} ms`)), timeoutMs);
    socket.once("secureConnect", () => {
      const result = {
        protocol: socket.getProtocol(),
        cipher: socket.getCipher(),
        ephemeralKey: socket.getEphemeralKeyInfo(),
        peerCert: socket.getPeerCertificate(true),
      };
      done(resolve, result);
    });
    socket.on("error", (err) => done(reject, err));
    socket.once("close", () => done(reject, new Error("TLS connection closed before handshake completed")));
  });
}

/**
 * Explicitly probe whether a TLS 1.3 endpoint negotiates a given RFC 10024
 * post-quantum hybrid group (needed because Node/OpenSSL 3.5 returns `{}` from
 * `socket.getEphemeralKeyInfo()` for KEM/hybrid groups).
 */
async function probePqcGroup({ host, port, servername, timeoutMs, ca, rejectUnauthorized, group }) {
  try {
    const conn = await connectOnce(
      {
        host,
        port,
        ...(servername ? { servername } : {}),
        minVersion: "TLSv1.3",
        maxVersion: "TLSv1.3",
        ciphers: APPROVED_TLS13_CIPHERS,
        ecdhCurve: group,
        ca,
        rejectUnauthorized,
      },
      timeoutMs,
    );
    return conn.protocol === "TLSv1.3";
  } catch {
    return false;
  }
}

/**
 * Probe whether a TLS endpoint accepts a TLS 1.2-only handshake.
 * Resolves `true` on explicit TLS protocol/handshake rejection, `false` if
 * TLS 1.2 succeeded, or `null` if the probe was indeterminate (timeout/network).
 */
function probeTls12Rejected({ host, port, servername, timeoutMs, ca, rejectUnauthorized }) {
  return new Promise((resolve) => {
    let settled = false;
    let socket;
    const finish = (outcome) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (socket) socket.destroy();
      resolve(outcome);
    };
    try {
      socket = tls.connect({
        host,
        port,
        ...(servername ? { servername } : {}),
        minVersion: "TLSv1.2",
        maxVersion: "TLSv1.2",
        ca,
        rejectUnauthorized,
      });
    } catch {
      resolve(null);
      return;
    }
    const timer = setTimeout(() => finish(null), timeoutMs);
    socket.once("secureConnect", () => finish(false));
    socket.on("error", (err) => finish(isExplicitTls12Rejection(err) ? true : null));
    socket.once("close", () => finish(null));
  });
}

/**
 * Connect to a TLS endpoint and evaluate it against NSA PP-26-4956 / CNSA 2.0 /
 * RFC 10024 rules.
 *
 * @param {{
 *   host: string,
 *   port?: number,
 *   servername?: string,
 *   timeoutMs?: number,
 *   ca?: string | Buffer | Array<string | Buffer>,
 *   checkTls12Rejection?: boolean,
 *   requirePqc?: boolean,
 *   rejectUnauthorized?: boolean,
 * }} opts
 */
export async function auditTlsEndpoint(opts) {
  const host = opts.host;
  const port = opts.port ?? 443;
  // RFC 6066: literal IP addresses must not be sent as SNI unless explicitly requested.
  const servername = opts.servername !== undefined ? opts.servername : (net.isIP(host) ? undefined : host);
  const timeoutMs = opts.timeoutMs ?? 10_000;
  const rejectUnauthorized = opts.rejectUnauthorized ?? true;
  const requirePqc = opts.requirePqc ?? false;

  const baseTlsOpts = {
    host,
    port,
    ...(servername ? { servername } : {}),
    ca: opts.ca,
    rejectUnauthorized,
  };

  // Primary probe offers only TLS 1.3, 256-bit AEAD suites, and RFC 10024 PQC
  // groups (including CNSA 2.0 SecP384r1MLKEM1024) so endpoints with
  // AES-128-first server preference (Cloudflare Edge, Go/Caddy defaults) or
  // strict CNSA 2.0 group lists negotiate cleanly. If rejected with a TLS alert,
  // run a diagnostic fallback probe to report exact legacy protocol/cipher details.
  let conn;
  try {
    try {
      conn = await connectOnce(
        {
          ...baseTlsOpts,
          minVersion: "TLSv1.3",
          maxVersion: "TLSv1.3",
          ciphers: APPROVED_TLS13_CIPHERS,
          ecdhCurve: PRIMARY_ECDH_CURVES,
        },
        timeoutMs,
      );
    } catch (curveErr) {
      if (typeof curveErr?.message === "string" && /curve|group/i.test(curveErr.message)) {
        conn = await connectOnce(
          {
            ...baseTlsOpts,
            minVersion: "TLSv1.3",
            maxVersion: "TLSv1.3",
            ciphers: APPROVED_TLS13_CIPHERS,
          },
          timeoutMs,
        );
      } else {
        throw curveErr;
      }
    }
  } catch (primaryErr) {
    if (!isTlsHandshakeFallbackCandidate(primaryErr)) {
      throw primaryErr;
    }
    try {
      conn = await connectOnce(
        {
          ...baseTlsOpts,
          minVersion: "TLSv1.2",
          maxVersion: "TLSv1.3",
        },
        timeoutMs,
      );
    } catch {
      throw primaryErr;
    }
  }

  const protocol = classifyProtocol(conn.protocol);
  const cipher = classifyCipher(conn.cipher?.name);
  let keyExchange = classifyKeyExchange(conn.ephemeralKey);
  const pqcGroupsSupported = [];

  if (protocol.status === "ok" && cipher.status !== "fail") {
    for (const group of PROBED_PQC_GROUPS) {
      const supported = await probePqcGroup({
        host,
        port,
        servername,
        timeoutMs,
        ca: opts.ca,
        rejectUnauthorized,
        group,
      });
      if (supported) {
        pqcGroupsSupported.push(group);
      }
    }
    // Node 22 + OpenSSL 3.5 leaves socket.getEphemeralKeyInfo() empty for KEM
    // Keep `keyExchange` strictly tied to the primary handshake: do not
    // substitute an isolated PQC probe result into the primary group field.
  }

  const certificates = inspectCertificateChain(conn.peerCert);
  const findings = [];

  if (protocol.status !== "ok") {
    findings.push({ severity: "error", code: "PROTOCOL_NOT_TLS13", message: protocol.detail });
  }
  if (cipher.status === "fail") {
    findings.push({ severity: "error", code: "WEAK_CIPHER", message: cipher.detail });
  }
  if (keyExchange.status === "weak") {
    findings.push({ severity: "error", code: "WEAK_KEY_EXCHANGE", message: keyExchange.detail });
  } else if (keyExchange.status === "unknown" && pqcGroupsSupported.length > 0) {
    findings.push({
      severity: "warn",
      code: "PRIMARY_KX_UNREPORTED",
      message: `${keyExchange.detail}; isolated PQC probes succeeded for ${pqcGroupsSupported.join(", ")}`,
    });
  } else if (keyExchange.status !== "pqc") {
    findings.push({
      severity: requirePqc ? "error" : "warn",
      code: "NO_PQC_KEY_EXCHANGE",
      message: keyExchange.detail,
    });
  }

  if (certificates.length === 0) {
    findings.push({
      severity: "error",
      code: "NO_PEER_CERTIFICATE",
      message: "server presented no X.509 certificate",
    });
  }

  for (const [idx, cert] of certificates.entries()) {
    const role = idx === 0 ? "leaf" : `chain[${idx}]`;
    if (cert.expired) {
      findings.push({ severity: "error", code: "CERT_EXPIRED", message: `${role} certificate is expired (${cert.subject})` });
    } else if (cert.daysRemaining !== null && cert.daysRemaining < 14) {
      findings.push({ severity: "warn", code: "CERT_EXPIRING_SOON", message: `${role} certificate expires in ${cert.daysRemaining} day(s)` });
    }
    if (cert.status === "weak") {
      findings.push({ severity: "error", code: "WEAK_CERT_KEY", message: `${role} certificate uses weak key ${cert.keySummary}` });
    } else if (cert.status.startsWith("residual-")) {
      findings.push({
        severity: "warn",
        code: "RESIDUAL_CLASSICAL_CERT",
        message: `${role} certificate uses ${cert.keySummary} (below CNSA 1.0 P-384 / RSA-3072 baseline)`,
      });
    }
  }

  const tls12Checked = Boolean(opts.checkTls12Rejection);
  let tls12Rejected = null;
  if (tls12Checked) {
    tls12Rejected = await probeTls12Rejected({
      host,
      port,
      servername,
      timeoutMs,
      ca: opts.ca,
      rejectUnauthorized,
    });
    if (tls12Rejected === false) {
      findings.push({
        severity: "warn",
        code: "TLS_1_2_ACCEPTED",
        message: "server still accepts TLS 1.2 connections (NSA PP-26-4956 Action 2 recommends TLS 1.3 only where possible)",
      });
    } else if (tls12Rejected === null) {
      findings.push({
        severity: "warn",
        code: "TLS_1_2_PROBE_INDETERMINATE",
        message: "could not confirm TLS 1.2 rejection (probe timed out or failed without an explicit TLS alert)",
      });
    }
  }

  const authPostQuantum = certificates.length > 0 && certificates[0].status === "pqc";
  const passed = !findings.some((f) => f.severity === "error");
  return {
    target: `${sanitizeText(host)}:${port}`,
    passed,
    protocol,
    cipher,
    keyExchange,
    pqcGroupsSupported,
    authPostQuantum,
    tls12Checked,
    tls12Rejected,
    certificates,
    findings,
  };
}

/**
 * Format a compact single-line summary for deployment probe logs.
 * @param {Awaited<ReturnType<typeof auditTlsEndpoint>>} report
 */
export function formatSummary(report) {
  const leaf = report.certificates[0]?.keySummary ?? "none";
  const tls12Text =
    report.tls12Rejected === true
      ? " tls12=rejected"
      : report.tls12Rejected === false
        ? " tls12=accepted"
        : report.tls12Checked || report.findings.some((f) => f.code === "TLS_1_2_PROBE_INDETERMINATE")
          ? " tls12=indeterminate"
          : "";
  const warnings = report.findings.filter((f) => f.severity === "warn").map((f) => f.code);
  const warnText = warnings.length ? ` warnings=[${warnings.join(",")}]` : "";
  return `${report.target} tls=${report.protocol.protocol} cipher=${report.cipher.cipher} kx=${report.keyExchange.group} cert=${leaf}${tls12Text}${warnText}`;
}

/**
 * Parse a `<host[:port]>` or `[ipv6][:port]` target string.
 * @param {string | undefined} raw
 */
export function parseTarget(raw) {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.startsWith("-") || /\s/.test(trimmed)) return null;

  if (trimmed.startsWith("[")) {
    const end = trimmed.indexOf("]");
    if (end === -1) return null;
    const host = trimmed.slice(1, end);
    const rest = trimmed.slice(end + 1);
    if (!host) return null;
    if (rest === "") return { host, port: 443 };
    if (!rest.startsWith(":")) return null;
    const portStr = rest.slice(1);
    if (!/^\d+$/.test(portStr)) return null;
    const port = Number(portStr);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
    return { host, port };
  }

  if (net.isIP(trimmed) === 6) {
    return { host: trimmed, port: 443 };
  }

  const idx = trimmed.indexOf(":");
  if (idx !== -1) {
    if (trimmed.indexOf(":", idx + 1) !== -1) return null;
    const host = trimmed.slice(0, idx);
    const portStr = trimmed.slice(idx + 1);
    if (!host || !/^\d+$/.test(portStr)) return null;
    const port = Number(portStr);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
    return { host, port };
  }

  return { host: trimmed, port: 443 };
}

async function main() {
  const args = process.argv.slice(2);
  const flags = new Set();
  const positional = [];
  for (const arg of args) {
    if (arg.startsWith("-")) {
      if (!ALLOWED_FLAGS.has(arg)) {
        console.error(`unknown option: ${sanitizeText(arg)}`);
        console.error("usage: tls-audit.mjs <host[:port]> [--strict-pqc] [--check-tls12] [--json]");
        process.exit(2);
      }
      flags.add(arg);
    } else {
      positional.push(arg);
    }
  }
  const target = parseTarget(positional[0]);
  if (!target || positional.length !== 1) {
    console.error("usage: tls-audit.mjs <host[:port]> [--strict-pqc] [--check-tls12] [--json]");
    process.exit(2);
  }
  const report = await auditTlsEndpoint({
    host: target.host,
    port: target.port,
    requirePqc: flags.has("--strict-pqc"),
    checkTls12Rejection: flags.has("--check-tls12"),
  });
  if (flags.has("--json")) {
    console.log(JSON.stringify(report, null, 2));
  } else {
    console.log(formatSummary(report));
    for (const f of report.findings) {
      console.log(`  [${f.severity.toUpperCase()}] ${f.code}: ${f.message}`);
    }
  }
  if (!report.passed) process.exit(1);
}

if (process.argv[1] && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  main().catch((err) => {
    console.error(`tls-audit error: ${sanitizeText(err instanceof Error ? err.message : String(err))}`);
    process.exit(1);
  });
}

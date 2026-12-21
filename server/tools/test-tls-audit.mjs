// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Loopback tests for server/tools/tls-audit.mjs (no external network access).

import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import tls from "node:tls";
import { fileURLToPath } from "node:url";

import {
  auditTlsEndpoint,
  classifyCertificateDer,
  classifyCipher,
  classifyKeyExchange,
  classifyProtocol,
  extractSpkiOidHex,
  formatSummary,
  inspectCertificateChain,
  isExplicitTls12Rejection,
  parseTarget,
  sanitizeText,
} from "./tls-audit.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const GROUP_X25519_MLKEM768 = "X25519MLKEM768";
const GROUP_P384_MLKEM1024 = "SecP384r1MLKEM1024";

function makeSelfSignedCert(opensslArgs) {
  const dir = mkdtempSync(join(tmpdir(), "td-tls-audit-"));
  const keyPath = join(dir, "key.pem");
  const certPath = join(dir, "cert.pem");
  try {
    execFileSync(
      "openssl",
      [
        "req",
        "-x509",
        "-newkey",
        ...opensslArgs,
        "-keyout",
        keyPath,
        "-out",
        certPath,
        "-days",
        "30",
        "-nodes",
        "-subj",
        "/CN=localhost",
        "-addext",
        "subjectAltName=DNS:localhost,IP:127.0.0.1",
      ],
      { stdio: "pipe" },
    );
    return {
      key: readFileSync(keyPath),
      cert: readFileSync(certPath),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

async function withTlsServer(serverOptions, fn) {
  const server = tls.createServer(serverOptions, (socket) => {
    socket.end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    return await fn(port);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}

test("pure classifiers, sanitizer, and target parser enforce NSA PP-26-4956 / RFC 10024 rules", () => {
  assert.equal(classifyProtocol("TLSv1.3").status, "ok");
  assert.equal(classifyProtocol("TLSv1.2").status, "fail");
  assert.equal(classifyProtocol(null).status, "fail");

  assert.equal(classifyCipher("TLS_AES_256_GCM_SHA384").status, "cnsa2");
  assert.equal(classifyCipher("TLS_CHACHA20_POLY1305_SHA256").status, "ok");
  assert.equal(classifyCipher("TLS_AES_128_GCM_SHA256").status, "fail");
  assert.equal(classifyCipher("ECDHE-RSA-AES128-GCM-SHA256").status, "fail");

  assert.equal(classifyKeyExchange({ type: "KEM", name: "X25519MLKEM768" }).status, "pqc");
  assert.equal(classifyKeyExchange({ type: "KEM", name: "SecP384r1MLKEM1024" }).status, "pqc");
  assert.equal(classifyKeyExchange({ type: "KEM", name: "MLKEM1024" }).status, "pqc");
  assert.equal(classifyKeyExchange({ type: "KEM", name: "MLKEM768" }).status, "pqc");
  // Category-1 ML-KEM-512 is excluded from RFC 10024 and CNSA 2.0.
  assert.equal(classifyKeyExchange({ type: "KEM", name: "MLKEM512" }).status, "weak");
  assert.equal(classifyKeyExchange({ type: "ECDH", name: "P-384" }).status, "cnsa1");
  assert.equal(classifyKeyExchange({ type: "ECDH", name: "X25519" }).status, "classical");
  assert.equal(classifyKeyExchange({ type: "ECDH", name: "prime256v1" }).status, "weak");
  assert.equal(classifyKeyExchange({ type: "DH", size: 2048 }).status, "weak");
  assert.equal(classifyKeyExchange({ type: "DH", size: 3072 }).status, "cnsa1");
  assert.equal(classifyKeyExchange(null).status, "unknown");

  assert.deepEqual(inspectCertificateChain(null), []);
  assert.equal(sanitizeText("CN=evil\u001b[31m\u202e\n\tname"), "CN=evil [31m name");

  assert.deepEqual(parseTarget("relay.example.org"), { host: "relay.example.org", port: 443 });
  assert.deepEqual(parseTarget("relay.example.org:8443"), { host: "relay.example.org", port: 8443 });
  assert.deepEqual(parseTarget("[::1]:8443"), { host: "::1", port: 8443 });
  assert.deepEqual(parseTarget("[::1]"), { host: "::1", port: 443 });
  assert.equal(parseTarget("   "), null);
  assert.equal(parseTarget("[::1]garbage"), null);
  assert.equal(parseTarget("host:notaport"), null);
  assert.equal(parseTarget("host:0"), null);
  assert.equal(parseTarget("host:70000"), null);
  assert.equal(parseTarget("host:1:2"), null);
  assert.equal(parseTarget("--strict-pqc"), null);
});

test("hardened TLS 1.3 + AES-256-GCM-SHA384 + P-384 server passes and rejects TLS 1.2", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);
  const report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.3",
      maxVersion: "TLSv1.3",
      ciphers: "TLS_AES_256_GCM_SHA384",
      ecdhCurve: "P-384",
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
        checkTls12Rejection: true,
      }),
  );

  assert.equal(report.passed, true);
  assert.equal(report.protocol.protocol, "TLSv1.3");
  assert.equal(report.cipher.cipher, "TLS_AES_256_GCM_SHA384");
  assert.equal(report.cipher.status, "cnsa2");
  assert.equal(report.tls12Rejected, true);
  assert.equal(report.authPostQuantum, false);
  assert.equal(report.certificates[0].status, "cnsa1");
  assert.match(formatSummary(report), /tls=TLSv1\.3 cipher=TLS_AES_256_GCM_SHA384 .*tls12=rejected/);
  assert.equal(isExplicitTls12Rejection({ code: "ERR_SSL_TLSV1_ALERT_PROTOCOL_VERSION", message: "tlsv1 alert protocol version" }), true);
  assert.equal(isExplicitTls12Rejection({ code: "ERR_SSL_HANDSHAKE_FAILURE", message: "handshake failure" }), false);
  assert.equal(isExplicitTls12Rejection({ code: "ERR_SSL_TLSV1_ALERT_HANDSHAKE_FAILURE", message: "tlsv1 alert handshake failure" }), false);
  assert.equal(isExplicitTls12Rejection({ code: "ERR_SSL_NO_CIPHERS_AVAILABLE", message: "no ciphers available" }), false);
});

test("AES-128-first server preference (Cloudflare/Caddy-like) still negotiates AES-256-GCM-SHA384 cleanly", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);
  const report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.3",
      maxVersion: "TLSv1.3",
      honorCipherOrder: true,
      ciphers: "TLS_AES_128_GCM_SHA256:TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256",
      ecdhCurve: "X25519MLKEM768:P-384",
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
        requirePqc: true,
      }),
  );

  assert.equal(report.passed, true);
  assert.equal(report.cipher.cipher, "TLS_AES_256_GCM_SHA384");
  if (report.keyExchange.status === "pqc") {
    assert.equal(report.keyExchange.group, GROUP_X25519_MLKEM768);
  } else {
    assert.equal(report.keyExchange.status, "unknown");
    assert.ok(report.findings.some((f) => f.code === "PRIMARY_KX_UNREPORTED" && f.severity === "warn"));
  }
  assert.deepEqual(report.pqcGroupsSupported, [GROUP_X25519_MLKEM768]);
});

test("real RFC 10024 SecP384r1MLKEM1024 and X25519MLKEM768 servers pass under --strict-pqc", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);

  const mlkem1024Report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.3",
      maxVersion: "TLSv1.3",
      ciphers: "TLS_AES_256_GCM_SHA384",
      ecdhCurve: GROUP_P384_MLKEM1024,
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
        requirePqc: true,
        checkTls12Rejection: true,
      }),
  );

  assert.equal(mlkem1024Report.passed, true);
  if (mlkem1024Report.keyExchange.status === "pqc") {
    assert.equal(mlkem1024Report.keyExchange.group, GROUP_P384_MLKEM1024);
  } else {
    assert.equal(mlkem1024Report.keyExchange.status, "unknown");
    assert.ok(mlkem1024Report.findings.some((f) => f.code === "PRIMARY_KX_UNREPORTED" && f.severity === "warn"));
  }
  assert.deepEqual(mlkem1024Report.pqcGroupsSupported, [GROUP_P384_MLKEM1024]);
  assert.equal(mlkem1024Report.tls12Rejected, true);

  const mlkem768Report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.3",
      maxVersion: "TLSv1.3",
      ciphers: "TLS_AES_256_GCM_SHA384",
      ecdhCurve: GROUP_X25519_MLKEM768,
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
        requirePqc: true,
      }),
  );

  assert.equal(mlkem768Report.passed, true);
  if (mlkem768Report.keyExchange.status === "pqc") {
    assert.equal(mlkem768Report.keyExchange.group, GROUP_X25519_MLKEM768);
  } else {
    assert.equal(mlkem768Report.keyExchange.status, "unknown");
    assert.ok(mlkem768Report.findings.some((f) => f.code === "PRIMARY_KX_UNREPORTED" && f.severity === "warn"));
  }
  assert.deepEqual(mlkem768Report.pqcGroupsSupported, [GROUP_X25519_MLKEM768]);
});

test("server preferring weak P-256 over X25519MLKEM768 fails with WEAK_KEY_EXCHANGE", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);
  const report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.3",
      maxVersion: "TLSv1.3",
      ciphers: "TLS_AES_256_GCM_SHA384",
      ecdhCurve: `P-256:${GROUP_X25519_MLKEM768}`,
      honorCipherOrder: true,
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
        requirePqc: true,
      }),
  );

  assert.equal(report.passed, false);
  assert.equal(report.keyExchange.status, "weak");
  assert.ok(report.findings.some((f) => f.code === "WEAK_KEY_EXCHANGE" && f.severity === "error"));
});

test("TLS 1.2-only server fails audit with PROTOCOL_NOT_TLS13", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);
  const report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.2",
      maxVersion: "TLSv1.2",
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
      }),
  );

  assert.equal(report.passed, false);
  assert.ok(report.findings.some((f) => f.code === "PROTOCOL_NOT_TLS13" && f.severity === "error"));
});

test("TLS 1.3 server accepting TLS 1.2 reports TLS_1_2_ACCEPTED warning", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);
  const report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.2",
      maxVersion: "TLSv1.3",
      ciphers: "TLS_AES_256_GCM_SHA384:ECDHE-ECDSA-AES256-GCM-SHA384",
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
        checkTls12Rejection: true,
      }),
  );

  assert.equal(report.tls12Rejected, false);
  assert.ok(report.findings.some((f) => f.code === "TLS_1_2_ACCEPTED" && f.severity === "warn"));
  assert.match(formatSummary(report), /\btls12=accepted\b/);
});

test("TLS 1.2 probe timeout reports TLS_1_2_PROBE_INDETERMINATE instead of false pass", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);
  // Accept first 3 TLS handshakes (primary + 2 PQC probes), then blackhole the 4th (TLS 1.2 probe).
  let seen = 0;
  const openSockets = [];
  const server = net.createServer((raw) => {
    seen += 1;
    if (seen <= 3) {
      const tlsSock = new tls.TLSSocket(raw, {
        isServer: true,
        key,
        cert,
        minVersion: "TLSv1.3",
        maxVersion: "TLSv1.3",
        ciphers: "TLS_AES_256_GCM_SHA384",
        ecdhCurve: "P-384",
      });
      tlsSock.on("error", () => {});
      tlsSock.once("secure", () => tlsSock.end());
    } else {
      // Hold TCP open without replying so the TLS 1.2 probe times out.
      openSockets.push(raw);
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    const report = await auditTlsEndpoint({
      host: "127.0.0.1",
      port,
      servername: "localhost",
      ca: cert,
      timeoutMs: 250,
      checkTls12Rejection: true,
    });
    assert.equal(report.tls12Rejected, null);
    assert.ok(report.findings.some((f) => f.code === "TLS_1_2_PROBE_INDETERMINATE" && f.severity === "warn"));
    assert.match(formatSummary(report), /\btls12=indeterminate\b/);
  } finally {
    for (const s of openSockets) s.destroy();
    await new Promise((resolve) => server.close(resolve));
  }
});

test("TLS 1.3 server restricted to AES-128-GCM-SHA256 fails with WEAK_CIPHER", async () => {
  const { key, cert } = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:secp384r1"]);
  const report = await withTlsServer(
    {
      key,
      cert,
      minVersion: "TLSv1.3",
      maxVersion: "TLSv1.3",
      ciphers: "TLS_AES_128_GCM_SHA256",
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: cert,
      }),
  );

  assert.equal(report.passed, false);
  assert.ok(report.findings.some((f) => f.code === "WEAK_CIPHER" && f.severity === "error"));
});

test("P-256 and RSA-2048 certificates are flagged as residual classical keys while RSA-4096 is CNSA 1.0", async () => {
  const p256 = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:prime256v1"]);
  const p256Report = await withTlsServer(
    {
      key: p256.key,
      cert: p256.cert,
      minVersion: "TLSv1.3",
      maxVersion: "TLSv1.3",
      ciphers: "TLS_AES_256_GCM_SHA384",
      ecdhCurve: "P-384",
    },
    (port) =>
      auditTlsEndpoint({
        host: "127.0.0.1",
        port,
        servername: "localhost",
        ca: p256.cert,
        requirePqc: true,
      }),
  );

  // Classical P-384 KX under requirePqc=true fails closed.
  assert.equal(p256Report.passed, false);
  assert.ok(p256Report.findings.some((f) => f.code === "NO_PQC_KEY_EXCHANGE" && f.severity === "error"));
  assert.ok(p256Report.findings.some((f) => f.code === "RESIDUAL_CLASSICAL_CERT" && f.severity === "warn"));
  assert.equal(p256Report.certificates[0].status, "residual-p256");

  const rsa2k = makeSelfSignedCert(["rsa:2048"]);
  assert.equal(classifyCertificateDer(rsa2k.cert).status, "residual-rsa2k");

  const rsa4k = makeSelfSignedCert(["rsa:4096"]);
  assert.equal(classifyCertificateDer(rsa4k.cert).status, "cnsa1");
});

test("CLI rejects unknown flags with exit code 2", () => {
  const res = spawnSync(process.execPath, [join(here, "tls-audit.mjs"), "127.0.0.1:443", "--strict-pq"], {
    encoding: "utf8",
  });
  assert.equal(res.status, 2);
  assert.match(res.stderr, /unknown option/);
});

function derLength(n) {
  if (n < 0x80) return Buffer.from([n]);
  const octets = [];
  let v = n;
  while (v > 0) {
    octets.unshift(v & 0xff);
    v >>= 8;
  }
  return Buffer.from([0x80 | octets.length, ...octets]);
}

function derTlv(tag, body) {
  const content = Buffer.isBuffer(body) ? body : Buffer.concat(body);
  return Buffer.concat([Buffer.from([tag]), derLength(content.length), content]);
}

function buildSyntheticCertDer({ spkiDer, sigOidHex, version = 3, extraExtBytes = null }) {
  const oidTlv = (hex) => derTlv(0x06, Buffer.from(hex, "hex"));
  const sigAlg = derTlv(0x30, [oidTlv(sigOidHex)]);
  const name = derTlv(0x30, [
    derTlv(0x31, [derTlv(0x30, [oidTlv("550403"), derTlv(0x0c, Buffer.from("pq.example"))])]),
  ]);
  const validity = derTlv(0x30, [
    derTlv(0x17, Buffer.from("261201000000Z")),
    derTlv(0x17, Buffer.from("271201000000Z")),
  ]);
  const tbsFields = [];
  if (version === 3) {
    tbsFields.push(derTlv(0xa0, [derTlv(0x02, Buffer.from([2]))]));
  }
  tbsFields.push(
    derTlv(0x02, Buffer.from([1])),
    sigAlg,
    name,
    validity,
    name,
    spkiDer,
  );
  if (extraExtBytes) {
    // Private-use extension OID 1.3.6.1.4.1.55555.1 carrying arbitrary OCTET STRING bytes.
    const ext = derTlv(0x30, [oidTlv("2b0601040183b20301"), derTlv(0x04, extraExtBytes)]);
    tbsFields.push(derTlv(0xa3, [derTlv(0x30, [ext])]));
  }
  const tbs = derTlv(0x30, tbsFields);
  const sigBits = derTlv(0x03, Buffer.concat([Buffer.from([0]), Buffer.alloc(64, 0xaa)]));
  return derTlv(0x30, [tbs, sigAlg, sigBits]);
}

test("FIPS 204 ML-DSA and FIPS 205 SLH-DSA certificates classify as pqc even on Node 22", () => {
  const fixedNow = Date.parse("2026-12-15T00:00:00Z");
  const cases = [
    { oidHex: "608648016503040311", expected: "ML-DSA-44", bytes: 1312 },
    { oidHex: "608648016503040312", expected: "ML-DSA-65", bytes: 1952 },
    { oidHex: "608648016503040313", expected: "ML-DSA-87", bytes: 2592 },
    { oidHex: "608648016503040314", expected: "SLH-DSA-SHA2-128s", bytes: 32 },
    { oidHex: "60864801650304031f", expected: "SLH-DSA-SHAKE-256f", bytes: 64 },
  ];

  for (const { oidHex, expected, bytes } of cases) {
    const spki = derTlv(0x30, [
      derTlv(0x30, [derTlv(0x06, Buffer.from(oidHex, "hex"))]),
      derTlv(0x03, Buffer.concat([Buffer.from([0]), Buffer.alloc(bytes, 0x42)])),
    ]);
    const der = buildSyntheticCertDer({ spkiDer: spki, sigOidHex: oidHex, version: 3 });
    assert.equal(extractSpkiOidHex(der), oidHex);
    const info = classifyCertificateDer(der, fixedNow);
    assert.equal(info.status, "pqc");
    assert.equal(info.keySummary, expected);
    assert.equal(info.expired, false);
  }

  // X.509 v1 certificate (without optional [0] Version wrapper) is parsed cleanly.
  const v1Oid = "608648016503040312";
  const v1Spki = derTlv(0x30, [
    derTlv(0x30, [derTlv(0x06, Buffer.from(v1Oid, "hex"))]),
    derTlv(0x03, Buffer.concat([Buffer.from([0]), Buffer.alloc(1952, 0x24)])),
  ]);
  const v1Der = buildSyntheticCertDer({ spkiDer: v1Spki, sigOidHex: v1Oid, version: 1 });
  assert.equal(extractSpkiOidHex(v1Der), v1Oid);
  assert.equal(classifyCertificateDer(v1Der, fixedNow).status, "pqc");
});

test("spoofed ML-DSA OID outside SubjectPublicKeyInfo cannot bypass classical cert classification", async () => {
  const { X509Certificate } = await import("node:crypto");
  const p256 = makeSelfSignedCert(["ec", "-pkeyopt", "ec_paramgen_curve:prime256v1"]);
  const p256SpkiDer = new X509Certificate(p256.cert).publicKey.export({ format: "der", type: "spki" });
  const mldsa87OidHex = "608648016503040313";
  const rawOidTlv = derTlv(0x06, Buffer.from(mldsa87OidHex, "hex"));

  // Embed ML-DSA-87 OID in both signatureAlgorithm AND a v3 extension while keeping a P-256 SPKI.
  const spoofedDer = buildSyntheticCertDer({
    spkiDer: p256SpkiDer,
    sigOidHex: mldsa87OidHex,
    extraExtBytes: rawOidTlv,
  });

  // Strict TLV traversal must return id-ecPublicKey (1.2.840.10045.2.1), never ML-DSA-87.
  assert.equal(extractSpkiOidHex(spoofedDer), "2a8648ce3d0201");
  const classified = classifyCertificateDer(spoofedDer, Date.parse("2026-12-15T00:00:00Z"));
  assert.equal(classified.status, "residual-p256");

  // Malformed, truncated, trailing-garbage, and non-minimal DER inputs fail closed to null.
  assert.equal(extractSpkiOidHex(Buffer.alloc(0)), null);
  assert.equal(extractSpkiOidHex(spoofedDer.subarray(0, 20)), null);
  assert.equal(extractSpkiOidHex(Buffer.concat([spoofedDer, Buffer.from([0x00])])), null);
  assert.equal(extractSpkiOidHex(Buffer.from([0x30, 0x81, 0x05, 0x02, 0x01, 0x01, 0x00, 0x00])), null);
  assert.equal(extractSpkiOidHex(Buffer.from([0x30, 0x80, 0x00, 0x00])), null);
});

test("ERR_SSL_NO_PROTOCOLS_AVAILABLE is treated as indeterminate instead of TLS 1.2 rejection", () => {
  assert.equal(
    isExplicitTls12Rejection({ code: "ERR_SSL_NO_PROTOCOLS_AVAILABLE", message: "no protocols available" }),
    false,
  );
  assert.equal(isExplicitTls12Rejection({ code: "ERR_SSL_TLSV1_ALERT_PROTOCOL_VERSION", message: "" }), true);
});

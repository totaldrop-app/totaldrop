// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Unit tests for tools/check-crypto-inventory.mjs.

import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  checkAll,
  loadCargoMetadata,
  loadCoreSources,
  maskRustLiterals,
  stripRustComments,
  stripTestModule,
} from "./check-crypto-inventory.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const cachedMetadata = loadCargoMetadata(root);

function realInputs() {
  return {
    inventory: JSON.parse(readFileSync(join(root, "docs/crypto-inventory.json"), "utf8")),
    metadata: structuredClone(cachedMetadata),
    tlsRs: readFileSync(join(root, "crates/totaldrop-core/src/tls.rs"), "utf8"),
    coreSources: loadCoreSources(root),
    caddyfile: readFileSync(join(root, "server/totaldrop-relay/deploy/Caddyfile"), "utf8"),
  };
}

test("repository passes cryptographic inventory and TLS policy checks", () => {
  assert.deepEqual(checkAll(realInputs()), []);
});

test("catches direct or transitive rustls tls12, default-features re-enable, missing zeroize, and forbidden crates", () => {
  // 1. Transitive/resolved rustls tls12 feature
  const withResolvedTls12 = realInputs();
  const rustlsPkg = withResolvedTls12.metadata.packages.find((p) => p.name === "rustls");
  const rustlsNode = withResolvedTls12.metadata.resolve.nodes.find((n) => n.id === rustlsPkg.id);
  rustlsNode.features.push("tls12");
  assert.ok(checkAll(withResolvedTls12).some((e) => e.includes('forbidden "tls12"')));

  // 2. Direct rustls dependency omitting default-features = false
  const withDefaultFeatures = realInputs();
  const corePkg = withDefaultFeatures.metadata.packages.find((p) => p.name === "totaldrop-core");
  const rustlsDep = corePkg.dependencies.find((d) => d.name === "rustls");
  rustlsDep.uses_default_features = true;
  assert.ok(checkAll(withDefaultFeatures).some((e) => e.includes("default-features = false")));

  // 3. Dropped zeroize feature on ml-kem and ml-dsa in resolved graph
  const withoutZeroize = realInputs();
  const mlKemPkg = withoutZeroize.metadata.packages.find((p) => p.name === "ml-kem");
  const mlKemNode = withoutZeroize.metadata.resolve.nodes.find((n) => n.id === mlKemPkg.id);
  mlKemNode.features = mlKemNode.features.filter((f) => f !== "zeroize");
  assert.ok(checkAll(withoutZeroize).some((e) => e.includes("ml-kem@") && e.includes('"zeroize"')));

  const withoutMlDsaZeroize = realInputs();
  const mlDsaPkg = withoutMlDsaZeroize.metadata.packages.find((p) => p.name === "ml-dsa");
  const mlDsaNode = withoutMlDsaZeroize.metadata.resolve.nodes.find((n) => n.id === mlDsaPkg.id);
  mlDsaNode.features = mlDsaNode.features.filter((f) => f !== "zeroize");
  assert.ok(checkAll(withoutMlDsaZeroize).some((e) => e.includes("ml-dsa@") && e.includes('"zeroize"')));

  // 4. Forbidden legacy crypto crate in any workspace member
  const withWeakCrate = realInputs();
  const cryptoPkg = withWeakCrate.metadata.packages.find((p) => p.name === "totaldrop-crypto");
  cryptoPkg.dependencies.push({ name: "sha1", kind: null, features: [], uses_default_features: true });
  assert.ok(checkAll(withWeakCrate).some((e) => e.includes("forbidden legacy crypto crate")));
});

test("catches tls.rs regressions, comment-injected #[cfg(test)] tricks, and builder bypasses in any core module", () => {
  // 1. SECP256R1 or DEFAULT_KX_GROUPS in tls.rs
  const withP256 = realInputs();
  withP256.tlsRs = withP256.tlsRs.replace("SECP384R1,", "SECP256R1,");
  assert.ok(checkAll(withP256).some((e) => e.includes("SECP256R1")));

  // 2. Missing APPROVED_TLS13_CIPHER_SUITES must fail (cannot pass vacuously)
  const missingApproved = realInputs();
  missingApproved.tlsRs = missingApproved.tlsRs.replace(/APPROVED_TLS13_CIPHER_SUITES/g, "OTHER_SUITES");
  assert.ok(checkAll(missingApproved).some((e) => e.includes("missing APPROVED_TLS13_CIPHER_SUITES")));

  // 3. Comment containing #[cfg(test)] must NOT blind the guard
  const commentTrick = realInputs();
  commentTrick.coreSources.push({
    path: "crates/totaldrop-core/src/new_tls_caller.rs",
    src: "// #[cfg(test)]\nfn sneaky() { let _ = rustls::ClientConfig::builder(); }\n",
  });
  assert.ok(checkAll(commentTrick).some((e) => e.includes("ClientConfig::builder_with_provider")));

  // 4. Production code placed AFTER a #[cfg(test)] module is still scanned
  const afterTestTrick = realInputs();
  afterTestTrick.coreSources.push({
    path: "crates/totaldrop-core/src/after_test.rs",
    src: "#[cfg(test)]\nmod tests { fn ok() { default_provider(); } }\nfn prod_after() { default_provider(); }\n",
  });
  assert.ok(checkAll(afterTestTrick).some((e) => e.includes("default_provider()")));

  // 5. ServerConfig::builder() bypass in any core module
  const serverBuilder = realInputs();
  serverBuilder.coreSources.push({
    path: "crates/totaldrop-core/src/relay.rs",
    src: "fn s() { let _ = rustls::ServerConfig::builder(); }",
  });
  assert.ok(checkAll(serverBuilder).some((e) => e.includes("ServerConfig::builder_with_provider")));

  // 6. Diagnostic string literals must NOT trigger false-positive provider errors
  const withStrings = realInputs();
  withStrings.coreSources.push({
    path: "crates/totaldrop-core/src/doc_msg.rs",
    src: 'pub const MSG: &str = "never call ClientConfig::builder(), ServerConfig::builder(), or default_provider()";\n',
  });
  assert.deepEqual(checkAll(withStrings), []);
  assert.ok(!maskRustLiterals('let s = r#"ClientConfig::builder()"#;').includes("ClientConfig"));

  // 7. Commented-out Caddyfile directives must NOT pass
  const commentedCaddy = realInputs();
  commentedCaddy.caddyfile = "RELAY_HOST {\n\t# protocols tls1.3\n\t# key_type p384\n\treverse_proxy 127.0.0.1:4100\n}\n";
  const caddyErrors = checkAll(commentedCaddy);
  assert.ok(caddyErrors.some((e) => e.includes("protocols tls1.3")));
  assert.ok(caddyErrors.some((e) => e.includes("key_type p384")));

  // 8. Directives placed in a sibling site block must NOT satisfy RELAY_HOST
  const otherSiteCaddy = realInputs();
  otherSiteCaddy.caddyfile =
    "OTHER_HOST {\n\ttls {\n\t\tprotocols tls1.3\n\t\tkey_type p384\n\t}\n}\nRELAY_HOST {\n\treverse_proxy 127.0.0.1:4100\n}\n";
  const otherSiteErrors = checkAll(otherSiteCaddy);
  assert.ok(otherSiteErrors.some((e) => e.includes("protocols tls1.3")));
  assert.ok(otherSiteErrors.some((e) => e.includes("key_type p384")));

  // 9. TLS13_AES_128_GCM_SHA256 outside quic_provider push / quic_initial_suite / from_connection must fail
  const wsAes128 = realInputs();
  wsAes128.tlsRs = wsAes128.tlsRs.replace(
    "pub fn websocket_provider(policy: TlsPolicy) -> Arc<CryptoProvider> {",
    "pub fn websocket_provider(policy: TlsPolicy) -> Arc<CryptoProvider> {\n    let _ = rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256;",
  );
  assert.ok(checkAll(wsAes128).some((e) => e.includes("TLS13_AES_128_GCM_SHA256 is permitted only")));

  const insertAes128 = realInputs();
  insertAes128.tlsRs = insertAes128.tlsRs.replace(
    ".push(rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256);",
    ".insert(0, rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256);",
  );
  assert.ok(checkAll(insertAes128).some((e) => e.includes("may only append TLS13_AES_128_GCM_SHA256")));

  const otherCoreAes128 = realInputs();
  otherCoreAes128.coreSources.push({
    path: "crates/totaldrop-core/src/other_tls.rs",
    src: "fn bad() { let _ = rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256; }\n",
  });
  assert.ok(checkAll(otherCoreAes128).some((e) => e.includes("other_tls.rs") && e.includes("TLS13_AES_128_GCM_SHA256")));
});

test("loadCoreSources walks nested modules while excluding only top-level tls.rs", () => {
  const tmp = mkdtempSync(join(tmpdir(), "td-core-src-"));
  try {
    const srcDir = join(tmp, "crates/totaldrop-core/src");
    mkdirSync(join(srcDir, "sub"), { recursive: true });
    writeFileSync(join(srcDir, "tls.rs"), "fn skip_me() {}\n");
    writeFileSync(join(srcDir, "sub/tls.rs"), "fn scan_me() { default_provider(); }\n");
    writeFileSync(join(srcDir, "sub/mod.rs"), "fn nested() { rustls::ClientConfig::builder(); }\n");
    const found = loadCoreSources(tmp);
    assert.deepEqual(
      found.map((f) => f.path),
      ["crates/totaldrop-core/src/sub/mod.rs", "crates/totaldrop-core/src/sub/tls.rs"],
    );
    const nestedCheck = realInputs();
    nestedCheck.coreSources = found;
    const errs = checkAll(nestedCheck);
    assert.ok(errs.some((e) => e.includes("sub/mod.rs") && e.includes("ClientConfig::builder_with_provider")));
    assert.ok(errs.some((e) => e.includes("sub/tls.rs") && e.includes("default_provider()")));
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test("catches missing inventory crate, unknown direct deps, malformed system algorithms, and incomplete POA&M entries", () => {
  const missingCrate = realInputs();
  missingCrate.inventory.crates = missingCrate.inventory.crates.filter((c) => c.name !== "ml-kem");
  assert.ok(checkAll(missingCrate).some((e) => e.includes('totaldrop-crypto: direct dependency "ml-kem"')));

  const unknownCryptoDep = realInputs();
  const cryptoPkg = unknownCryptoDep.metadata.packages.find((p) => p.name === "totaldrop-crypto");
  cryptoPkg.dependencies.push({ name: "hkdf", kind: null, features: [], uses_default_features: true });
  assert.ok(checkAll(unknownCryptoDep).some((e) => e.includes('totaldrop-crypto: direct dependency "hkdf"')));

  const unknownCoreDep = realInputs();
  const corePkg = unknownCoreDep.metadata.packages.find((p) => p.name === "totaldrop-core");
  corePkg.dependencies.push({ name: "aes-gcm", kind: null, features: [], uses_default_features: true });
  assert.ok(checkAll(unknownCoreDep).some((e) => e.includes('totaldrop-core: direct dependency "aes-gcm"')));

  const missingAlgorithms = realInputs();
  delete missingAlgorithms.inventory.systems[0].algorithms;
  assert.ok(checkAll(missingAlgorithms).some((e) => e.includes("algorithms")));

  const badAlgorithmArray = realInputs();
  badAlgorithmArray.inventory.systems[0].algorithms.hash_kdf = "HKDF";
  assert.ok(checkAll(badAlgorithmArray).some((e) => e.includes("algorithms.hash_kdf")));

  const badPoam = realInputs();
  badPoam.inventory.poam = [{ id: "POAM-BAD" }];
  assert.ok(checkAll(badPoam).some((e) => e.includes("incomplete POA&M entry")));
});

test("stripRustComments and stripTestModule handle lifetimes, nested block comments, and raw strings", () => {
  assert.equal(
    stripRustComments("fn f<'a>(s: &'a str) -> &'a str { /* outer /* inner */ */ let x = r#\"// not comment\"#; s }")
      .includes('r#"// not comment"#'),
    true,
  );
  const stripped = stripTestModule(
    "// #[cfg(test)]\nfn real() {}\n#[cfg(test)]\n#[allow(clippy::unwrap_used)]\nmod tests { fn t() { default_provider(); } }\nfn real2() {}\n",
  );
  assert.ok(stripped.includes("fn real()"));
  assert.ok(stripped.includes("fn real2()"));
  assert.ok(!stripped.includes("default_provider"));
});

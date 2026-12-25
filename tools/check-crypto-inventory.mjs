// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node tools/check-crypto-inventory.mjs
//
// Enforces TotalDrop's NSA PP-26-4956 / CNSA 2.0 cryptographic inventory and
// TLS 1.3 hardening invariants:
//   1. docs/crypto-inventory.json is valid and complete (no missing fields or
//      duplicate IDs across crates, systems, and POA&M entries).
//   2. Resolved Cargo workspace metadata (`cargo metadata --format-version 1`)
//      accounts for every cryptographic / TLS crate in totaldrop-crypto and
//      totaldrop-core, forbids deprecated weak-crypto crates across the whole
//      workspace, keeps `zeroize` resolved on `chacha20poly1305` and `ml-kem`,
//      and proves `rustls` never enables `tls12` directly or transitively.
//   3. Production code in crates/totaldrop-core/src/tls.rs defines a non-empty
//      APPROVED_TLS13_CIPHER_SUITES with TLS13_AES_256_GCM_SHA384, excludes
//      TLS13_AES_128_GCM_SHA256 / SECP256R1 / ALL_KX_GROUPS / DEFAULT_KX_GROUPS,
//      and explicitly overwrites both cipher_suites and kx_groups in build_provider.
//   4. No other file in crates/totaldrop-core/src/ bypasses crate::tls with
//      default_provider, ClientConfig::builder(, or ServerConfig::builder(.
//   5. server/totaldrop-relay/deploy/Caddyfile enforces `protocols tls1.3` and
//      `key_type p384`.

import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// Every direct non-dev dependency of `totaldrop-crypto` must appear in
// `docs/crypto-inventory.json`. Direct non-dev dependencies of `totaldrop-core`
// must either appear in `docs/crypto-inventory.json` or be listed explicitly
// below as non-cryptographic (`quinn` and `tokio-tungstenite` consume
// `crate::tls` providers/configs).
const NON_CRYPTO_CORE_DEPS = new Set([
  "fs4",
  "futures-util",
  "igd-next",
  "quinn",
  "socket2",
  "tokio",
  "tokio-tungstenite",
  "totaldrop-crypto",
  "totaldrop-proto",
]);

const SYSTEM_ALGORITHM_KEYS = [
  "key_establishment",
  "signatures",
  "symmetric",
  "hash_kdf",
];

const FORBIDDEN_CRATES = new Set([
  "md5",
  "md-5",
  "sha1",
  "sha-1",
  "des",
  "rc4",
  "aes-gcm-siv-legacy",
]);

const CHAR_LITERAL_RE = /'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^'\\\r\n])'/y;
const CFG_TEST_ATTR_RE = /#\[\s*cfg\s*\(\s*test\s*\)\s*\]/y;

/**
 * Advance past a Rust string, raw string, or character literal starting at `i`.
 * Returns the new index after the literal, or `-1` if `src[i]` is not a literal.
 * @param {string} src
 * @param {number} i
 */
function skipRustLiteral(src, i) {
  const ch = src[i];
  const prev = i > 0 ? src[i - 1] : "";
  const atWordStart = !/[A-Za-z0-9_]/.test(prev);

  // Raw string literal: r"...", r#"..."#, br#"..."#, cr#"..."#
  if (atWordStart && (ch === "r" || ((ch === "b" || ch === "c") && src[i + 1] === "r"))) {
    let j = ch === "r" ? i + 1 : i + 2;
    let hashes = 0;
    while (src[j] === "#") {
      hashes += 1;
      j += 1;
    }
    if (src[j] === '"') {
      j += 1;
      const close = '"' + "#".repeat(hashes);
      const end = src.indexOf(close, j);
      return end === -1 ? src.length : end + close.length;
    }
  }

  // Standard string or byte/c string literal.
  if (ch === '"') {
    let j = i + 1;
    while (j < src.length) {
      if (src[j] === "\\") {
        j += 2;
        continue;
      }
      if (src[j] === '"') return j + 1;
      j += 1;
    }
    return src.length;
  }

  // Character / byte literal (distinct from Rust lifetimes like `'a`).
  if (ch === "'") {
    CHAR_LITERAL_RE.lastIndex = i;
    const m = CHAR_LITERAL_RE.exec(src);
    if (m) return i + m[0].length;
  }

  return -1;
}

/**
 * Strip `//` line comments and nested `/* ... * /` block comments from Rust
 * source while preserving string/char literals and line structure.
 * @param {string} src
 */
export function stripRustComments(src) {
  let out = "";
  let i = 0;
  while (i < src.length) {
    const litEnd = skipRustLiteral(src, i);
    if (litEnd !== -1) {
      out += src.slice(i, litEnd);
      i = litEnd;
      continue;
    }
    if (src[i] === "/" && src[i + 1] === "/") {
      i += 2;
      while (i < src.length && src[i] !== "\n") i += 1;
      continue;
    }
    if (src[i] === "/" && src[i + 1] === "*") {
      let depth = 1;
      i += 2;
      while (i < src.length && depth > 0) {
        if (src[i] === "/" && src[i + 1] === "*") {
          depth += 1;
          i += 2;
        } else if (src[i] === "*" && src[i + 1] === "/") {
          depth -= 1;
          i += 2;
        } else {
          if (src[i] === "\n") out += "\n";
          i += 1;
        }
      }
      out += " ";
      continue;
    }
    out += src[i];
    i += 1;
  }
  return out;
}

/**
 * Strip comments first, then remove every `#[cfg(test)]` item (balanced brace
 * block or semicolon-terminated item) so comments can never forge a test-only
 * boundary and production code placed after a test module is still scanned.
 * @param {string} src
 */
export function stripTestModule(src) {
  const code = stripRustComments(src);
  let out = "";
  let i = 0;

  while (i < code.length) {
    const litEnd = skipRustLiteral(code, i);
    if (litEnd !== -1) {
      out += code.slice(i, litEnd);
      i = litEnd;
      continue;
    }

    if (code[i] === "#") {
      CFG_TEST_ATTR_RE.lastIndex = i;
      const match = CFG_TEST_ATTR_RE.exec(code);
      if (match) {
        let j = i + match[0].length;
        // Skip whitespace and any additional stacked attributes on the same item.
        while (j < code.length) {
          while (j < code.length && /\s/.test(code[j])) j += 1;
          if (code[j] === "#" && code[j + 1] === "[") {
            let bDepth = 1;
            j += 2;
            while (j < code.length && bDepth > 0) {
              const le = skipRustLiteral(code, j);
              if (le !== -1) {
                j = le;
                continue;
              }
              if (code[j] === "[") bDepth += 1;
              else if (code[j] === "]") bDepth -= 1;
              j += 1;
            }
            continue;
          }
          break;
        }

        // Advance to the attached item's `{ ... }` body or terminating `;`.
        let parenDepth = 0;
        let bracketDepth = 0;
        while (j < code.length) {
          const le = skipRustLiteral(code, j);
          if (le !== -1) {
            j = le;
            continue;
          }
          const c = code[j];
          if (c === "(") parenDepth += 1;
          else if (c === ")" && parenDepth > 0) parenDepth -= 1;
          else if (c === "[") bracketDepth += 1;
          else if (c === "]" && bracketDepth > 0) bracketDepth -= 1;
          else if (parenDepth === 0 && bracketDepth === 0) {
            if (c === ";") {
              j += 1;
              break;
            }
            if (c === "{") {
              let braceDepth = 1;
              j += 1;
              while (j < code.length && braceDepth > 0) {
                const innerLit = skipRustLiteral(code, j);
                if (innerLit !== -1) {
                  j = innerLit;
                  continue;
                }
                if (code[j] === "{") braceDepth += 1;
                else if (code[j] === "}") braceDepth -= 1;
                j += 1;
              }
              break;
            }
          }
          j += 1;
        }
        out += " ";
        i = j;
        continue;
      }
    }

    out += code[i];
    i += 1;
  }

  return out;
}

/**
 * Load full resolved Cargo metadata (`--locked`, preferring `--offline` when
 * local caches are populated and falling back to online metadata fetch in CI).
 * @param {string} root
 */
export function loadCargoMetadata(root) {
  const attempts = [
    ["metadata", "--format-version", "1", "--locked", "--offline"],
    ["metadata", "--format-version", "1", "--locked"],
  ];
  let lastErr;
  for (const args of attempts) {
    try {
      const stdout = execFileSync("cargo", args, {
        cwd: root,
        encoding: "utf8",
        maxBuffer: 64 * 1024 * 1024,
        stdio: ["ignore", "pipe", "pipe"],
      });
      return JSON.parse(stdout);
    } catch (err) {
      lastErr = err;
    }
  }
  throw lastErr;
}

/**
 * Replace Rust string, raw-string, byte/c-string, and character literals with
 * spaces (preserving newlines) so policy regexes never match literal text.
 * @param {string} src
 */
export function maskRustLiterals(src) {
  let out = "";
  let i = 0;
  while (i < src.length) {
    const litEnd = skipRustLiteral(src, i);
    if (litEnd !== -1) {
      out += src.slice(i, litEnd).replace(/[^\n]/g, " ");
      i = litEnd;
      continue;
    }
    out += src[i];
    i += 1;
  }
  return out;
}

/**
 * Extract the inner body of the first balanced `{ ... }` block matching `headerRe`.
 * @param {string} src
 * @param {RegExp} headerRe
 */
function extractBracedBlock(src, headerRe) {
  const m = headerRe.exec(src);
  if (!m) return null;
  let i = m.index + m[0].length - 1;
  if (src[i] !== "{") return null;
  let depth = 0;
  const start = i + 1;
  while (i < src.length) {
    if (src[i] === "{") depth += 1;
    else if (src[i] === "}") {
      depth -= 1;
      if (depth === 0) return src.slice(start, i);
    }
    i += 1;
  }
  return null;
}

/**
 * Collect all `.rs` source files under `crates/totaldrop-core/src/` (including
 * nested modules), excluding only the top-level `tls.rs`.
 * @param {string} root
 */
export function loadCoreSources(root) {
  const baseDir = join(root, "crates/totaldrop-core/src");
  const out = [];
  const walk = (dir, relPrefix) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const rel = relPrefix ? `${relPrefix}/${entry.name}` : entry.name;
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full, rel);
      } else if (entry.isFile() && entry.name.endsWith(".rs") && rel !== "tls.rs") {
        out.push({
          path: `crates/totaldrop-core/src/${rel}`,
          src: readFileSync(full, "utf8"),
        });
      }
    }
  };
  walk(baseDir, "");
  out.sort((a, b) => a.path.localeCompare(b.path));
  return out;
}

/**
 * Validate inventory JSON structure, resolved Cargo workspace metadata, Rust
 * TLS policy invariants, and self-hosted Caddyfile hardening.
 * Returns an array of human-readable error strings (empty when passing).
 * @param {{
 *   inventory: any,
 *   metadata: any,
 *   tlsRs: string,
 *   coreSources: Array<{ path: string, src: string }>,
 *   caddyfile: string,
 * }} inputs
 */
export function checkAll(inputs) {
  const errors = [];
  const inv = inputs.inventory;

  if (!inv || typeof inv !== "object") {
    return ["docs/crypto-inventory.json: root must be a JSON object"];
  }
  if (!Array.isArray(inv.crates) || inv.crates.length === 0) {
    errors.push("docs/crypto-inventory.json: `crates` must be a non-empty array");
  }
  if (!Array.isArray(inv.systems) || inv.systems.length === 0) {
    errors.push("docs/crypto-inventory.json: `systems` must be a non-empty array");
  }
  if (!Array.isArray(inv.poam) || inv.poam.length === 0) {
    errors.push("docs/crypto-inventory.json: `poam` must be a non-empty array");
  }
  if (errors.length) return errors;

  const invCrates = new Set();
  for (const c of inv.crates) {
    if (!c.name || !c.manifest || !c.role || !c.owner || !Array.isArray(c.algorithms) || c.algorithms.length === 0) {
      errors.push(`docs/crypto-inventory.json: incomplete crate entry "${c?.name ?? "(missing)"}"`);
      continue;
    }
    if (invCrates.has(c.name)) {
      errors.push(`docs/crypto-inventory.json: duplicate crate entry "${c.name}"`);
    }
    invCrates.add(c.name);
  }

  const sysIds = new Set();
  for (const s of inv.systems) {
    if (
      !s.id ||
      !s.name ||
      typeof s.internet_facing !== "boolean" ||
      typeof s.long_term_confidentiality !== "boolean" ||
      typeof s.mission_critical !== "boolean" ||
      !s.owner ||
      !s.location ||
      !s.cnsa_status ||
      !s.remediation_status
    ) {
      errors.push(`docs/crypto-inventory.json: incomplete system entry "${s?.id ?? "(missing)"}"`);
      continue;
    }
    if (sysIds.has(s.id)) {
      errors.push(`docs/crypto-inventory.json: duplicate system id "${s.id}"`);
    }
    if (!s.algorithms || typeof s.algorithms !== "object" || Array.isArray(s.algorithms)) {
      errors.push(`docs/crypto-inventory.json: system entry "${s.id}" missing algorithms object`);
    } else {
      for (const key of SYSTEM_ALGORITHM_KEYS) {
        const vals = s.algorithms[key];
        if (!Array.isArray(vals) || vals.some((v) => typeof v !== "string" || v.trim().length === 0)) {
          errors.push(
            `docs/crypto-inventory.json: system entry "${s.id}" algorithms.${key} must be an array of non-empty strings`,
          );
        }
      }
    }
    sysIds.add(s.id);
  }

  const poamIds = new Set();
  for (const p of inv.poam) {
    if (
      !p.id ||
      !p.component ||
      !p.affected_algorithm ||
      !p.mission_criticality ||
      !p.owner ||
      !p.status ||
      !p.mitigation ||
      !p.target_milestone
    ) {
      errors.push(`docs/crypto-inventory.json: incomplete POA&M entry "${p?.id ?? "(missing)"}"`);
      continue;
    }
    if (poamIds.has(p.id)) {
      errors.push(`docs/crypto-inventory.json: duplicate POA&M id "${p.id}"`);
    }
    poamIds.add(p.id);
  }

  // Validate Cargo workspace manifests and full resolved feature graph.
  const meta = inputs.metadata;
  if (!meta || !Array.isArray(meta.packages) || !Array.isArray(meta.workspace_members) || !Array.isArray(meta.resolve?.nodes)) {
    errors.push("cargo metadata: missing packages, workspace_members, or resolve.nodes");
  } else {
    const pkgById = new Map(meta.packages.map((p) => [p.id, p]));
    const wsIds = new Set(meta.workspace_members);

    for (const id of wsIds) {
      const pkg = pkgById.get(id);
      if (!pkg) continue;
      for (const dep of pkg.dependencies ?? []) {
        if (dep.kind === "dev") continue;
        if (FORBIDDEN_CRATES.has(dep.name)) {
          errors.push(`${pkg.name}: forbidden legacy crypto crate "${dep.name}"`);
        }
        if (pkg.name === "totaldrop-crypto" && !invCrates.has(dep.name)) {
          errors.push(
            `${pkg.name}: direct dependency "${dep.name}" must be inventoried in docs/crypto-inventory.json`,
          );
        } else if (
          pkg.name === "totaldrop-core" &&
          !invCrates.has(dep.name) &&
          !NON_CRYPTO_CORE_DEPS.has(dep.name)
        ) {
          errors.push(
            `${pkg.name}: direct dependency "${dep.name}" must be inventoried in docs/crypto-inventory.json or explicitly allowlisted as non-cryptographic`,
          );
        }
        if (dep.name === "rustls") {
          if (dep.uses_default_features !== false) {
            errors.push(`${pkg.name}: rustls must set default-features = false so default features do not re-enable tls12`);
          }
          if ((dep.features ?? []).includes("tls12")) {
            errors.push(`${pkg.name}: rustls must not enable the "tls12" feature`);
          }
        }
      }
    }

    let sawRustls = false;
    let sawChaCha = false;
    let sawMlKem = false;
    let sawMlDsa = false;
    for (const node of meta.resolve.nodes) {
      const pkg = pkgById.get(node.id);
      if (!pkg) continue;
      const features = node.features ?? [];
      if (pkg.name === "rustls") {
        sawRustls = true;
        if (features.includes("tls12")) {
          errors.push(`resolved workspace graph: rustls@${pkg.version} enables forbidden "tls12" feature`);
        }
      }
      if (pkg.name === "chacha20poly1305") {
        sawChaCha = true;
        if (!features.includes("zeroize")) {
          errors.push(`resolved workspace graph: chacha20poly1305@${pkg.version} must resolve the "zeroize" feature`);
        }
      }
      if (pkg.name === "ml-kem") {
        sawMlKem = true;
        if (!features.includes("zeroize")) {
          errors.push(`resolved workspace graph: ml-kem@${pkg.version} must resolve the "zeroize" feature`);
        }
      }
      if (pkg.name === "ml-dsa") {
        sawMlDsa = true;
        if (!features.includes("zeroize")) {
          errors.push(`resolved workspace graph: ml-dsa@${pkg.version} must resolve the "zeroize" feature`);
        }
      }
    }
    if (!sawRustls) errors.push("resolved workspace graph: expected rustls package in resolve.nodes");
    if (!sawChaCha) errors.push("resolved workspace graph: expected chacha20poly1305 package in resolve.nodes");
    if (!sawMlKem) errors.push("resolved workspace graph: expected ml-kem package in resolve.nodes");
    if (!sawMlDsa) errors.push("resolved workspace graph: expected ml-dsa package in resolve.nodes");
  }

  // Validate hardened TLS provider implementation in crates/totaldrop-core/src/tls.rs.
  const prodTls = maskRustLiterals(stripTestModule(inputs.tlsRs));
  for (const forbidden of ["SECP256R1", "ALL_KX_GROUPS", "DEFAULT_KX_GROUPS"]) {
    if (prodTls.includes(forbidden)) {
      errors.push(`crates/totaldrop-core/src/tls.rs: ${forbidden} must not be used in production TLS profile`);
    }
  }
  const approvedBlock = /APPROVED_TLS13_CIPHER_SUITES[\s\S]*?\];/.exec(prodTls)?.[0] ?? "";
  if (!approvedBlock) {
    errors.push("crates/totaldrop-core/src/tls.rs: missing APPROVED_TLS13_CIPHER_SUITES definition");
  } else {
    if (!approvedBlock.includes("TLS13_AES_256_GCM_SHA384")) {
      errors.push("crates/totaldrop-core/src/tls.rs: APPROVED_TLS13_CIPHER_SUITES must include TLS13_AES_256_GCM_SHA384");
    }
    if (approvedBlock.includes("TLS13_AES_128_GCM_SHA256")) {
      errors.push("crates/totaldrop-core/src/tls.rs: TLS13_AES_128_GCM_SHA256 must not be in APPROVED_TLS13_CIPHER_SUITES");
    }
  }
  const buildProviderBlock = /fn\s+build_provider\b[\s\S]*?\n\}/.exec(prodTls)?.[0] ?? "";
  if (
    !buildProviderBlock ||
    !buildProviderBlock.includes("provider.cipher_suites =") ||
    !buildProviderBlock.includes("provider.kx_groups =")
  ) {
    errors.push(
      "crates/totaldrop-core/src/tls.rs: build_provider must explicitly overwrite both provider.cipher_suites and provider.kx_groups",
    );
  }
  // Allow TLS13_AES_128_GCM_SHA256 ONLY in quic_provider's trailing push
  // (required by rustls 0.23.47+ quic_initial), quic_initial_suite, and
  // NegotiatedTls::from_connection's diagnostic label match arm.
  const quicProviderBody = extractBracedBlock(prodTls, /\bpub\s+fn\s+quic_provider\b[^{]*\{/);
  const quicInitialBody = extractBracedBlock(prodTls, /\bpub\s+fn\s+quic_initial_suite\b[^{]*\{/);
  let tlsWithoutAllowedAes128 = prodTls;
  if (quicProviderBody !== null && quicProviderBody.includes("TLS13_AES_128_GCM_SHA256")) {
    const aes128PushRe = /\bprovider\s*\.\s*cipher_suites\s*\.\s*push\s*\(\s*rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256\s*\)\s*;/;
    if (!aes128PushRe.test(quicProviderBody)) {
      errors.push(
        "crates/totaldrop-core/src/tls.rs: quic_provider may only append TLS13_AES_128_GCM_SHA256 via provider.cipher_suites.push(...)",
      );
    } else {
      tlsWithoutAllowedAes128 = tlsWithoutAllowedAes128.replace(
        quicProviderBody,
        () => quicProviderBody.replace(aes128PushRe, ""),
      );
    }
  }
  if (quicInitialBody !== null) {
    tlsWithoutAllowedAes128 = tlsWithoutAllowedAes128.replace(
      quicInitialBody,
      () => quicInitialBody.replace("TLS13_AES_128_GCM_SHA256", ""),
    );
  }
  const fromConnBody = extractBracedBlock(prodTls, /\bpub\s+fn\s+from_connection\b[^{]*\{/);
  if (fromConnBody !== null) {
    tlsWithoutAllowedAes128 = tlsWithoutAllowedAes128.replace(
      fromConnBody,
      () =>
        fromConnBody.replace(
          /\bSome\s*\(\s*CipherSuite::TLS13_AES_128_GCM_SHA256\s*\)\s*=>/,
          "",
        ),
    );
  }
  if (tlsWithoutAllowedAes128.includes("TLS13_AES_128_GCM_SHA256")) {
    errors.push(
      "crates/totaldrop-core/src/tls.rs: TLS13_AES_128_GCM_SHA256 is permitted only in quic_provider (trailing push), quic_initial_suite, and NegotiatedTls::from_connection",
    );
  }

  // Scan ALL other Rust files in crates/totaldrop-core/src/ for TLS provider bypasses.
  if (!Array.isArray(inputs.coreSources) || inputs.coreSources.length === 0) {
    errors.push("crates/totaldrop-core/src: coreSources list must be non-empty");
  } else {
    for (const { path, src } of inputs.coreSources) {
      const prod = maskRustLiterals(stripTestModule(src));
      if (/\bdefault_provider\b/.test(prod)) {
        errors.push(`${path}: must use crate::tls hardened provider instead of default_provider()`);
      }
      if (/ClientConfig::builder\s*\(/.test(prod)) {
        errors.push(`${path}: must use ClientConfig::builder_with_provider(crate::tls::...) instead of ClientConfig::builder()`);
      }
      if (/ServerConfig::builder\s*\(/.test(prod)) {
        errors.push(`${path}: must use ServerConfig::builder_with_provider(crate::tls::...) instead of ServerConfig::builder()`);
      }
      if (prod.includes("TLS13_AES_128_GCM_SHA256")) {
        errors.push(`${path}: TLS13_AES_128_GCM_SHA256 must not be referenced outside crates/totaldrop-core/src/tls.rs`);
      }
    }
  }

  // Validate self-hosted relay Caddyfile (ignoring `#` comments) strictly
  // within the `RELAY_HOST` site's `tls { ... }` block.
  const uncommentedCaddy = inputs.caddyfile.replace(/#[^\n]*/g, "");
  const relaySite = extractBracedBlock(uncommentedCaddy, /^\s*RELAY_HOST\s*\{/m);
  const relayTls = relaySite === null ? null : extractBracedBlock(relaySite, /^\s*tls\s*\{/m);
  if (relayTls === null || !/^\s*protocols\s+tls1\.3\s*$/m.test(relayTls)) {
    errors.push("server/totaldrop-relay/deploy/Caddyfile: must enforce `protocols tls1.3`");
  }
  if (relayTls === null || !/^\s*key_type\s+p384\s*$/m.test(relayTls)) {
    errors.push("server/totaldrop-relay/deploy/Caddyfile: must enforce `key_type p384`");
  }

  return errors;
}

function main() {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const inventory = JSON.parse(readFileSync(join(root, "docs/crypto-inventory.json"), "utf8"));
  const metadata = loadCargoMetadata(root);
  const errors = checkAll({
    inventory,
    metadata,
    tlsRs: readFileSync(join(root, "crates/totaldrop-core/src/tls.rs"), "utf8"),
    coreSources: loadCoreSources(root),
    caddyfile: readFileSync(join(root, "server/totaldrop-relay/deploy/Caddyfile"), "utf8"),
  });
  if (errors.length) {
    console.error("Cryptographic inventory / TLS policy check failed:");
    for (const e of errors) console.error(`  - ${e}`);
    process.exit(1);
  }
  console.log(
    `crypto inventory ok: ${inventory.crates.length} crates, ${inventory.systems.length} systems, ${inventory.poam.length} POA&M items verified`,
  );
}

if (process.argv[1] && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  main();
}

// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Content-hashed stylesheet and script URLs (#291, #513):
//   node site/tools/asset-versions.mjs   check (CI): source templates use bare paths, no committed ?v=
//
// Browsers keep /styles.css and the scripts for hours (Cloudflare sets
// max-age=14400 on .css and .js), so after a deploy a visitor could see a
// new page with last week's stylesheet: unstyled. site/tools/build.mjs
// therefore stamps /styles.css?v=<hash> (the first 10 hex digits of the
// file's SHA-256) onto every HTML page written into site/dist/. Source
// templates in site/public/ keep bare /styles.css, /lang.js, /app.js paths
// so changing a stylesheet or script never dirties committed HTML files.
// Tested by: node --test site/tools/test-asset-versions.mjs
import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, realpathSync, statSync } from "node:fs";
import { dirname, extname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const pub = join(dirname(fileURLToPath(import.meta.url)), "..", "public");
export const ASSETS = ["styles.css", "app.js", "lang.js", "msg.js"];
const ASSET_SET = new Set(ASSETS);
const ASSET_PATTERN = ASSETS.map((a) => a.replace(".", "\\.")).join("|");

// Exact canonical attribute reference to a versioned asset, bare or hex-stamped.
// Negative lookbehind prevents matching data-href="/styles.css" or custom-* attrs.
const STAMP_REF = new RegExp(
  `(?<![A-Za-z0-9_-])((?:href|src)=")\\/(${ASSET_PATTERN})(?:\\?v=[0-9a-f]*)?(")`,
  "g",
);
const BARE_REF = new RegExp(
  `(?<![A-Za-z0-9_-])(?:href|src)="\\/(?:${ASSET_PATTERN})"`,
  "g",
);

// Parses every href/src attribute assignment (double-quoted, single-quoted, or unquoted)
// for fail-closed validation of both source templates and built HTML.
const ATTR_REF = /(?<![A-Za-z0-9_-])(href|src)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/gi;

// Matches any path/URL whose filename is one of ASSETS (exact basename before end/?/#).
const ASSET_IN_VAL = new RegExp(`(?:^|[\\/\\\\])(${ASSET_PATTERN})(?=$|[?#])`, "i");

// Non-HTML text files scanned for stray ?v= / &v= query strings.
const TEXT_EXTS = new Set([".css", ".js", ".mjs", ".json", ".xml", ".txt", ".svg"]);
const TEXT_NAMES = new Set(["_headers"]);
const NON_HTML_VERSION = /(?:\?v=[^\s"'`<>),;]*|(?:\/|\.[a-z0-9]{1,8})[^\s"'`<>()]*&v=[^\s"'`<>),;]*)/gi;

// Eagerly verifies and hashes every entry in ASSETS so missing assets (including
// currently unreferenced ones like msg.js) always fail loudly.
export function loadAssetHashes(publicDir = pub) {
  const hashes = new Map();
  const missing = [];
  for (const name of ASSETS) {
    const full = join(publicDir, name);
    const st = statSync(full, { throwIfNoEntry: false });
    if (!st || !st.isFile()) {
      missing.push(name);
      continue;
    }
    const digest = createHash("sha256").update(readFileSync(full)).digest("hex").slice(0, 10);
    hashes.set(name, digest);
  }
  if (missing.length) {
    throw new Error(`missing versioned asset(s) in ${publicDir}: ${missing.join(", ")}`);
  }
  return hashes;
}

// The built address a page uses for one of ASSETS, e.g. /styles.css?v=0123456789.
export function assetRef(name, hashes = loadAssetHashes(pub)) {
  if (!ASSET_SET.has(name)) throw new Error(`not a versioned asset: ${name}`);
  const hash = hashes.get(name);
  if (typeof hash !== "string" || !/^[0-9a-f]{10}$/.test(hash)) {
    throw new Error(`invalid hash for versioned asset: ${name}`);
  }
  return `/${name}?v=${hash}`;
}

export function stampAssetVersions(html, hashes = loadAssetHashes(pub)) {
  return html.replace(STAMP_REF, (_, a, name, b) => `${a}${assetRef(name, hashes)}${b}`);
}

export const versioned = stampAssetVersions;

function isLocalOrSameOrigin(val) {
  const trimmed = val.trim();
  if (/^https:\/\/(?:download\.)?totaldrop\.app(?:\/|$)/i.test(trimmed)) return true;
  if (trimmed.startsWith("//")) return false;
  if (/^[a-z][a-z0-9+.-]*:/i.test(trimmed)) return false;
  return true;
}

// Validates a committed source HTML template in site/public/:
// every reference to ASSETS must be canonical bare href="/<file>" or src="/<file>",
// and no local or same-origin URL may carry a committed ?v= or &v= query parameter.
export function sourceProblems(html) {
  const out = [];
  for (const m of html.matchAll(ATTR_REF)) {
    const [full, attrName, dq, sq, uq] = m;
    const val = dq ?? sq ?? uq;
    const canonicalAttr = (attrName === "href" || attrName === "src") && full === `${attrName}="${val}"`;
    const assetMatch = ASSET_IN_VAL.exec(val.trim());
    if (assetMatch) {
      const name = ASSETS.find((a) => a.toLowerCase() === assetMatch[1].toLowerCase());
      if (/[?&]v=/i.test(val)) {
        out.push(`committed version query: ${full}`);
      } else if (!(canonicalAttr && val === `/${name}`)) {
        out.push(`unrecognised reference: ${full}`);
      }
    } else if (isLocalOrSameOrigin(val) && /[?&]v=/i.test(val)) {
      out.push(`unexpected version query: ${full}`);
    }
  }
  return out;
}

// Validates a built HTML page in site/dist/:
// every reference to ASSETS must carry the exact current /<file>?v=<10hex> hash,
// and no other local or same-origin URL may carry an unexpected ?v= query.
export function builtProblems(html, hashes = loadAssetHashes(pub)) {
  const out = [];
  for (const m of html.matchAll(ATTR_REF)) {
    const [full, attrName, dq, sq, uq] = m;
    const val = dq ?? sq ?? uq;
    const canonicalAttr = (attrName === "href" || attrName === "src") && full === `${attrName}="${val}"`;
    const assetMatch = ASSET_IN_VAL.exec(val.trim());
    if (assetMatch) {
      const name = ASSETS.find((a) => a.toLowerCase() === assetMatch[1].toLowerCase());
      const want = assetRef(name, hashes);
      if (canonicalAttr && val === want) continue;
      if (canonicalAttr && (val === `/${name}` || new RegExp(`^\\/${name.replace(".", "\\.")}\\?v=[0-9a-f]*$`).test(val))) {
        out.push(`unversioned or stale reference: ${full}`);
      } else {
        out.push(`unrecognised reference: ${full}`);
      }
    } else if (isLocalOrSameOrigin(val) && /[?&]v=/i.test(val)) {
      out.push(`unexpected version query: ${full}`);
    }
  }
  return out;
}

export function nonHtmlProblems(text) {
  const out = [];
  for (const m of text.matchAll(NON_HTML_VERSION)) {
    out.push(`unexpected version query: ${m[0]}`);
  }
  return out;
}

function walkFiles(dir) {
  const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
  const out = [];
  for (const e of entries) {
    const p = join(dir, e.name);
    if (e.isDirectory()) out.push(...walkFiles(p));
    else if (e.isFile()) out.push(p);
  }
  return out;
}

export function checkPublicDir(publicDir = pub) {
  const errors = [];
  let hashes = new Map();
  try {
    hashes = loadAssetHashes(publicDir);
  } catch (e) {
    errors.push(e.message);
  }

  let htmlFiles = 0;
  let references = 0;
  if (!existsSync(publicDir)) {
    errors.push(`public directory missing: ${publicDir}`);
    return { hashes, htmlFiles, references, errors };
  }

  for (const p of walkFiles(publicDir)) {
    const rel = relative(publicDir, p).split("\\").join("/");
    const name = rel.split("/").pop();
    const ext = extname(name).toLowerCase();
    if (ext === ".html") {
      htmlFiles += 1;
      const content = readFileSync(p, "utf8");
      references += (content.match(BARE_REF) || []).length;
      for (const problem of sourceProblems(content)) {
        const hint = problem.startsWith("committed version query")
          ? "omit ?v= in source HTML; site/tools/build.mjs stamps versions at build time"
          : problem.startsWith("unexpected version query")
            ? "remove ?v= from non-versioned local asset URL"
            : 'write it as href="/<file>" or src="/<file>"';
        errors.push(`site/public/${rel}: ${problem}; ${hint}`);
      }
    } else if (TEXT_EXTS.has(ext) || TEXT_NAMES.has(name)) {
      const content = readFileSync(p, "utf8");
      for (const problem of nonHtmlProblems(content)) {
        errors.push(`site/public/${rel}: ${problem}`);
      }
    }
  }

  return { hashes, htmlFiles, references, errors };
}

function main(argv = process.argv.slice(2)) {
  if (argv.length > 0) {
    console.error(
      "error: asset versions are stamped at build time by node site/tools/build.mjs; site/tools/asset-versions.mjs only validates site/public/",
    );
    process.exit(1);
  }
  const { hashes, htmlFiles, references, errors } = checkPublicDir(pub);
  if (errors.length) {
    for (const err of errors) console.error(`error: ${err}`);
    process.exit(1);
  }
  console.log(
    `asset versions ok: ${htmlFiles} source pages, ${references} bare references, ${[...hashes].map(([n, v]) => `${n}@${v}`).join(" ")}`,
  );
}

if (
  process.argv[1] &&
  existsSync(process.argv[1]) &&
  realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))
) {
  main();
}

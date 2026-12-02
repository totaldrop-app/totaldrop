// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-asset-versions.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  ASSETS,
  loadAssetHashes,
  assetRef,
  stampAssetVersions,
  versioned,
  sourceProblems,
  builtProblems,
  nonHtmlProblems,
  checkPublicDir,
} from "./asset-versions.mjs";

const hashes = loadAssetHashes();
const css = assetRef("styles.css", hashes);
const lang = assetRef("lang.js", hashes);
const app = assetRef("app.js", hashes);
const msg = assetRef("msg.js", hashes);
const script = fileURLToPath(new URL("./asset-versions.mjs", import.meta.url));

test("loadAssetHashes and assetRef validate all four assets and reject invalid names or hashes", () => {
  assert.deepEqual(ASSETS, ["styles.css", "app.js", "lang.js", "msg.js"]);
  for (const name of ASSETS) {
    assert.match(assetRef(name, hashes), new RegExp(`^\\/${name.replace(".", "\\.")}\\?v=[0-9a-f]{10}$`));
  }
  assert.throws(() => assetRef("other.css", hashes), /not a versioned asset/);
  assert.throws(() => assetRef("styles.css", new Map()), /invalid hash/);
  assert.throws(() => assetRef("styles.css", new Map([["styles.css", "nothex"]])), /invalid hash/);

  const dir = mkdtempSync(join(tmpdir(), "td-assets-"));
  try {
    for (const name of ASSETS) writeFileSync(join(dir, name), `/* ${name} v1 */`);
    const first = loadAssetHashes(dir);
    writeFileSync(join(dir, "styles.css"), "/* styles.css v2 */");
    const second = loadAssetHashes(dir);
    assert.notEqual(first.get("styles.css"), second.get("styles.css"));
    assert.equal(first.get("app.js"), second.get("app.js"));

    rmSync(join(dir, "msg.js"));
    assert.throws(() => loadAssetHashes(dir), /missing versioned asset.*msg\.js/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("stampAssetVersions and versioned alias stamp bare or old refs idempotently and ignore prose or data-* attrs", () => {
  assert.equal(versioned, stampAssetVersions);
  const bare = [
    '<link rel="stylesheet" href="/styles.css">',
    '<script src="/lang.js" data-redirect></script>',
    '<script src="/app.js" defer></script>',
    '<script src="/msg.js" defer></script>',
  ].join("\n");
  const stamped = stampAssetVersions(bare, hashes);
  assert.equal(
    stamped,
    [
      `<link rel="stylesheet" href="${css}">`,
      `<script src="${lang}" data-redirect></script>`,
      `<script src="${app}" defer></script>`,
      `<script src="${msg}" defer></script>`,
    ].join("\n"),
  );
  assert.equal(stampAssetVersions(stamped, hashes), stamped, "stamping twice changes nothing");
  assert.equal(
    stampAssetVersions('<link rel="stylesheet" href="/styles.css?v=0000000000">', hashes),
    `<link rel="stylesheet" href="${css}">`,
  );

  const untouched = '<link rel="icon" href="/favicon.svg"><p>styles.css</p><div data-href="/styles.css" data-src="/app.js"></div><a href="/brand/">x</a>';
  assert.equal(stampAssetVersions(untouched, hashes), untouched);
});

test("sourceProblems accepts canonical bare refs and rejects committed ?v=, local ?v=, and malformed refs", () => {
  const clean = [
    '<link rel="stylesheet" href="/styles.css">',
    '<script src="/lang.js" data-redirect></script>',
    '<script src="/app.js" defer></script>',
    '<script src="/msg.js" defer></script>',
    '<link rel="icon" href="/favicon.svg">',
    '<a href="mailto:hello@totaldrop.app?subject=Beta">mail</a>',
    '<a href="https://example.com/watch?v=12345">external</a>',
    '<div data-href="/styles.css?v=123"></div>',
  ].join("\n");
  assert.deepEqual(sourceProblems(clean), []);

  for (const committed of [
    `<link rel="stylesheet" href="${css}">`,
    '<link rel="stylesheet" href="/styles.css?v=0000000000">',
    '<link rel="stylesheet" href="/styles.css?v=">',
    '<link rel="stylesheet" href="/styles.css?v=xyz">',
    '<link rel="stylesheet" href="/styles.css?x=1&v=123">',
    "<link rel='stylesheet' href='/styles.css?v=0000000000'>",
  ]) {
    const probs = sourceProblems(committed);
    assert.ok(probs.some((p) => p.startsWith("committed version query")), `${committed} -> ${probs}`);
  }

  for (const localQuery of [
    '<link rel="icon" href="/favicon.svg?v=1">',
    '<img src="/assets/android.png?v=1" alt="a">',
    '<a href="https://totaldrop.app/favicon.svg?v=1">x</a>',
    '<a href="https://download.totaldrop.app/favicon.svg?v=1">x</a>',
  ]) {
    const probs = sourceProblems(localQuery);
    assert.ok(probs.some((p) => p.startsWith("unexpected version query")), `${localQuery} -> ${probs}`);
  }

  for (const malformed of [
    "<link href='/styles.css'>",
    "<link href=/styles.css>",
    '<link href="styles.css">',
    '<script src="./app.js"></script>',
    '<script src="../lang.js"></script>',
    '<link href="/styles.css?x=1">',
    '<link href="/styles.css#top">',
    '<link href = "/styles.css">',
    '<link href=" /styles.css">',
    '<link HREF="/styles.css">',
    '<link href="/Styles.css">',
    '<link href="/sub/styles.css">',
    '<link href="https://totaldrop.app/styles.css">',
  ]) {
    const probs = sourceProblems(malformed);
    assert.ok(probs.some((p) => p.startsWith("unrecognised reference")), `${malformed} -> ${probs}`);
  }
});

test("builtProblems accepts stamped HTML and rejects bare, stale, malformed, or unexpected local ?v= refs", () => {
  const bare = '<link rel="stylesheet" href="/styles.css"><script src="/lang.js" defer></script><script src="/app.js" defer></script>';
  const stamped = stampAssetVersions(bare, hashes);
  assert.deepEqual(builtProblems(stamped, hashes), []);
  assert.equal(builtProblems(bare, hashes).length, 3);
  assert.ok(builtProblems('<link rel="stylesheet" href="/styles.css?v=0000000000">', hashes).some((p) => p.startsWith("unversioned or stale reference")));
  assert.ok(builtProblems('<link rel="stylesheet" href="/styles.css?v=xyz">', hashes).some((p) => p.startsWith("unrecognised reference")));
  assert.ok(builtProblems("<link href='/styles.css'>", hashes).some((p) => p.startsWith("unrecognised reference")));
  assert.ok(builtProblems('<link rel="icon" href="/favicon.svg?v=1">', hashes).some((p) => p.startsWith("unexpected version query")));
});

test("nonHtmlProblems, checkPublicDir, and CLI validate real site/public/ and reject --write", () => {
  assert.deepEqual(nonHtmlProblems("body { color: var(--ink); }\n"), []);
  assert.ok(nonHtmlProblems('url("/styles.css?v=1234567890")').length > 0);
  assert.ok(nonHtmlProblems('const u = "/app.js?x=1&v=abc";').length > 0);

  const dir = mkdtempSync(join(tmpdir(), "td-pub-check-"));
  try {
    for (const name of ASSETS) writeFileSync(join(dir, name), `/* ${name} */`);
    writeFileSync(join(dir, "index.html"), '<link rel="stylesheet" href="/styles.css"><script src="/app.js"></script>');
    mkdirSync(join(dir, "sub"), { recursive: true });
    writeFileSync(join(dir, "sub", "bad.js"), 'const x = "/styles.css?v=1";');
    const nonHtmlFail = checkPublicDir(dir);
    assert.ok(nonHtmlFail.errors.some((e) => e.includes("sub/bad.js")));

    rmSync(join(dir, "sub", "bad.js"));
    writeFileSync(join(dir, "index.html"), '<link rel="stylesheet" href="/styles.css?v=0123456789">');
    const htmlFail = checkPublicDir(dir);
    assert.ok(htmlFail.errors.some((e) => e.includes("committed version query")));

    writeFileSync(join(dir, "index.html"), '<link rel="stylesheet" href="/styles.css">');
    rmSync(join(dir, "msg.js"));
    const missingFail = checkPublicDir(dir);
    assert.ok(missingFail.errors.some((e) => e.includes("msg.js")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }

  const realCheck = checkPublicDir();
  assert.deepEqual(realCheck.errors, []);
  assert.equal(realCheck.htmlFiles, 8);
  assert.equal(realCheck.references, 24);

  const cliOk = spawnSync(process.execPath, [script], { encoding: "utf8" });
  assert.equal(cliOk.status, 0, cliOk.stderr);
  assert.match(cliOk.stdout, /^asset versions ok: 8 source pages, 24 bare references,/);

  const cliWrite = spawnSync(process.execPath, [script, "--write"], { encoding: "utf8" });
  assert.equal(cliWrite.status, 1);
  assert.match(cliWrite.stderr, /build\.mjs/);

  const cliUnknown = spawnSync(process.execPath, [script, "--bad"], { encoding: "utf8" });
  assert.equal(cliUnknown.status, 1);
  assert.match(cliUnknown.stderr, /build\.mjs/);
});

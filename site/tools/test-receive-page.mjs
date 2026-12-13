// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Regression tests for the /r receive-link page script in site/public/app.js:
// Android uses a package-bound intent:// URI (#507, #771), non-Android uses
// totaldrop://r/<code>, and hashchange updates the DOM in place without
// reloading the page.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const appJs = readFileSync(join(here, "..", "public", "app.js"), "utf8");

function runReceivePage({ userAgent, hash }) {
  const elements = new Map();
  const makeEl = (id, extras = {}) => {
    const listeners = new Map();
    const el = {
      id,
      hidden: true,
      textContent: extras.textContent ?? "",
      href: extras.href ?? "#",
      dataset: extras.dataset ?? {},
      addEventListener(type, fn) {
        if (!listeners.has(type)) listeners.set(type, []);
        listeners.get(type).push(fn);
      },
      dispatch(type) {
        for (const fn of listeners.get(type) ?? []) fn();
      },
      getAttribute(name) {
        return extras.attrs?.[name] ?? null;
      },
      setAttribute(name, val) {
        if (name === "href") el.href = val;
      },
      hasAttribute() {
        return false;
      },
    };
    elements.set(id, el);
    return el;
  };

  makeEl("r-has-code");
  makeEl("r-no-code");
  makeEl("r-code");
  makeEl("r-open");
  makeEl("r-copy", { textContent: "Copy the code", dataset: { i18n: "r.copy" } });

  const winListeners = new Map();
  let reloads = 0;
  let copiedText = null;

  const location = {
    hostname: "totaldrop.app",
    pathname: "/r",
    search: "",
    hash,
    reload() {
      reloads += 1;
    },
    replace() {},
  };

  const sandbox = {
    location,
    navigator: {
      userAgent,
      languages: ["en"],
      language: "en",
      clipboard: {
        async writeText(text) {
          copiedText = text;
        },
      },
    },
    document: {
      title: "Receive with TotalDrop",
      body: { dataset: { page: "receive" } },
      getElementById: (id) => elements.get(id) ?? null,
      querySelector: () => null,
      querySelectorAll: (sel) => (sel === "[data-i18n]" ? [elements.get("r-copy")] : []),
    },
    localStorage: {
      getItem: () => null,
      setItem: () => {},
    },
    Intl,
    URL,
    decodeURIComponent,
  };

  sandbox.window = {
    ...sandbox,
    addEventListener(type, fn) {
      if (!winListeners.has(type)) winListeners.set(type, []);
      winListeners.get(type).push(fn);
    },
    getSelection: () => ({ selectAllChildren() {} }),
  };
  sandbox.addEventListener = sandbox.window.addEventListener;

  vm.runInNewContext(appJs, sandbox, { filename: "app.js" });

  return {
    elements,
    location,
    fireHashChange(nextHash) {
      location.hash = nextHash;
      for (const fn of winListeners.get("hashchange") ?? []) fn();
    },
    get reloads() {
      return reloads;
    },
    get copiedText() {
      return copiedText;
    },
  };
}

test("Android /r fallback link is pinned to package app.totaldrop via intent:// (#507, #771)", () => {
  const env = runReceivePage({
    userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 Chrome/131.0 Mobile Safari/537.36",
    hash: "#7-harbor-rocket",
  });
  assert.equal(env.elements.get("r-has-code").hidden, false);
  assert.equal(env.elements.get("r-no-code").hidden, true);
  assert.equal(env.elements.get("r-code").textContent, "7-harbor-rocket");
  assert.equal(
    env.elements.get("r-open").href,
    "intent://r/7-harbor-rocket#Intent;scheme=totaldrop;package=app.totaldrop;end",
  );
});

test("Non-Android /r fallback link uses totaldrop://r/<code>", () => {
  const env = runReceivePage({
    userAgent: "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0",
    hash: "#42-amber-river-cloud",
  });
  assert.equal(env.elements.get("r-open").href, "totaldrop://r/42-amber-river-cloud");
});

test("/r re-renders in place on hashchange without reloading and updates copy target", async () => {
  const env = runReceivePage({
    userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 Mobile Safari/537.36",
    hash: "#٧-İSTANBUL-rocket",
  });
  assert.equal(env.elements.get("r-code").textContent, "7-istanbul-rocket");

  env.fireHashChange("#invalid");
  assert.equal(env.reloads, 0);
  assert.equal(env.elements.get("r-has-code").hidden, true);
  assert.equal(env.elements.get("r-no-code").hidden, false);
  assert.equal(env.elements.get("r-open").href, "#");

  env.fireHashChange("#19-coral-comet");
  assert.equal(env.reloads, 0);
  assert.equal(env.elements.get("r-has-code").hidden, false);
  assert.equal(env.elements.get("r-code").textContent, "19-coral-comet");
  assert.equal(
    env.elements.get("r-open").href,
    "intent://r/19-coral-comet#Intent;scheme=totaldrop;package=app.totaldrop;end",
  );

  env.elements.get("r-copy").dispatch("click");
  await new Promise((r) => setImmediate(r));
  assert.equal(env.copiedText, "19-coral-comet");
});

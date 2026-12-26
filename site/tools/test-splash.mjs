// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-splash.mjs
//
// Verifies the once-per-session opening splash (#987): the pre-paint gate in
// lang.js, the dismiss controller in app.js, the decorative markup on every
// built homepage (and nowhere else), 35-language copy, the CSS safety nets
// that keep it hidden for reduced motion, no-JS and print, and the platform
// row generated from the store directory.
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import vm from "node:vm";
import { PAGES, TAGS, build } from "./build.mjs";
import {
  SPLASH_PLATFORMS,
  loadStoreData,
  renderSplashPlatformsBlock,
  replaceMarkerBlock,
  splashPlatformStatus,
  validateSplashPlatforms,
} from "./stores.mjs";

const root = new URL("../../", import.meta.url).pathname;
const siteDir = join(root, "site");
const pub = join(siteDir, "public");
const read = (...parts) => readFileSync(join(...parts), "utf8");

const out = mkdtempSync(join(siteDir, ".test-splash-"));
const cleanup = () => rmSync(out, { recursive: true, force: true });
process.on("exit", cleanup);
test.after(cleanup);
build(out);

const langSource = read(pub, "lang.js");
const appSource = read(pub, "app.js");
const stylesSource = read(pub, "styles.css");

const SPLASH_KEYS = [
  "splash.anon.account",
  "splash.anon.email",
  "splash.anon.eyebrow",
  "splash.anon.line",
  "splash.anon.phone",
  "splash.plat.eyebrow",
  "splash.plat.soon",
  "splash.secure.eyebrow",
  "splash.secure.line",
  "splash.skip",
];

function loadLang() {
  const box = {};
  box.globalThis = box;
  vm.runInNewContext(langSource, box);
  return box;
}

function loadApp() {
  const box = {};
  box.globalThis = box;
  vm.runInNewContext(appSource, box);
  return box.TDApp;
}

function memoryStore(initial = {}) {
  const data = new Map(Object.entries(initial));
  const calls = [];
  return {
    calls,
    data,
    getItem(key) {
      calls.push(["get", key]);
      return data.has(key) ? data.get(key) : null;
    },
    setItem(key, value) {
      calls.push(["set", key]);
      data.set(key, String(value));
    },
  };
}

function fakeGateEnv({ scriptAttrs = ["data-redirect", "data-splash"], reduced = false, store = memoryStore() } = {}) {
  const attrs = new Map();
  const htmlEl = {
    attrs,
    setAttribute(name, value) {
      attrs.set(name, value);
    },
  };
  const env = {
    document: {
      documentElement: htmlEl,
      currentScript: { hasAttribute: (name) => scriptAttrs.includes(name) },
    },
    matchMedia: (query) => ({ matches: reduced && query === "(prefers-reduced-motion: reduce)" }),
  };
  if (store !== null) env.sessionStorage = store;
  return { env, attrs };
}

test("splash gate plays once per session and records the flag before showing (#987)", () => {
  const box = loadLang();
  const { KEY, ATTR, gate } = box.TDSplash;
  assert.equal(KEY, "td_splash_seen");
  assert.equal(ATTR, "data-splash");

  const store = memoryStore();
  const first = fakeGateEnv({ store });
  assert.equal(gate(first.env), true);
  assert.equal(first.attrs.get("data-splash"), "on");
  assert.equal(store.data.get(KEY), "1");
  const firstSet = store.calls.findIndex(([op]) => op === "set");
  assert.ok(firstSet > 0, "the flag is checked, then written");
  assert.deepEqual(store.calls[firstSet + 1], ["get", KEY], "the write is read back before showing");

  const second = fakeGateEnv({ store });
  assert.equal(gate(second.env), false, "a reload in the same session skips the splash");
  assert.equal(second.attrs.has("data-splash"), false);
});

test("splash gate skips on every unsafe or unwanted path (#987)", () => {
  const box = loadLang();
  const { gate } = box.TDSplash;
  const throwing = {
    getItem() {
      throw new Error("SecurityError");
    },
    setItem() {
      throw new Error("SecurityError");
    },
  };
  const blackhole = { getItem: () => null, setItem() {} };
  const cases = [
    ["sessionStorage missing", fakeGateEnv({ store: null })],
    ["sessionStorage throws", fakeGateEnv({ store: throwing })],
    ["getItem missing", fakeGateEnv({ store: { setItem() {} } })],
    ["setItem missing", fakeGateEnv({ store: { getItem: () => null } })],
    ["write does not stick", fakeGateEnv({ store: blackhole })],
    ["reduced motion", fakeGateEnv({ reduced: true })],
    ["script without data-splash", fakeGateEnv({ scriptAttrs: ["data-redirect"] })],
  ];
  for (const [label, { env, attrs }] of cases) {
    assert.equal(gate(env), false, label);
    assert.equal(attrs.has("data-splash"), false, `${label}: no attribute`);
  }
  assert.equal(gate({}), false, "no document");
  assert.equal(gate({ document: { documentElement: {} } }), false, "no setAttribute");

  const reducedStore = memoryStore();
  gate(fakeGateEnv({ reduced: true, store: reducedStore }).env);
  assert.equal(reducedStore.data.size, 0, "reduced motion never spends the session flag");

  box.TDLang.redirecting = true;
  const redirecting = fakeGateEnv();
  assert.equal(gate(redirecting.env), false, "a language redirect is in flight");
  assert.equal(redirecting.attrs.has("data-splash"), false);
});

function fakeSplashPage({ on = true } = {}) {
  const attrs = new Map(on ? [["data-splash", "on"]] : []);
  const htmlEl = {
    getAttribute: (name) => (attrs.has(name) ? attrs.get(name) : null),
    removeAttribute: (name) => attrs.delete(name),
  };
  const overlayListeners = new Map();
  const overlay = {
    addEventListener: (type, fn) => overlayListeners.set(type, fn),
    removeEventListener: (type, fn) => {
      if (overlayListeners.get(type) === fn) overlayListeners.delete(type);
    },
  };
  const winListeners = new Map();
  const timers = { scheduled: [], cleared: [] };
  const win = {
    addEventListener(type, fn, opts) {
      winListeners.set(type, { fn, opts });
    },
    removeEventListener(type, fn) {
      if (winListeners.get(type)?.fn === fn) winListeners.delete(type);
    },
    setTimeout(fn, ms) {
      timers.scheduled.push({ fn, ms });
      return timers.scheduled.length;
    },
    clearTimeout(id) {
      timers.cleared.push(id);
    },
  };
  const doc = {
    documentElement: htmlEl,
    querySelector: (sel) => (sel === "[data-splash-root]" ? overlay : null),
  };
  return { attrs, doc, win, overlay, overlayListeners, winListeners, timers };
}

test("splash controller does nothing unless the gate turned the splash on (#987)", () => {
  const { startSplash } = loadApp();
  const page = fakeSplashPage({ on: false });
  assert.equal(startSplash(page.doc, page.win), null);
  assert.equal(page.winListeners.size, 0);
  assert.equal(page.timers.scheduled.length, 0);
});

test("any pointer, key, wheel or touch input dismisses the splash and removes every listener (#987)", () => {
  const { startSplash } = loadApp();
  for (const type of ["pointerdown", "keydown", "wheel", "touchstart"]) {
    const page = fakeSplashPage();
    const ctl = startSplash(page.doc, page.win);
    assert.ok(ctl, `${type}: controller started`);
    const entry = page.winListeners.get(type);
    assert.ok(entry, `${type}: listener attached`);
    assert.deepEqual({ ...entry.opts }, { capture: true, passive: true }, `${type}: capture + passive`);
    assert.equal(entry.fn(), true, `${type}: first input dismisses`);
    assert.equal(page.attrs.has("data-splash"), false, `${type}: attribute removed`);
    assert.equal(page.winListeners.size, 0, `${type}: window listeners removed`);
    assert.equal(page.overlayListeners.size, 0, `${type}: overlay listener removed`);
    assert.deepEqual(page.timers.cleared, [1], `${type}: failsafe cleared`);
    assert.equal(ctl.dismiss(), false, `${type}: dismiss is idempotent`);
    assert.equal(ctl.isDone(), true);
  }
});

test("splash failsafe, reveal end and bfcache restore all dismiss; other animations do not (#987)", () => {
  const { startSplash, SPLASH_FAILSAFE_MS } = loadApp();
  assert.equal(SPLASH_FAILSAFE_MS, 3000);

  const timed = fakeSplashPage();
  startSplash(timed.doc, timed.win);
  assert.equal(timed.timers.scheduled.length, 1);
  assert.equal(timed.timers.scheduled[0].ms, SPLASH_FAILSAFE_MS);
  timed.timers.scheduled[0].fn();
  assert.equal(timed.attrs.has("data-splash"), false, "failsafe callback dismisses");

  const anim = fakeSplashPage();
  startSplash(anim.doc, anim.win);
  const onEnd = anim.overlayListeners.get("animationend");
  onEnd({ target: anim.overlay, animationName: "splash-beat" });
  onEnd({ target: {}, animationName: "splash-fade-out" });
  assert.equal(anim.attrs.get("data-splash"), "on", "child or unrelated animations keep it");
  onEnd({ target: anim.overlay, animationName: "splash-fade-out" });
  assert.equal(anim.attrs.has("data-splash"), false, "the overlay fade-out ends it");

  const restored = fakeSplashPage();
  startSplash(restored.doc, restored.win);
  const onShow = restored.winListeners.get("pageshow").fn;
  onShow({ persisted: false });
  assert.equal(restored.attrs.get("data-splash"), "on", "a normal pageshow keeps it");
  onShow({ persisted: true });
  assert.equal(restored.attrs.has("data-splash"), false, "a bfcache restore drops it");
});

function homepagePaths() {
  return TAGS.map((tag) => (tag === "en" ? ["index.html"] : [tag, "index.html"]));
}

test("every built homepage carries exactly one decorative, non-focusable splash; other pages carry none (#987)", () => {
  const homes = homepagePaths();
  assert.equal(homes.length, 35);
  for (const parts of homes) {
    const label = `dist/${parts.join("/")}`;
    const html = read(out, ...parts);
    const opens = html.match(/<div class="splash"[^>]*>/g) || [];
    assert.equal(opens.length, 1, `${label}: one splash overlay`);
    assert.ok(opens[0].includes('aria-hidden="true"'), `${label}: overlay is aria-hidden`);
    assert.ok(opens[0].includes("data-splash-root"), `${label}: overlay is the controller root`);
    assert.match(html, /<script src="\/lang\.js\?v=[0-9a-f]{10}"(?: data-redirect)? data-splash><\/script>/, `${label}: gate opt-in`);
    const start = html.indexOf(opens[0]);
    const end = html.indexOf('<header class="top">', start);
    assert.ok(end > start, `${label}: splash sits before the header`);
    const splash = html.slice(start, end);
    assert.doesNotMatch(splash, /<(a|button|input|select|textarea)\b|tabindex=/, `${label}: nothing focusable`);
    assert.equal((splash.match(/data-i18n="splash\./g) || []).length, SPLASH_KEYS.length, `${label}: all copy translatable`);
  }
  for (const tag of TAGS) {
    for (const page of PAGES) {
      if (page === "index.html") continue;
      const parts = tag === "en" ? [page] : [tag, page];
      const html = read(out, ...parts);
      assert.ok(!html.includes("data-splash"), `dist/${parts.join("/")}: no splash`);
    }
  }
});

test("all 35 languages translate every splash key (#987)", () => {
  assert.equal(TAGS.length, 35);
  const english = JSON.parse(read(pub, "i18n", "en.json"));
  for (const tag of TAGS) {
    const strings = JSON.parse(read(pub, "i18n", `${tag}.json`));
    for (const key of SPLASH_KEYS) {
      assert.equal(typeof strings[key], "string", `${tag}: ${key} present`);
      assert.ok(strings[key].trim().length > 0, `${tag}: ${key} non-empty`);
    }
    if (tag !== "en") assert.notEqual(strings["splash.secure.eyebrow"], english["splash.secure.eyebrow"], `${tag}: translated`);
  }
  assert.doesNotMatch(JSON.stringify(SPLASH_KEYS.map((k) => english[k])), /untraceable|fully anonymous/i, "no overclaiming");
});

test("styles keep the splash hidden by default and for reduced motion, no-JS and print (#987)", () => {
  assert.match(stylesSource, /^\.splash \{ display: none; \}$/m);
  assert.match(stylesSource, /html\[data-splash="?on"?\] \.splash \{/);
  for (const media of ["prefers-reduced-motion: reduce", "scripting: none", "print"]) {
    const escaped = media.replace(/[()]/g, "\\$&");
    assert.match(stylesSource, new RegExp(`@media \\(?${escaped}\\)? \\{ \\.splash \\{ display: none !important; \\} \\}`), media);
  }
  assert.match(stylesSource, /@keyframes splash-fade-out\b[\s\S]*?visibility: hidden/, "the fade-out ends hidden even without app.js");
});

test("the splash platform row is generated from the store directory (#987)", () => {
  const { catalog } = loadStoreData();
  assert.deepEqual(validateSplashPlatforms(catalog), []);
  const status = splashPlatformStatus(catalog);
  assert.deepEqual(
    status.filter((p) => p.live).map((p) => p.name),
    ["Android", "Linux", "CLI"],
  );
  assert.equal(status.length, SPLASH_PLATFORMS.length);

  const flipped = structuredClone(catalog);
  flipped.stores.find((s) => s.id === "microsoft-store").status = "available";
  assert.equal(splashPlatformStatus(flipped).find((p) => p.name === "Windows").live, true);

  const broken = [...SPLASH_PLATFORMS, { name: "Plan 9", channels: ["plan9-ports"] }, { name: "Android", channels: ["fdroid"] }];
  assert.deepEqual(validateSplashPlatforms(catalog, broken), [
    "splash platform Plan 9: unknown store channel plan9-ports",
    "splash platform Android: duplicate name",
  ]);
  assert.deepEqual(validateSplashPlatforms(catalog, [{ name: "Haiku", category: "haiku" }]), [
    "splash platform Haiku: unknown category haiku",
    "splash platform Haiku: no store channels",
  ]);

  const block = renderSplashPlatformsBlock(catalog);
  assert.match(block, /<li class="is-live" lang="en">Android<\/li>/);
  assert.match(block, /<li class="is-soon" lang="en">iOS<\/li>/);
  const home = read(pub, "index.html");
  assert.equal(replaceMarkerBlock(home, "splash:platforms", block), home, "index.html is up to date (node site/tools/stores.mjs --write)");
});

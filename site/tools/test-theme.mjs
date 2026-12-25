// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-theme.mjs
//
// Verifies the zero-FOUC, zero-cookie theme switcher, strict CSP hygiene,
// Mineral light/dark token parity via :root:has(...), self-hosted IBM Plex Mono
// font assets, and 35-language .theme-toggle accessibility across every page.
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import vm from "node:vm";
import { PAGES, TAGS, build } from "./build.mjs";

const root = new URL("../../", import.meta.url).pathname;
const siteDir = join(root, "site");
const pub = join(siteDir, "public");
const read = (...parts) => readFileSync(join(...parts), "utf8");

const out = mkdtempSync(join(siteDir, ".test-theme-"));
const cleanup = () => rmSync(out, { recursive: true, force: true });
process.on("exit", cleanup);
test.after(cleanup);
build(out);

const langSource = read(pub, "lang.js");
const appSource = read(pub, "app.js");
const stylesSource = read(pub, "styles.css");
const others = TAGS.filter((t) => t !== "en");
const privacyPages = ["privacy.html", ...others.map((t) => `privacy/${t}.html`)];
const newsDir = join(pub, "news");
const newsPostPages = existsSync(newsDir)
  ? readdirSync(newsDir, { withFileTypes: true })
      .filter((e) => e.isDirectory())
      .map((e) => `news/${e.name}/index.html`)
      .sort()
  : [];

function splitParts(html, label) {
  const head = /<head>([\s\S]*?)<\/head>/.exec(html);
  const body = /<body\b[^>]*>([\s\S]*?)<\/body>/.exec(html);
  assert.ok(head && body, `${label}: has <head> and <body>`);
  return { head: head[1], body: body[1] };
}

function allBuiltPages() {
  const list = [];
  for (const page of PAGES) list.push([`dist/${page}`, read(out, page)]);
  for (const tag of others) {
    for (const page of PAGES) list.push([`dist/${tag}/${page}`, read(out, tag, page)]);
  }
  for (const single of ["r/index.html", "404.html"]) {
    list.push([`dist/${single}`, read(out, single)]);
  }
  for (const priv of privacyPages) {
    list.push([`dist/${priv}`, read(out, priv)]);
  }
  for (const post of newsPostPages) {
    list.push([`dist/${post}`, read(out, post)]);
  }
  return list;
}

function collectRules(blockText) {
  const rules = [];
  let i = 0;
  while (i < blockText.length) {
    const open = blockText.indexOf("{", i);
    if (open === -1) break;
    const header = blockText.slice(i, open).trim();
    let depth = 1;
    let pos = open + 1;
    while (pos < blockText.length && depth > 0) {
      if (blockText[pos] === "{") depth++;
      else if (blockText[pos] === "}") depth--;
      pos++;
    }
    rules.push({ header, body: blockText.slice(open + 1, pos - 1) });
    i = pos;
  }
  return rules;
}

function parseDeclarations(body) {
  const found = {};
  for (const decl of body.split(";")) {
    const idx = decl.indexOf(":");
    if (idx > 0) found[decl.slice(0, idx).trim()] = decl.slice(idx + 1).trim();
  }
  return found;
}

function createBrowserEnv({
  initialStored = null,
  osDark = false,
  storageGetterThrows = false,
  storageMethodsThrow = false,
} = {}) {
  const store = new Map();
  if (initialStored !== null) store.set("totaldrop.theme", initialStored);

  let metaContent = "light dark";
  const meta = {
    get content() { return metaContent; },
    set content(v) { metaContent = String(v); },
    getAttribute(name) { return name === "content" ? metaContent : null; },
    setAttribute(name, v) { if (name === "content") metaContent = String(v); },
  };

  let darkMode = osDark;
  const matchMediaListeners = [];
  const winListeners = new Map();
  const docListeners = new Map();
  const storageCalls = [];

  const storage = {
    getItem(k) {
      storageCalls.push(["get", k]);
      if (storageMethodsThrow) throw new Error("storage blocked");
      return store.has(k) ? store.get(k) : null;
    },
    setItem(k, v) {
      storageCalls.push(["set", k, v]);
      if (storageMethodsThrow) throw new Error("storage blocked");
      store.set(k, String(v));
    },
    removeItem(k) {
      storageCalls.push(["remove", k]);
      if (storageMethodsThrow) throw new Error("storage blocked");
      store.delete(k);
    },
    clear() {
      store.clear();
    },
  };

  const doc = {
    currentScript: null,
    querySelector(sel) {
      return sel === 'meta[name="color-scheme"]' ? meta : null;
    },
    addEventListener(type, fn) {
      if (!docListeners.has(type)) docListeners.set(type, []);
      docListeners.get(type).push(fn);
    },
  };
  Object.defineProperty(doc, "cookie", {
    get() { throw new Error("document.cookie must never be read"); },
    set() { throw new Error("document.cookie must never be written"); },
    configurable: true,
  });

  const w = {
    Intl,
    URL,
    document: doc,
    matchMedia(q) {
      return {
        media: q,
        get matches() {
          return q === "(prefers-color-scheme: dark)" ? darkMode : false;
        },
        addEventListener(type, fn) { matchMediaListeners.push({ q, type, fn }); },
        addListener(fn) { matchMediaListeners.push({ q, type: "change", fn }); },
      };
    },
    addEventListener(type, fn) {
      if (!winListeners.has(type)) winListeners.set(type, []);
      winListeners.get(type).push(fn);
    },
  };
  w.window = w;
  if (storageGetterThrows) {
    Object.defineProperty(w, "localStorage", {
      get() { throw new Error("SecurityError: localStorage unavailable"); },
      configurable: true,
    });
  } else {
    w.localStorage = storage;
  }

  vm.runInNewContext(langSource, w);

  const toggleButton = {
    closest(sel) { return sel === ".theme-toggle" ? toggleButton : null; },
  };
  const svgChild = {
    closest(sel) { return sel === ".theme-toggle" ? toggleButton : null; },
  };

  return {
    w,
    store,
    storageCalls,
    matchMediaListeners,
    getMeta: () => metaContent,
    setOsDark: (val) => { darkMode = val; },
    clickToggle: (target = toggleButton) => {
      for (const fn of docListeners.get("click") || []) fn({ target });
    },
    svgChild,
    dispatchWindow: (type, event) => {
      for (const fn of winListeners.get(type) || []) fn(event);
    },
  };
}

test('every HTML page declares <meta name="color-scheme" content="light dark"> before lang.js', () => {
  const pages = allBuiltPages();
  const expected = TAGS.length * PAGES.length + 2 + TAGS.length + newsPostPages.length;
  assert.equal(pages.length, expected, `expected all ${expected} built HTML documents`);
  for (const [label, html] of pages) {
    const { head } = splitParts(html, label);
    const metaMatch = /<meta name="color-scheme" content="light dark">/.exec(head);
    const langMatch = /<script src="\/lang\.js\?v=[0-9a-f]{10}"(?: data-redirect)?><\/script>/.exec(head);
    assert.ok(metaMatch, `${label}: color-scheme meta in <head>`);
    assert.ok(langMatch, `${label}: blocking lang.js in <head>`);
    assert.ok(metaMatch.index < langMatch.index, `${label}: color-scheme meta precedes lang.js`);
  }
});

test("blocking lang.js runs in <head> across all pages with data-redirect only on English addressed pages", () => {
  for (const page of PAGES) {
    const html = read(out, page);
    const { head, body } = splitParts(html, `dist/${page}`);
    const cssMatch = /<link rel="stylesheet" href="\/styles\.css\?v=[0-9a-f]{10}">/.exec(head);
    const langMatch = /<script src="\/lang\.js\?v=[0-9a-f]{10}" data-redirect><\/script>/.exec(head);
    assert.ok(cssMatch && langMatch && langMatch.index > cssMatch.index, `dist/${page}: head blocking lang.js with data-redirect after styles.css`);
    assert.equal((head.match(/<script\b/gi) || []).length, 1, `dist/${page}: single head script`);
    assert.ok(!body.includes("lang.js"), `dist/${page}: no body lang.js`);
  }

  for (const tag of others) {
    for (const page of PAGES) {
      const label = `dist/${tag}/${page}`;
      const html = read(out, tag, page);
      const { head, body } = splitParts(html, label);
      const cssMatch = /<link rel="stylesheet" href="\/styles\.css\?v=[0-9a-f]{10}">/.exec(head);
      const langMatch = /<script src="\/lang\.js\?v=[0-9a-f]{10}"><\/script>/.exec(head);
      assert.ok(cssMatch && langMatch && langMatch.index > cssMatch.index, `${label}: head blocking lang.js after styles.css`);
      assert.ok(!html.includes("data-redirect"), `${label}: no data-redirect`);
      assert.ok(!body.includes("lang.js"), `${label}: no body lang.js`);
    }
  }

  for (const single of ["r/index.html", "404.html"]) {
    const label = `dist/${single}`;
    const html = read(out, single);
    const { head, body } = splitParts(html, label);
    const cssMatch = /<link rel="stylesheet" href="\/styles\.css\?v=[0-9a-f]{10}">/.exec(head);
    const langMatch = /<script src="\/lang\.js\?v=[0-9a-f]{10}"><\/script>/.exec(head);
    assert.ok(cssMatch && langMatch && langMatch.index > cssMatch.index, `${label}: head blocking lang.js after styles.css`);
    assert.ok(!html.includes("data-redirect"), `${label}: no data-redirect`);
    assert.ok(!body.includes("lang.js"), `${label}: no body lang.js`);
    assert.match(body, /<script src="\/app\.js\?v=[0-9a-f]{10}" defer><\/script>/, `${label}: deferred app.js in <body>`);
  }

  for (const staticPage of [...privacyPages, ...newsPostPages]) {
    const label = `dist/${staticPage}`;
    const html = read(out, staticPage);
    const { head, body } = splitParts(html, label);
    const cssMatch = /<link rel="stylesheet" href="\/styles\.css\?v=[0-9a-f]{10}">/.exec(head);
    const langMatch = /<script src="\/lang\.js\?v=[0-9a-f]{10}"><\/script>/.exec(head);
    assert.ok(cssMatch && langMatch && langMatch.index > cssMatch.index, `${label}: head blocking lang.js after styles.css`);
    assert.equal((head.match(/<script\b/gi) || []).length, 1, `${label}: single head script`);
    assert.ok(!html.includes("data-redirect"), `${label}: no data-redirect on static page`);
    assert.ok(!body.includes("<script"), `${label}: no body scripts (no app.js) on static page`);
  }
});

test("strict CSP compliance: zero inline scripts, zero inline event handlers, zero inline style attributes", () => {
  const headers = read(pub, "_headers");
  assert.match(headers, /script-src 'self'/, "_headers enforces script-src 'self'");
  assert.match(headers, /style-src 'self'/, "_headers enforces style-src 'self'");

  const sourcePages = [
    ...PAGES.map((p) => [`public/${p}`, read(pub, p)]),
    ["public/r/index.html", read(pub, "r/index.html")],
    ["public/404.html", read(pub, "404.html")],
    ...privacyPages.map((p) => [`public/${p}`, read(pub, p)]),
    ...newsPostPages.map((p) => [`public/${p}`, read(pub, p)]),
  ];

  for (const [label, html] of [...sourcePages, ...allBuiltPages()]) {
    for (const m of html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)) {
      assert.match(m[1], /\bsrc="\/[^"]+"/, `${label}: external script only`);
      assert.equal(m[2], "", `${label}: empty script body`);
    }
    assert.doesNotMatch(html, /\sstyle="[^"]*"/i, `${label}: no inline style attributes`);
    assert.doesNotMatch(html, /\son[a-z]+=/i, `${label}: no inline event handler attributes`);
  }
});

test("lang.js loads safely in minimal Node vm sandboxes without document or localStorage", () => {
  const boxes = [
    { Intl },
    { Intl, document: { currentScript: null } },
    { Intl, document: { querySelector: () => null } },
  ];
  for (const box of boxes) {
    assert.doesNotThrow(() => vm.runInNewContext(langSource, box));
    assert.equal(box.TDLang.LANGUAGES.length, 35);
    assert.equal(box.TDTheme.KEY, "totaldrop.theme");
  }
});

test("head bootstrap applies stored theme before first paint, ignores invalid values, and never touches cookies", () => {
  assert.doesNotMatch(langSource, /\bcookie\b/i, "lang.js never references cookies");
  assert.doesNotMatch(appSource, /\bcookie\b/i, "app.js never references cookies");

  const cases = [
    [null, "light dark"],
    ["dark", "dark"],
    ["light", "light"],
    ["sepia", "light dark"],
    ["en", "light dark"],
    ["", "light dark"],
  ];
  for (const [stored, expected] of cases) {
    const env = createBrowserEnv({ initialStored: stored });
    assert.equal(env.getMeta(), expected, `stored=${JSON.stringify(stored)}`);
    const writes = env.storageCalls.filter(([op]) => op === "set" || op === "remove");
    assert.deepEqual(writes, [], `no storage mutations during bootstrap (stored=${JSON.stringify(stored)})`);
  }
});

test("two-state toggle clears localStorage on OS match and never retroactively clears on matchMedia change", () => {
  // 4-step scenario starting with OS light
  const env = createBrowserEnv({ osDark: false });
  assert.equal(env.matchMediaListeners.length, 0, "must not attach matchMedia change listeners");
  assert.equal(env.getMeta(), "light dark");

  // 1. User toggles -> dark differs from OS light, so dark is stored
  env.clickToggle();
  assert.equal(env.getMeta(), "dark");
  assert.equal(env.store.get("totaldrop.theme"), "dark");

  // 2. OS switches to dark -> pinned value stays kept (never retroactively cleared)
  env.setOsDark(true);
  assert.equal(env.getMeta(), "dark");
  assert.equal(env.store.get("totaldrop.theme"), "dark");

  // 3. OS switches back to light -> pinned value still kept
  env.setOsDark(false);
  assert.equal(env.getMeta(), "dark");
  assert.equal(env.store.get("totaldrop.theme"), "dark");

  // 4. User toggles -> target (light) matches OS light, so key is removed
  env.clickToggle();
  assert.equal(env.getMeta(), "light dark");
  assert.equal(env.store.has("totaldrop.theme"), false);
  assert.ok(env.storageCalls.some(([op, k]) => op === "remove" && k === "totaldrop.theme"));

  // Symmetric OS dark start + child SVG click delegation
  const darkEnv = createBrowserEnv({ osDark: true });
  darkEnv.clickToggle(darkEnv.svgChild);
  assert.equal(darkEnv.getMeta(), "light");
  assert.equal(darkEnv.store.get("totaldrop.theme"), "light");
  darkEnv.clickToggle(darkEnv.svgChild);
  assert.equal(darkEnv.getMeta(), "light dark");
  assert.equal(darkEnv.store.has("totaldrop.theme"), false);

  // Clicking after OS flips to match pinned scheme flips opposite of RENDERED scheme
  const flipEnv = createBrowserEnv({ initialStored: "dark", osDark: false });
  flipEnv.setOsDark(true);
  flipEnv.clickToggle();
  assert.equal(flipEnv.getMeta(), "light");
  assert.equal(flipEnv.store.get("totaldrop.theme"), "light");
});

test("storage events sync across tabs (including clear key===null) and pageshow only re-syncs on bfcache restore", () => {
  const env = createBrowserEnv({ osDark: false });
  env.dispatchWindow("storage", { key: "totaldrop.theme", newValue: "dark" });
  assert.equal(env.getMeta(), "dark");

  // Unrelated key is ignored
  env.dispatchWindow("storage", { key: "td-lang", newValue: "tr" });
  assert.equal(env.getMeta(), "dark");

  // Invalid value falls back to system
  env.dispatchWindow("storage", { key: "totaldrop.theme", newValue: "invalid" });
  assert.equal(env.getMeta(), "light dark");

  // Explicit dark, then null removal
  env.dispatchWindow("storage", { key: "totaldrop.theme", newValue: "dark" });
  assert.equal(env.getMeta(), "dark");
  env.dispatchWindow("storage", { key: "totaldrop.theme", newValue: null });
  assert.equal(env.getMeta(), "light dark");

  // localStorage.clear() emits key === null
  env.store.set("totaldrop.theme", "dark");
  env.w.TDTheme.sync();
  assert.equal(env.getMeta(), "dark");
  env.store.clear();
  env.dispatchWindow("storage", { key: null, newValue: null });
  assert.equal(env.getMeta(), "light dark");

  // pageshow: persisted === false must NOT clobber in-memory meta
  const bfEnv = createBrowserEnv({ osDark: false, storageMethodsThrow: true });
  bfEnv.clickToggle();
  assert.equal(bfEnv.getMeta(), "dark");
  bfEnv.dispatchWindow("pageshow", { persisted: false });
  assert.equal(bfEnv.getMeta(), "dark");

  // pageshow: persisted === true re-syncs from storage
  const bfEnv2 = createBrowserEnv({ osDark: false });
  assert.equal(bfEnv2.getMeta(), "light dark");
  bfEnv2.store.set("totaldrop.theme", "dark");
  bfEnv2.dispatchWindow("pageshow", { persisted: true });
  assert.equal(bfEnv2.getMeta(), "dark");
});

test("throwing localStorage degrades gracefully to in-memory toggle without exceptions", () => {
  for (const opts of [{ storageGetterThrows: true }, { storageMethodsThrow: true }]) {
    const env = createBrowserEnv({ osDark: false, ...opts });
    assert.equal(env.getMeta(), "light dark");
    assert.doesNotThrow(() => env.clickToggle());
    assert.equal(env.getMeta(), "dark");
    assert.doesNotThrow(() => env.clickToggle());
    assert.equal(env.getMeta(), "light dark");
  }
});

test("styles.css mirrors all Mineral light/dark tokens (incl. --bk-check) via :root:has(...) and hides toggle with scripting: none", () => {
  const cleanCss = stylesSource.replace(/\/\*[\s\S]*?\*\//g, "");
  const rules = collectRules(cleanCss);

  const findRule = (selector) => {
    const decls = {};
    for (const r of rules) {
      if (r.header === selector) Object.assign(decls, parseDeclarations(r.body));
    }
    return decls;
  };

  const baseRoot = findRule(":root");
  assert.equal(baseRoot["color-scheme"], "light dark");
  assert.match(baseRoot["--mono"] || "", /^"IBM Plex Mono",/);
  assert.equal(baseRoot["--bk-check"], "#FFFFFF");

  const darkMediaRules = rules
    .filter((r) => r.header.replace(/\s+/g, " ") === "@media (prefers-color-scheme: dark)")
    .flatMap((r) => collectRules(r.body));

  const darkMediaRoot = {};
  for (const r of darkMediaRules) {
    if (r.header === ":root") {
      Object.assign(darkMediaRoot, parseDeclarations(r.body));
    } else {
      assert.ok(
        r.header === ".theme-to-dark" || r.header === ".theme-to-light",
        `unexpected standalone dark media rule: ${r.header}`,
      );
    }
  }
  assert.equal(darkMediaRoot["--bk-check"], "#14161D");

  const hasDark = findRule(':root:has(> head > meta[name="color-scheme"][content="dark"])');
  const hasLight = findRule(':root:has(> head > meta[name="color-scheme"][content="light"])');
  assert.equal(hasDark["color-scheme"], "dark");
  assert.equal(hasLight["color-scheme"], "light");

  const darkTokens = Object.entries(darkMediaRoot).filter(([k]) => k.startsWith("--"));
  assert.ok(darkTokens.length >= 14, "expected at least 14 dark custom properties");
  for (const [token, darkVal] of darkTokens) {
    assert.equal(hasDark[token], darkVal, `:root:has(dark) mirrors ${token}`);
    assert.equal(hasLight[token], baseRoot[token], `:root:has(light) restores base ${token}`);
  }

  const toggleDecls = findRule(".theme-toggle");
  assert.equal(toggleDecls["min-width"], "44px");
  assert.equal(toggleDecls["min-height"], "44px");

  const noJsRules = rules
    .filter((r) => r.header.replace(/\s+/g, " ") === "@media (scripting: none)")
    .flatMap((r) => collectRules(r.body));
  const noJsToggle = noJsRules.find((r) => r.header === ".theme-toggle");
  assert.ok(noJsToggle && parseDeclarations(noJsToggle.body).display === "none", "@media (scripting: none) hides .theme-toggle");
  const noJsTablist = noJsRules.find((r) => r.header === '.tech-tabs [role="tablist"]');
  assert.ok(noJsTablist && parseDeclarations(noJsTablist.body).display === "none", "@media (scripting: none) hides .tech-tabs tablist");
  const noJsPanel = noJsRules.find((r) => r.header === '.tech-tabs [role="tabpanel"][hidden="until-found"]');
  assert.ok(noJsPanel && parseDeclarations(noJsPanel.body).display === "block", "@media (scripting: none) shows hidden=until-found panels");
  const noJsOsTablist = noJsRules.find((r) => r.header === '[data-os-tabs] > [role="tablist"]');
  assert.ok(noJsOsTablist && parseDeclarations(noJsOsTablist.body).display === "none", "@media (scripting: none) hides [data-os-tabs] tablist");
  const noJsOsPanel = noJsRules.find((r) => r.header === '[data-os-panel][hidden="until-found"]');
  assert.ok(noJsOsPanel && parseDeclarations(noJsOsPanel.body).display === "block", "@media (scripting: none) shows hidden=until-found OS panels");

  // Self-hosted IBM Plex Mono assets and REUSE.toml license annotation
  assert.match(stylesSource, /@font-face\s*\{\s*font-family:\s*"IBM Plex Mono"[^}]*font-weight:\s*400[^}]*ibm-plex-mono-latin-400-normal\.woff2/);
  assert.match(stylesSource, /@font-face\s*\{\s*font-family:\s*"IBM Plex Mono"[^}]*font-weight:\s*600[^}]*ibm-plex-mono-latin-600-normal\.woff2/);
  for (const file of [
    "fonts/ibm-plex-mono-latin-400-normal.woff2",
    "fonts/ibm-plex-mono-latin-600-normal.woff2",
    "fonts/LICENSE-ibm-plex-mono.txt",
  ]) {
    assert.ok(existsSync(join(pub, file)), `missing ${file}`);
  }
  const reuse = read(root, "REUSE.toml");
  assert.match(reuse, /site\/public\/fonts\/ibm-plex-mono-\*/);
  assert.match(reuse, /site\/public\/fonts\/LICENSE-ibm-plex-mono\.txt/);
});

test("every page carries an accessible .theme-toggle button with 35-language labels", () => {
  const dicts = {};
  for (const tag of TAGS) {
    const dict = JSON.parse(read(pub, "i18n", `${tag}.json`));
    assert.ok(typeof dict["theme.toDark"] === "string" && dict["theme.toDark"].length > 0, `${tag}.json: theme.toDark`);
    assert.ok(typeof dict["theme.toLight"] === "string" && dict["theme.toLight"].length > 0, `${tag}.json: theme.toLight`);
    dicts[tag] = dict;
  }

  const checkToggle = (html, label, { expectDataI18n, tag = "en" }) => {
    const header = /<header class="top">([\s\S]*?)<\/header>/.exec(html);
    assert.ok(header, `${label}: has <header class="top">`);
    const buttons = [...header[1].matchAll(/<button\b[^>]*class="theme-toggle"[^>]*>([\s\S]*?)<\/button>/g)];
    assert.equal(buttons.length, 1, `${label}: exactly one .theme-toggle button in header`);
    const openTag = buttons[0][0].slice(0, buttons[0][0].indexOf(">") + 1);
    const inner = buttons[0][1];
    assert.match(openTag, /\btype="button"/, `${label}: type="button"`);
    assert.doesNotMatch(openTag, /\baria-pressed=/, `${label}: no aria-pressed on action-label toggle`);
    assert.doesNotMatch(openTag, /\baria-label=/, `${label}: button named by visible inner span, not static aria-label`);
    assert.match(inner, /<span class="theme-to-dark"><svg\b[^>]*aria-hidden="true"[^>]*>[\s\S]*?<\/svg><span class="visually-hidden"[^>]*>[^<]+<\/span><\/span>/, `${label}: .theme-to-dark structure`);
    assert.match(inner, /<span class="theme-to-light"><svg\b[^>]*aria-hidden="true"[^>]*>[\s\S]*?<\/svg><span class="visually-hidden"[^>]*>[^<]+<\/span><\/span>/, `${label}: .theme-to-light structure`);
    if (expectDataI18n) {
      assert.match(inner, /data-i18n="theme\.toDark"/, `${label}: data-i18n="theme.toDark"`);
      assert.match(inner, /data-i18n="theme\.toLight"/, `${label}: data-i18n="theme.toLight"`);
    } else {
      assert.ok(inner.includes(dicts[tag]["theme.toDark"]), `${label}: translated theme.toDark text`);
      assert.ok(inner.includes(dicts[tag]["theme.toLight"]), `${label}: translated theme.toLight text`);
    }
  };

  for (const page of [...PAGES, "r/index.html", "404.html"]) {
    checkToggle(read(pub, page), `public/${page}`, { expectDataI18n: true });
  }
  for (const tag of others) {
    for (const page of PAGES) {
      checkToggle(read(out, tag, page), `dist/${tag}/${page}`, { expectDataI18n: false, tag });
    }
  }
  for (const tag of TAGS) {
    const file = tag === "en" ? "privacy.html" : `privacy/${tag}.html`;
    checkToggle(read(pub, file), `public/${file}`, { expectDataI18n: false, tag });
  }
  for (const post of newsPostPages) {
    checkToggle(read(pub, post), `public/${post}`, { expectDataI18n: false, tag: "en" });
  }
});

test("Mineral precision primitives keep inset focus rings on .cmd-box and element-level :lang() on .spec-strip dt", () => {
  const cleanCss = stylesSource.replace(/\/\*[\s\S]*?\*\//g, "");
  const rules = collectRules(cleanCss);
  const findRule = (selector) => {
    const decls = {};
    for (const r of rules) {
      if (r.header === selector) Object.assign(decls, parseDeclarations(r.body));
    }
    return decls;
  };

  const cmdCopyFocus = findRule(".cmd-head .copy:focus-visible");
  assert.equal(cmdCopyFocus["outline-offset"], "-3px", ".cmd-head .copy:focus-visible uses inset outline-offset");

  const cmdPreFocus = findRule(".cmd-box pre:focus-visible");
  assert.equal(cmdPreFocus["outline-offset"], "-3px", ".cmd-box pre:focus-visible uses inset outline-offset");
  assert.equal(cmdPreFocus["border-radius"], "0 0 calc(var(--r-box) - 1px) calc(var(--r-box) - 1px)", ".cmd-box pre:focus-visible follows inner bottom corners");

  const rtlSpecDt = findRule(".spec-strip dt:is(:lang(ar), :lang(fa), :lang(ur), :lang(ps))");
  assert.equal(rtlSpecDt["text-transform"], "none", ".spec-strip dt :lang() disables uppercase for Arabic-script locales");
  assert.equal(rtlSpecDt["letter-spacing"], "0", ".spec-strip dt :lang() disables letter-spacing for Arabic-script locales");
});

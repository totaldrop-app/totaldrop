// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The site's languages and how one is chosen (ADR 0008). Kept apart from
// app.js so CI can load it without a page (site/tools/check-i18n.mjs) and
// check it against l10n/status.json and l10n/tests/negotiation.json, the
// cases the apps' Rust negotiation passes too.
((root) => {
  "use strict";

  // Each language under its own name (never a flag), in tag order.
  const LANGUAGES = [
    ["ar", "العربية"],
    ["bn", "বাংলা"],
    ["cs", "Čeština"],
    ["da", "Dansk"],
    ["de", "Deutsch"],
    ["el", "Ελληνικά"],
    ["en", "English"],
    ["es", "Español"],
    ["fa", "فارسی"],
    ["fi", "Suomi"],
    ["fr", "Français"],
    ["he", "עברית"],
    ["hi", "हिन्दी"],
    ["hu", "Magyar"],
    ["id", "Bahasa Indonesia"],
    ["it", "Italiano"],
    ["ja", "日本語"],
    ["ko", "한국어"],
    ["ms", "Bahasa Melayu"],
    ["nb", "Norsk bokmål"],
    ["nl", "Nederlands"],
    ["pl", "Polski"],
    ["pt-BR", "Português (Brasil)"],
    ["pt-PT", "Português (Portugal)"],
    ["ro", "Română"],
    ["ru", "Русский"],
    ["sv", "Svenska"],
    ["sw", "Kiswahili"],
    ["th", "ไทย"],
    ["tr", "Türkçe"],
    ["uk", "Українська"],
    ["ur", "اردو"],
    ["vi", "Tiếng Việt"],
    ["zh-Hans", "简体中文"],
    ["zh-Hant", "繁體中文"]
  ];
  // Languages a native speaker has checked (l10n/status.json); every other
  // one shows a note that it is a draft.
  const REVIEWED = ["en", "tr"];

  // The best available language for the ordered preferences: the tag
  // itself, then the same language and script (so zh-HK finds zh-Hant, not
  // zh-Hans), preferring the same region; English when nothing fits.
  // Portuguese outside Brazil falls back to pt-PT, as in CLDR and the apps.
  function negotiate(prefs, available) {
    const tags = available || LANGUAGES.map((l) => l[0]);
    const script = (tag) => { try { return new Intl.Locale(tag).maximize(); } catch (e) { return null; } };
    for (let pref of prefs) {
      if (!pref) continue;
      // tr_TR, and Norwegian as Bokmål, as the apps read them.
      pref = String(pref).replace(/_/g, "-").replace(/^(no|nn)(?=-|$)/i, "nb");
      if (tags.includes(pref)) return pref;
      const p = script(pref);
      if (!p) continue;
      const same = tags.filter((tag) => {
        const a = script(tag);
        return a && a.language === p.language && a.script === p.script;
      });
      const exact = same.find((tag) => script(tag).region === p.region);
      if (exact) return exact;
      if (p.language === "pt" && p.region !== "BR" && same.includes("pt-PT")) return "pt-PT";
      if (same[0]) return same[0];
    }
    return "en";
  }

  // Where a page lives in each language (ADR 0021, #513): English at the
  // address it always had, every other language under /<tag>. These three
  // are used by the pages (app.js) and by the tool that writes the
  // translated pages (site/tools/build.mjs), so both agree.
  const TAGS = LANGUAGES.map((l) => l[0]);
  // The pages that have those addresses, by their data-page name (the home
  // page has none). /r and the 404 page keep a single address.
  const ADDRESSED = ["home", "download", "roadmap", "donate", "team", "brand"];
  // "/tr/roadmap/" is { tag: "tr", rest: "/roadmap/" }; "/roadmap/" is
  // English. A first part that is no language is part of the page's path.
  // Neither part ever starts with "//": as an address that would name
  // another site.
  const clean = (p) => String(p).replace(/^[/\\]+/, "/");
  function locate(pathname) {
    const path = clean(pathname);
    const m = /^\/([^/]+)(\/.*)$/.exec(path);
    if (m && m[1] !== "en" && TAGS.includes(m[1])) return { tag: m[1], rest: clean(m[2]) };
    return { tag: "en", rest: path };
  }
  // The address of the page `rest` in the language `tag`.
  function address(tag, rest) {
    return tag === "en" || !TAGS.includes(tag) ? rest : "/" + tag + rest;
  }
  // Where a visitor who opened `pathname` should be sent, or null to stay.
  // The address decides the language, so a translated address never moves;
  // an English one moves to the visitor's language unless they chose
  // English. The result is built only from the language list, never from
  // text in the address before the page's own path.
  function redirect(pathname, saved, prefs) {
    const here = locate(pathname);
    if (here.tag !== "en" || !here.rest.startsWith("/")) return null;
    const want = TAGS.includes(saved) ? saved : negotiate(prefs || []);
    return want === "en" ? null : address(want, here.rest);
  }

  // Read ?lang=<tag> and saved browser choice (td-lang), saving a valid
  // ?lang= when storage is writable. Shared with app.js so early redirect
  // and deferred page setup resolve the choice identically.
  function readChoice(search, env) {
    const rawSearch = search || "";
    let urlParams = null;
    let rawQueryLang = null;
    const URLCtor = (env && env.URL) || (typeof URL !== "undefined" ? URL : null);
    if (URLCtor) {
      try {
        urlParams = new URLCtor(rawSearch, "https://totaldrop.app").searchParams;
        rawQueryLang = urlParams.get("lang");
      } catch (e) { /* ignore malformed search strings */ }
    }
    const queryLang = rawQueryLang && TAGS.includes(rawQueryLang) ? rawQueryLang : null;
    let storage = null;
    try { storage = env && env.localStorage ? env.localStorage : null; } catch (e) { storage = null; }
    let storedLang = null;
    try { storedLang = storage ? storage.getItem("td-lang") : null; } catch (e) { storedLang = null; }
    let saved = storedLang && TAGS.includes(storedLang) ? storedLang : null;
    let keptStorage = saved !== null;
    if (queryLang) {
      try {
        if (storage) {
          storage.setItem("td-lang", queryLang);
          keptStorage = true;
        } else {
          keptStorage = false;
        }
      } catch (e) {
        keptStorage = false;
      }
      if (keptStorage) {
        saved = queryLang;
        urlParams.delete("lang");
      }
    }
    const cleanQs = urlParams ? urlParams.toString() : "";
    const effectiveSearch = queryLang && keptStorage ? (cleanQs ? "?" + cleanQs : "") : rawSearch;
    const chosen = queryLang || saved;
    return { queryLang, saved, keptStorage, effectiveSearch, chosen };
  }

  // First-visit redirect from an English address before <body> is painted
  // (ADR 0021, #554). Runs when loaded with `data-redirect` in <head>, and
  // leaves history.replaceState to app.js when staying on the page so
  // ?lang=en stays visible even when browser storage throws.
  function earlyRedirect(env) {
    const win = env || root;
    const loc = win && win.location;
    if (!loc || typeof loc.pathname !== "string" || typeof loc.replace !== "function") return null;
    const nav = win && win.navigator;
    const prefs = nav && nav.languages && nav.languages.length
      ? nav.languages
      : (nav && nav.language ? [nav.language] : []);
    const { effectiveSearch, chosen } = readChoice(loc.search, win);
    const to = redirect(loc.pathname, chosen, prefs);
    if (!to) return null;
    const target = to + effectiveSearch + (loc.hash || "");
    if (win === root && root.TDLang) root.TDLang.redirecting = true;
    loc.replace(target);
    return target;
  }

  // Manual color-scheme override (light | dark; key removed when matching OS).
  // Updates <meta name="color-scheme"> synchronously in <head> before first
  // paint (zero FOUC under strict CSP script-src 'self', zero cookies).
  const THEME_KEY = "totaldrop.theme";
  const VALID_THEMES = ["light", "dark"];

  function readStoredTheme(env) {
    const win = env || root;
    let storage = null;
    try { storage = win && win.localStorage ? win.localStorage : null; } catch (e) { storage = null; }
    let val = null;
    try { val = storage && typeof storage.getItem === "function" ? storage.getItem(THEME_KEY) : null; } catch (e) { val = null; }
    return VALID_THEMES.includes(val) ? val : null;
  }

  function themeMeta(env) {
    const win = env || root;
    const doc = (win && win.document) || (win === root && typeof document !== "undefined" ? document : null);
    if (!doc || typeof doc.querySelector !== "function") return null;
    return doc.querySelector('meta[name="color-scheme"]');
  }

  function systemTheme(env) {
    const win = env || root;
    try {
      if (win && typeof win.matchMedia === "function" && win.matchMedia("(prefers-color-scheme: dark)").matches) {
        return "dark";
      }
    } catch (e) { /* fall back to light when matchMedia is unavailable */ }
    return "light";
  }

  function setThemeMeta(value, env) {
    const meta = themeMeta(env);
    const content = VALID_THEMES.includes(value) ? value : "light dark";
    if (meta) {
      if (typeof meta.setAttribute === "function") meta.setAttribute("content", content);
      else meta.content = content;
    }
    return content;
  }

  function syncThemeFromStorage(env) {
    return setThemeMeta(readStoredTheme(env), env);
  }

  // Rendered scheme: explicit <meta> override if pinned, otherwise OS preference.
  // Reading from <meta> ensures clicking twice under blocked localStorage still
  // toggles back and forth in-memory for the current document.
  function renderedTheme(env) {
    const meta = themeMeta(env);
    const cur = meta
      ? (typeof meta.getAttribute === "function" ? meta.getAttribute("content") : meta.content)
      : null;
    if (VALID_THEMES.includes(cur)) return cur;
    return systemTheme(env);
  }

  // Two-state toggle: flips opposite of the rendered scheme; removes the stored
  // key whenever the target matches the current OS preference (never retroactively
  // cleared on matchMedia changes).
  function toggleTheme(env) {
    const win = env || root;
    const next = renderedTheme(win) === "dark" ? "light" : "dark";
    const sys = systemTheme(win);
    let storage = null;
    try { storage = win && win.localStorage ? win.localStorage : null; } catch (e) { storage = null; }
    if (next === sys) {
      try {
        if (storage && typeof storage.removeItem === "function") storage.removeItem(THEME_KEY);
      } catch (e) { /* storage blocked: still update document in-memory */ }
      return setThemeMeta(null, win);
    }
    try {
      if (storage && typeof storage.setItem === "function") storage.setItem(THEME_KEY, next);
    } catch (e) { /* storage blocked: still update document in-memory */ }
    return setThemeMeta(next, win);
  }

  // Opening splash (#987): homepage only (head script carries data-splash),
  // once per browser session, never with reduced motion and never while a
  // language redirect is pending. The session flag is written BEFORE the
  // splash shows, so a reload or Back never plays it twice; if
  // sessionStorage is missing or throws, the splash is skipped so
  // strict-privacy browsers never see it on every load.
  const SPLASH_KEY = "td_splash_seen";
  const SPLASH_ATTR = "data-splash";

  function splashGate(env) {
    const win = env || root;
    const doc = win && win.document;
    if (!doc || !doc.documentElement || typeof doc.documentElement.setAttribute !== "function") return false;
    if (root.TDLang && root.TDLang.redirecting) return false;
    const script = doc.currentScript;
    if (!script || typeof script.hasAttribute !== "function" || !script.hasAttribute(SPLASH_ATTR)) return false;
    try {
      if (typeof win.matchMedia === "function" && win.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        return false;
      }
      const store = win.sessionStorage;
      if (!store || typeof store.getItem !== "function" || typeof store.setItem !== "function") return false;
      if (store.getItem(SPLASH_KEY) === "1") return false;
      store.setItem(SPLASH_KEY, "1");
      if (store.getItem(SPLASH_KEY) !== "1") return false;
    } catch (e) {
      return false;
    }
    doc.documentElement.setAttribute(SPLASH_ATTR, "on");
    return true;
  }

  root.TDSplash = { KEY: SPLASH_KEY, ATTR: SPLASH_ATTR, gate: splashGate };

  root.TDTheme = {
    KEY: THEME_KEY,
    read: readStoredTheme,
    system: systemTheme,
    rendered: renderedTheme,
    apply: setThemeMeta,
    sync: syncThemeFromStorage,
    toggle: toggleTheme,
  };

  root.TDLang = {
    LANGUAGES,
    REVIEWED,
    ADDRESSED,
    redirecting: false,
    negotiate,
    locate,
    address,
    redirect,
    readChoice,
    earlyRedirect,
  };

  if (typeof document !== "undefined" && document) {
    syncThemeFromStorage(root);
    if (typeof document.addEventListener === "function") {
      document.addEventListener("click", (e) => {
        const target = e && e.target;
        const btn = target && typeof target.closest === "function" ? target.closest(".theme-toggle") : null;
        if (!btn) return;
        toggleTheme(root);
      });
    }
    if (
      document.currentScript &&
      typeof document.currentScript.hasAttribute === "function" &&
      document.currentScript.hasAttribute("data-redirect")
    ) {
      earlyRedirect(root);
    }
    splashGate(root);
  }

  if (typeof root.addEventListener === "function") {
    root.addEventListener("storage", (e) => {
      if (!e || e.key === null) {
        syncThemeFromStorage(root);
      } else if (e.key === THEME_KEY) {
        setThemeMeta(VALID_THEMES.includes(e.newValue) ? e.newValue : null, root);
      }
    });
    // Re-sync after bfcache restore (e.g. Back after toggling on /privacy),
    // but NOT on initial pageshow (persisted === false) so fast toggles under
    // blocked localStorage are never clobbered.
    root.addEventListener("pageshow", (e) => {
      if (e && e.persisted) syncThemeFromStorage(root);
    });
  }
})(typeof window !== "undefined" ? window : globalThis);

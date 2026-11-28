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

  if (
    typeof document !== "undefined" &&
    document &&
    document.currentScript &&
    typeof document.currentScript.hasAttribute === "function" &&
    document.currentScript.hasAttribute("data-redirect")
  ) {
    earlyRedirect(root);
  }
})(typeof window !== "undefined" ? window : globalThis);

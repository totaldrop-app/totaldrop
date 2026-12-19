// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

((root) => {
  "use strict";

  const ANDROID_PACKAGE = "app.totaldrop";
  // Blink and Gecko freeze navigator.platform to "Linux armv81" on Android
  // even when "Desktop site" (on by default on Android tablets) rewrites the
  // UA and userAgentData.platform to Linux; desktop Linux never reports "81".
  // Intent pinning was device-checked in Chrome 83.0.4103.106 and Firefox
  // 160.0 (Android 11 API 30 x86_64 emulator); the "Linux armv81" fallback is
  // covered by unit tests and unverified on physical ARM Android hardware (if
  // detection misses, receiveHref falls back to totaldrop://).
  function isAndroid(nav) {
    const hint = (nav && nav.userAgentData && nav.userAgentData.platform) || "";
    const ua = (nav && nav.userAgent) || "";
    const plat = (nav && nav.platform) || "";
    return /^android$/i.test(hint) || /android/i.test(ua) || /^linux armv81$/i.test(plat);
  }
  // On Android, an intent:// URL names our package so no other app that
  // declared totaldrop:// can claim the transfer code (#507). Elsewhere
  // (Linux registers totaldrop:// in its desktop file) the plain scheme stays.
  function receiveHref(code, nav) {
    const encoded = encodeURIComponent(code);
    return isAndroid(nav)
      ? "intent://r/" + encoded + "#Intent;scheme=totaldrop;package=" + ANDROID_PACKAGE + ";end"
      : "totaldrop://r/" + encoded;
  }
  // Exposed solely for site/tools/test-receive-link.mjs; unused by page scripts.
  root.TDApp = { ANDROID_PACKAGE, isAndroid, receiveHref };
  if (typeof document === "undefined") return;

  // Interface language (ADR 0008, ADR 0021). The choice follows the
  // browser's languages and can be changed with the picker; it is
  // remembered only in this browser.
  // Most pages have an address in every language (/tr/, /ar/roadmap/),
  // written by site/tools/build.mjs: there the address decides the language
  // and the text is already in the page. /r and the 404 page keep a single
  // address: English is the page itself and the other languages come from
  // /i18n/<tag>.json on this same domain.
  // The languages, which are reviewed, and how one is chosen: lang.js.
  // If lang.js did not load, the page stays in English and the rest
  // (downloads, copy buttons, /r) still works.
  const { LANGUAGES, REVIEWED, negotiate } = root.TDLang
    || { LANGUAGES: [["en", "English"]], REVIEWED: ["en"], negotiate: () => "en" };
  // Right to left: languages whose likely script is one of these (the
  // same rule as msg.js).
  const RTL_SCRIPTS = ["Arab", "Hebr", "Thaa", "Syrc", "Nkoo", "Adlm", "Rohg", "Mand", "Samr"];
  const isRtl = (tag) => {
    try { return RTL_SCRIPTS.includes(new Intl.Locale(tag).maximize().script); } catch (e) { return false; }
  };
  const TAGS = LANGUAGES.map((l) => l[0]);
  const isTag = (v) => Boolean(v && window.TDLang && TAGS.includes(v));
  const PAGE = document.body.dataset.page || "home";
  const store = {
    set(v) { try { localStorage.setItem("td-lang", v); return true; } catch (e) { return false; } }
  };
  const prefs = navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language];
  // Where this page is among its languages, or null on /r and the 404 page
  // (and when lang.js did not load: the page then stays as it was sent).
  const HERE = window.TDLang && window.TDLang.ADDRESSED.includes(PAGE) ? window.TDLang.locate(location.pathname) : null;
  const currentHost = location.hostname
    || (PAGE === "download" && !(HERE && HERE.rest === "/download/") ? "download.totaldrop.app" : "totaldrop.app");

  const { queryLang, keptStorage, effectiveSearch, chosen } =
    window.TDLang && typeof window.TDLang.readChoice === "function"
      ? window.TDLang.readChoice(location.search, window)
      : { queryLang: null, keptStorage: false, effectiveSearch: location.search, chosen: null };

  // A visitor on an English address whose language is another one, and who
  // has not chosen English, goes to that language's address. The part
  // after "#" goes along and is never sent to the server. On the six
  // English addressed pages, lang.js already runs this check in <head>
  // before <body> is painted (#554); keeping it here handles fallback
  // loads and cleans ?lang= after staying on the page.
  if (HERE) {
    if (window.TDLang && window.TDLang.redirecting) return;
    const to = window.TDLang.redirect(location.pathname, chosen, prefs);
    if (to) { location.replace(to + effectiveSearch + location.hash); return; }
    if (queryLang && keptStorage && window.history && typeof window.history.replaceState === "function") {
      window.history.replaceState(null, "", location.pathname + effectiveSearch + location.hash);
    }
  } else if (queryLang && keptStorage && window.history && typeof window.history.replaceState === "function") {
    window.history.replaceState(null, "", location.pathname + effectiveSearch + location.hash);
  }

  // Carry an explicit language choice across the two host names (localStorage
  // is per origin, ADR 0021), and across same-host pages too when storage is
  // unavailable. Captured once so show() can re-sync links on /r and 404.html.
  const candidateLinks = [];
  if (window.TDLang) {
    const paths = window.TDLang.ADDRESSED.map((p) => (p === "home" ? "/" : "/" + p + "/"));
    document.querySelectorAll("a[href]").forEach((a) => {
      if (a.hasAttribute("hreflang")) return;
      const href = a.getAttribute("href");
      const m = /^(https:\/\/(?:download\.)?totaldrop\.app)?(\/[^#?]*)?(#.*)?$/.exec(href);
      if (!m || (m[1] === undefined && m[2] === undefined)) return;
      const linkHost = m[1] ? m[1].slice("https://".length) : currentHost;
      const loc = window.TDLang.locate(m[2] || "/");
      const addressed = linkHost === "download.totaldrop.app" ? loc.rest === "/" : paths.includes(loc.rest);
      if (!addressed) return;
      candidateLinks.push({
        el: a,
        orig: href,
        prefix: m[1] || "",
        rest: loc.rest,
        hash: m[3] || "",
        crossHost: linkHost !== currentHost,
      });
    });
  }
  function syncChosenLinks(lang, storageOk) {
    candidateLinks.forEach((item) => {
      if (!isTag(lang)) {
        item.el.setAttribute("href", item.orig);
      } else if (item.crossHost || (!storageOk && (!HERE || lang === "en"))) {
        item.el.setAttribute("href", item.prefix + window.TDLang.address(lang, item.rest) + "?lang=" + lang + item.hash);
      } else {
        item.el.setAttribute("href", HERE ? item.orig : item.prefix + window.TDLang.address(lang, item.rest) + item.hash);
      }
    });
  }
  if (chosen && (!HERE || HERE.tag === chosen)) syncChosenLinks(chosen, keptStorage);

  const nodes = Array.from(document.querySelectorAll("[data-i18n]"));
  const descTag = document.querySelector('meta[name="description"]');
  const EN = {};
  nodes.forEach((el) => { EN[el.dataset.i18n] = el.textContent; });
  // Accessible names (aria-label) translate the same way, by key.
  const labelled = Array.from(document.querySelectorAll("[data-i18n-label][aria-label]:not(#lang-select)"));
  labelled.forEach((el) => { EN[el.dataset.i18nLabel] = el.getAttribute("aria-label"); });
  EN["meta." + PAGE + ".title"] = document.title;
  if (descTag) EN["meta." + PAGE + ".desc"] = descTag.getAttribute("content");
  // On a translated page the build wrote this in the page's language.
  EN["dl.copied"] = document.body.dataset.copied || "Copied";
  EN["r.copied"] = "Copied";
  EN["lang.label"] = "Language";
  EN["lang.draft"] = "This translation is a draft and is being reviewed.";
  let dict = EN;
  // An empty or missing translation falls back to English.
  const has = (d, key) => typeof d[key] === "string" && d[key] !== "";
  const t = (key) => (has(dict, key) ? dict[key] : EN[key]);

  const picker = document.getElementById("lang-select");
  const jump = document.querySelector(".lang-jump");
  // The draft note opens the main content, so it is read (and found by
  // landmark navigation) before the translated text. A page with its own
  // address already carries it.
  let note = null;
  const main = document.getElementById("main");
  if (main && !HERE) {
    note = document.createElement("p");
    note.className = "lang-note";
    note.setAttribute("role", "note");
    note.hidden = true;
    main.prepend(note);
  }

  // The privacy policy has a page in every language (/privacy/<tag>, #207);
  // its links follow the language shown.
  const privacyLinks = Array.from(document.querySelectorAll('a[href="/privacy"], a[href="https://totaldrop.app/privacy"]'))
    .map((a) => [a, a.getAttribute("href")]);

  function apply(tag, d) {
    dict = d;
    privacyLinks.forEach(([a, base]) => {
      if (tag === "en") { a.setAttribute("href", base); a.removeAttribute("hreflang"); } else { a.setAttribute("href", base + "/" + tag); a.hreflang = tag; }
    });
    nodes.forEach((el) => {
      const key = el.dataset.copiedKey || el.dataset.i18n;
      const translated = tag === "en" || has(d, key);
      const text = t(key);
      if (typeof text === "string") el.textContent = text;
      // English shown inside another language keeps its own language and
      // direction, for screen readers and punctuation.
      if (translated) { el.removeAttribute("lang"); el.removeAttribute("dir"); } else { el.lang = "en"; el.dir = "ltr"; }
    });
    labelled.forEach((el) => {
      const key = el.dataset.i18nLabel;
      const translated = tag === "en" || has(d, key);
      const label = t(key);
      if (typeof label === "string") {
        el.setAttribute("aria-label", label);
        if (el.getAttribute("alt")) el.setAttribute("alt", label);
      }
      if (el.tagName === "IMG") {
        if (translated) { el.removeAttribute("lang"); el.removeAttribute("dir"); } else { el.lang = "en"; el.dir = "ltr"; }
      }
    });
    document.documentElement.lang = tag;
    document.documentElement.dir = isRtl(tag) ? "rtl" : "ltr";
    document.title = t("meta." + PAGE + ".title");
    if (descTag) descTag.setAttribute("content", t("meta." + PAGE + ".desc"));
    if (note) {
      note.hidden = REVIEWED.includes(tag);
      note.textContent = note.hidden ? "" : t("lang.draft");
      // In English only when this language lacks the note.
      if (note.hidden || has(d, "lang.draft")) { note.removeAttribute("lang"); note.removeAttribute("dir"); } else { note.lang = "en"; note.dir = "ltr"; }
    }
    if (picker) {
      picker.value = tag;
      picker.setAttribute("aria-label", t("lang.label"));
    }
  }

  // Only the latest choice is applied, however the downloads finish; the
  // choice is saved once its language has loaded.
  let request = 0;
  const reducedMotion = window.matchMedia ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
  async function show(tag, { save = false, animate = false } = {}) {
    const mine = ++request;
    let d = EN;
    if (tag !== "en") {
      try {
        const res = await fetch("/i18n/" + tag + ".json", { credentials: "omit" });
        if (!res.ok) throw new Error(String(res.status));
        d = await res.json();
      } catch (e) {
        // Could not load it: show English and remember nothing.
        tag = "en";
        d = EN;
        save = false;
      }
    }
    if (mine !== request) return;
    if (save) {
      const savedOk = store.set(tag);
      syncChosenLinks(tag, savedOk);
    }
    if (animate && !(reducedMotion && reducedMotion.matches) && document.startViewTransition) document.startViewTransition(() => apply(tag, d));
    else apply(tag, d);
  }

  if (picker && window.TDLang) {
    LANGUAGES.forEach(([tag, name]) => {
      const o = document.createElement("option");
      o.value = tag;
      o.lang = tag;
      o.textContent = name;
      picker.append(o);
    });
    if (jump) jump.hidden = true;
    picker.hidden = false;
    picker.addEventListener("change", () => {
      if (!HERE) return show(picker.value, { save: true, animate: true });
      // The same page, and the same part of it, in the chosen language.
      // When storage throws, ?lang=en carries an English choice to the next page.
      const kept = store.set(picker.value);
      const params = new URL(location.search || "", "https://totaldrop.app").searchParams;
      if (!kept && picker.value === "en") params.set("lang", "en");
      else params.delete("lang");
      const qs = params.toString();
      location.assign(window.TDLang.address(picker.value, HERE.rest) + (qs ? "?" + qs : "") + location.hash);
    });
  }

  if (window.TDLang) {
    const baseOrigin = location.origin || ("https://" + currentHost);
    document.querySelectorAll("#languages a[hreflang]").forEach((a) => {
      a.addEventListener("click", (e) => {
        if (e && (e.defaultPrevented || (typeof e.button === "number" && e.button !== 0) || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey)) return;
        const tag = a.getAttribute("hreflang");
        if (!isTag(tag)) return;
        const kept = store.set(tag);
        const rawHref = a.getAttribute("href");
        const target = new URL(rawHref, baseOrigin);
        const crossHost = target.hostname !== currentHost;
        if ((!kept && tag === "en") || crossHost) {
          target.searchParams.set("lang", tag);
          if (e && typeof e.preventDefault === "function") e.preventDefault();
          location.assign(rawHref.startsWith("https://") ? target.toString() : target.pathname + target.search + target.hash);
        }
      });
    });
  }

  if (HERE) {
    // Also when the browser brings this page back from its history.
    const here = () => { if (picker) picker.value = HERE.tag; };
    here();
    window.addEventListener("pageshow", here);
  } else {
    const pathTag = window.TDLang ? window.TDLang.locate(location.pathname).tag : "en";
    const initial = pathTag !== "en" ? pathTag : (LANGUAGES.some((l) => l[0] === chosen) ? chosen : negotiate(prefs));
    if (picker) picker.value = initial;
    if (initial !== "en") show(initial);
  }

  // Copy feedback: keep the button enabled, revert its label after a short
  // pause, and announce repeated copies reliably in VoiceOver.
  const copyTimers = new WeakMap();
  let copyStatus = null;
  let lastAnnouncement = "";
  let announceSeq = 0;
  function syncNodeLang(el, key) {
    const tag = document.documentElement.lang || "en";
    if (tag === "en" || has(dict, key)) { el.removeAttribute("lang"); el.removeAttribute("dir"); }
    else { el.lang = "en"; el.dir = "ltr"; }
  }
  function reportCopy(button, copiedKey) {
    if (!copyStatus) {
      copyStatus = document.createElement("p");
      copyStatus.className = "visually-hidden";
      copyStatus.setAttribute("role", "status");
      copyStatus.setAttribute("aria-live", "polite");
      document.body.append(copyStatus);
    }
    clearTimeout(copyTimers.get(button));
    const seq = ++announceSeq;
    button.dataset.copiedKey = copiedKey;
    button.setAttribute("data-copied", "");
    const label = t(copiedKey);
    button.textContent = label;
    syncNodeLang(button, copiedKey);
    let message = label;
    if (message === lastAnnouncement) message += "\u00a0";
    lastAnnouncement = message;
    copyStatus.textContent = "";
    requestAnimationFrame(() => { if (copyStatus && seq === announceSeq) copyStatus.textContent = message; });
    copyTimers.set(button, setTimeout(() => {
      delete button.dataset.copiedKey;
      button.removeAttribute("data-copied");
      const restKey = button.dataset.i18n;
      if (restKey) {
        button.textContent = t(restKey);
        syncNodeLang(button, restKey);
      }
      if (copyStatus && seq === announceSeq) copyStatus.textContent = "";
    }, 2000));
  }

  // Reusable WAI-ARIA tabs controller ([data-tabs] and [data-os-tabs]):
  // selection follows focus, RTL-aware arrow keys, hidden="until-found" +
  // beforematch sync, and inline jumpers.
  const tabControllers = new Map();
  function wireTabs(group, panelSelector) {
    const list = group.querySelector(':scope > [role="tablist"]') || group.querySelector('[role="tablist"]');
    if (!list) return null;
    const tabs = Array.from(list.querySelectorAll('[role="tab"]'));
    const matchPanel = (el) => (typeof el.matches === "function" ? el.matches(panelSelector) : el.getAttribute("role") === "tabpanel");
    const panels = Array.from(group.children).filter(matchPanel);
    if (!tabs.length || !panels.length) return null;
    const listeners = [];
    function activate(tab, { focus = false, scroll = true } = {}) {
      if (!tab || !tabs.includes(tab)) return;
      tabs.forEach((item) => {
        const selected = item === tab;
        item.setAttribute("aria-selected", selected ? "true" : "false");
        item.tabIndex = selected ? 0 : -1;
      });
      panels.forEach((panel) => {
        const match = panel.getAttribute("aria-labelledby") === tab.id;
        panel.hidden = match ? false : "until-found";
      });
      if (scroll && typeof tab.scrollIntoView === "function") {
        try { tab.scrollIntoView({ block: "nearest", inline: "nearest", container: "nearest" }); }
        catch (e) { tab.scrollIntoView({ block: "nearest", inline: "nearest" }); }
      }
      if (focus) tab.focus();
      listeners.forEach((fn) => fn(tab));
    }
    const ctrl = {
      tabs,
      panels,
      activate,
      current: () => tabs.find((item) => item.getAttribute("aria-selected") === "true") || tabs[0],
      onChange: (fn) => listeners.push(fn),
    };
    tabControllers.set(group, ctrl);
    tabs.forEach((tab) => {
      tabControllers.set(tab, ctrl);
      tab.addEventListener("click", () => activate(tab, { focus: false, scroll: true }));
    });
    list.addEventListener("keydown", (e) => {
      const i = tabs.indexOf(document.activeElement);
      if (i < 0) return;
      const rtl = document.documentElement.dir === "rtl";
      let next = -1;
      if (e.key === "ArrowRight") next = (i + (rtl ? -1 : 1) + tabs.length) % tabs.length;
      else if (e.key === "ArrowLeft") next = (i + (rtl ? 1 : -1) + tabs.length) % tabs.length;
      else if (e.key === "Home") next = 0;
      else if (e.key === "End") next = tabs.length - 1;
      if (next < 0) return;
      e.preventDefault();
      activate(tabs[next], { focus: true, scroll: true });
    });
    group.addEventListener("beforematch", (e) => {
      const target = e.target;
      const panel = target && typeof target.closest === "function" ? target.closest(panelSelector) : null;
      if (!panel || !panels.includes(panel)) return;
      const tab = tabs.find((item) => item.id === panel.getAttribute("aria-labelledby"));
      if (tab) activate(tab, { focus: false, scroll: false });
    });
    return ctrl;
  }

  document.querySelectorAll("[data-tabs]").forEach((group) => wireTabs(group, '[role="tabpanel"]'));

  const osTabsGroup = document.querySelector("[data-os-tabs]");
  const osCtrl = osTabsGroup ? wireTabs(osTabsGroup, "[data-os-panel]") : null;

  // Download page: mark the card for the device in hand in place (zero CLS, #734/#788)
  // and activate the matching OS console tab (unless an explicit URL hash chooses one).
  const cards = document.querySelectorAll("[data-platform]");
  let detectedPlatform = "";
  if (cards.length) {
    const ua = navigator.userAgent || "";
    const hint = (navigator.userAgentData && navigator.userAgentData.platform) || "";
    detectedPlatform = isAndroid(navigator) ? "android"
      : /iphone|ipad|ipod/i.test(ua) ? "ios"
      : /mac/i.test(hint || ua) ? "macos"
      : /win/i.test(hint || ua) ? "windows"
      : /linux|cros/i.test(hint || ua) ? "linux" : "";
    const mine = document.querySelector('[data-platform="' + detectedPlatform + '"]');
    if (mine) {
      mine.classList.add("is-yours");
      // Where the desktop app is still planned, highlight the CLI card in place.
      const cli = document.querySelector('[data-platform="cli"]');
      if (cli && ["macos", "windows"].includes(detectedPlatform)) cli.classList.add("is-yours");
    }
  }

  if (osCtrl) {
    const hashMap = {
      "#linux": "linux",
      "#android": "android",
      "#cli": "cli",
      "#soon": "soon",
      "#dl-soon": "soon",
      "#windows": "soon",
      "#macos": "soon",
      "#ios": "soon",
    };
    function activateOsKey(key) {
      const tab = osCtrl.tabs.find((item) => item.dataset && item.dataset.osTab === key);
      if (tab) osCtrl.activate(tab, { focus: false, scroll: false });
    }
    function pickOsFromHashOrDevice() {
      const hashTarget = hashMap[(location.hash || "").toLowerCase()];
      const key = hashTarget
        || (detectedPlatform === "android" ? "android"
          : ["windows", "macos"].includes(detectedPlatform) ? "cli"
          : detectedPlatform === "ios" ? "soon"
          : "linux");
      activateOsKey(key);
    }
    pickOsFromHashOrDevice();
    window.addEventListener("hashchange", () => {
      const hashTarget = hashMap[(location.hash || "").toLowerCase()];
      if (hashTarget) activateOsKey(hashTarget);
    });
  }

  // Open the collapsible 35-language directory when jumping to #languages.
  const langDetails = document.querySelector("#languages details");
  if (langDetails) {
    const syncLangOpen = () => { if (location.hash === "#languages") langDetails.open = true; };
    syncLangOpen();
    window.addEventListener("hashchange", syncLangOpen);
    document.querySelectorAll('a[href="#languages"]').forEach((a) => {
      a.addEventListener("click", () => { langDetails.open = true; });
    });
  }

  // Mobile header disclosure menu: close cleanly on Escape or outside click.
  const navMenu = document.querySelector("details.nav-menu");
  if (navMenu && typeof document.addEventListener === "function") {
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && navMenu.open) {
        navMenu.open = false;
        const summary = navMenu.querySelector("summary");
        if (summary && typeof summary.focus === "function") summary.focus();
      }
    });
    document.addEventListener("click", (e) => {
      if (navMenu.open && e.target && typeof navMenu.contains === "function" && !navMenu.contains(e.target)) {
        navMenu.open = false;
      }
    });
    navMenu.querySelectorAll("a").forEach((a) => {
      a.addEventListener("click", () => { navMenu.open = false; });
    });
  }

  document.querySelectorAll("[data-tab-target]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = document.getElementById(btn.dataset.tabTarget);
      const ctrl = tab && tabControllers.get(tab);
      if (ctrl) ctrl.activate(tab, { focus: true, scroll: true });
    });
  });

  // Guided Linux installation hub (/download/, #788): architecture radiogroup
  // + dynamic command hydration from the seven canonical release links.
  const linuxHub = document.querySelector("[data-linux-hub]");
  if (linuxHub) {
    const tabsEl = linuxHub.querySelector("[data-tabs]");
    const tabsCtrl = tabsEl ? tabControllers.get(tabsEl) : null;
    const archGroup = linuxHub.querySelector("[data-arch-group]");
    const radios = archGroup ? Array.from(archGroup.querySelectorAll('[role="radio"]')) : [];
    const archSlots = Array.from(linuxHub.querySelectorAll("[data-arch-slot]"));
    const releaseRe = /^https:\/\/github\.com\/totaldrop-app\/totaldrop\/releases\/download\/(linux-v([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?))\/([A-Za-z0-9._-]+)$/;
    const slotDefs = [
      { id: "arch-x64", key: "dl.linux.arch", kind: "pacman" },
      { id: "deb-x64", key: "dl.linux.deb", kind: "apt" },
      { id: "deb-arm64", key: "dl.linux.deb.arm", kind: "apt" },
      { id: "rpm-x64", key: "dl.linux.rpm", kind: "dnf" },
      { id: "rpm-arm64", key: "dl.linux.rpm.arm", kind: "dnf" },
      { id: "flatpak-x64", key: "dl.linux.flatpak", kind: "flatpak" },
      { id: "flatpak-arm64", key: "dl.linux.flatpak.arm", kind: "flatpak" },
    ];
    const CURL_HTTPS = "curl --proto '=https' --tlsv1.2 -fLO ";
    const FLATHUB_ADD = "flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo";
    const FLATHUB_RUN = "flatpak run app.totaldrop.TotalDrop";
    const slotInfo = new Map();
    let releaseVersion = "";
    let releaseBase = "";

    function setBoxCmd(box, displayText, copyText) {
      if (!box) return;
      const code = box.querySelector("code");
      const btn = box.querySelector("button[data-copy]");
      if (code) code.textContent = displayText;
      if (btn) btn.dataset.copy = copyText;
    }

    function shaVerifyCmd(file) {
      return "awk -v f=" + file + " '$2 == f' SHA256SUMS | sha256sum -c -";
    }

    slotDefs.forEach(({ id, key, kind }) => {
      const link = linuxHub.querySelector('a[data-i18n="' + key + '"]');
      const href = link ? link.getAttribute("href") : "";
      const m = releaseRe.exec(href || "");
      if (!m) return;
      const tag = m[1];
      const version = m[2];
      const file = m[3];
      const base = "https://github.com/totaldrop-app/totaldrop/releases/download/" + tag;
      releaseVersion = releaseVersion || version;
      releaseBase = releaseBase || base;
      slotInfo.set(id, { tag, version, file, url: href, base, kind });

      let displayCmd = "";
      let copyCmd = "";
      let localInstall = "";
      if (kind === "pacman") {
        displayCmd = copyCmd = "sudo pacman -U ~/Downloads/" + file;
        localInstall = "sudo pacman -U ./" + file;
      } else if (kind === "apt") {
        displayCmd = copyCmd = "sudo apt install ~/Downloads/" + file;
        localInstall = "sudo apt install ./" + file;
      } else if (kind === "dnf") {
        displayCmd = copyCmd = "sudo dnf install ~/Downloads/" + file;
        localInstall = "sudo dnf install ./" + file;
      } else if (kind === "flatpak") {
        displayCmd = FLATHUB_ADD + " && \\\n  flatpak install --user ~/Downloads/" + file + " && \\\n  " + FLATHUB_RUN;
        copyCmd = FLATHUB_ADD + " && flatpak install --user ~/Downloads/" + file + " && " + FLATHUB_RUN;
        localInstall = FLATHUB_ADD + " && flatpak install --user ./" + file + " && " + FLATHUB_RUN;
      }
      setBoxCmd(linuxHub.querySelector('[data-slot-cmd="' + id + '"]'), displayCmd, copyCmd);

      const shaCheck = shaVerifyCmd(file);
      const oneDisplay = kind === "flatpak"
        ? CURL_HTTPS + href + " && \\\n  " + CURL_HTTPS + base + "/SHA256SUMS && \\\n  " + shaCheck + " && \\\n  " + FLATHUB_ADD + " && \\\n  flatpak install --user ./" + file + " && \\\n  " + FLATHUB_RUN
        : CURL_HTTPS + href + " && \\\n  " + CURL_HTTPS + base + "/SHA256SUMS && \\\n  " + shaCheck + " && \\\n  " + localInstall;
      const oneCopy = CURL_HTTPS + href + " && " + CURL_HTTPS + base + "/SHA256SUMS && " + shaCheck + " && " + localInstall;
      const oneBox = linuxHub.querySelector('[data-slot-oneline="' + id + '"]');
      setBoxCmd(oneBox, oneDisplay, oneCopy);
      const oneDetails = oneBox && typeof oneBox.closest === "function" ? oneBox.closest("details") : null;
      if (oneDetails && oneDisplay) oneDetails.hidden = false;
    });

    if (releaseVersion) {
      document.querySelectorAll("[data-linux-version]").forEach((el) => { el.textContent = releaseVersion; });
    }

    let activeArch = "x64";
    function updateVerify() {
      const tab = tabsCtrl ? tabsCtrl.current() : null;
      const distro = (tab && tab.dataset.distro) || "arch";
      const info = slotInfo.get(distro + "-" + activeArch) || slotInfo.get("flatpak-" + activeArch) || slotInfo.get("arch-x64");
      if (!info) return;
      const bundle = "totaldrop-linux-" + info.version + ".sigstore.json";
      const shaCheck = shaVerifyCmd(info.file);
      const shaCmd = "cd ~/Downloads && " + CURL_HTTPS + info.base + "/SHA256SUMS && " + shaCheck;
      const shaDisp = "cd ~/Downloads && \\\n  " + CURL_HTTPS + info.base + "/SHA256SUMS && \\\n  " + shaCheck;
      const attestCmd = "gh attestation verify ~/Downloads/" + info.file + " --repo totaldrop-app/totaldrop";
      const bundleCmd = "cd ~/Downloads && " + CURL_HTTPS + info.base + "/" + bundle + " && gh attestation verify " + info.file + " --repo totaldrop-app/totaldrop --bundle " + bundle;
      const bundleDisp = "cd ~/Downloads && \\\n  " + CURL_HTTPS + info.base + "/" + bundle + " && \\\n  gh attestation verify " + info.file + " --repo totaldrop-app/totaldrop --bundle " + bundle;
      setBoxCmd(linuxHub.querySelector('[data-verify-cmd="sha"]'), shaDisp, shaCmd);
      setBoxCmd(linuxHub.querySelector('[data-verify-cmd="attest"]'), attestCmd, attestCmd);
      setBoxCmd(linuxHub.querySelector('[data-verify-cmd="bundle"]'), bundleDisp, bundleCmd);
      const fileLabels = linuxHub.querySelectorAll("[data-verify-file]");
      if (fileLabels && fileLabels.length) {
        fileLabels.forEach((el) => { el.textContent = info.file; });
      } else {
        const single = linuxHub.querySelector("[data-verify-file]");
        if (single) single.textContent = info.file;
      }
    }

    function setArch(arch, { focus = false } = {}) {
      if (!arch) return;
      activeArch = arch;
      radios.forEach((radio) => {
        const on = radio.dataset.arch === arch;
        radio.setAttribute("aria-checked", on ? "true" : "false");
        radio.tabIndex = on ? 0 : -1;
        if (on && focus) radio.focus();
      });
      archSlots.forEach((slot) => {
        slot.hidden = slot.dataset.archSlot === arch ? false : "until-found";
      });
      updateVerify();
    }

    radios.forEach((radio) => {
      radio.addEventListener("click", () => setArch(radio.dataset.arch));
    });
    if (archGroup) {
      archGroup.addEventListener("keydown", (e) => {
        const i = radios.indexOf(document.activeElement);
        if (i < 0) return;
        const rtl = document.documentElement.dir === "rtl";
        let next = -1;
        if (e.key === "ArrowRight" || e.key === "ArrowDown") next = (i + (rtl && e.key === "ArrowRight" ? -1 : 1) + radios.length) % radios.length;
        else if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = (i + (rtl && e.key === "ArrowLeft" ? 1 : -1) + radios.length) % radios.length;
        else if (e.key === "Home") next = 0;
        else if (e.key === "End") next = radios.length - 1;
        if (next < 0) return;
        e.preventDefault();
        setArch(radios[next].dataset.arch, { focus: true });
      });
    }
    linuxHub.addEventListener("beforematch", (e) => {
      const target = e.target;
      const slot = target && typeof target.closest === "function" ? target.closest("[data-arch-slot]") : null;
      if (slot && slot.dataset.archSlot) setArch(slot.dataset.archSlot);
    });
    linuxHub.querySelectorAll("[data-arch-target]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const radio = document.getElementById(btn.dataset.archTarget);
        if (radio && radio.dataset.arch) setArch(radio.dataset.arch, { focus: true });
      });
    });
    if (tabsCtrl) tabsCtrl.onChange(updateVerify);
    updateVerify();
  }

  // Receive link (totaldrop.app/r#7-harbor-rocket): the code is after "#",
  // so the browser never sends it to the server, and this page sends it
  // nowhere either. It only hands it to the app.
  if (PAGE === "receive") {
    const hasCodeEl = document.getElementById("r-has-code");
    const noCodeEl = document.getElementById("r-no-code");
    const codeEl = document.getElementById("r-code");
    const openEl = document.getElementById("r-open");
    const copyEl = document.getElementById("r-copy");
    let currentCode = "";

    const renderReceive = () => {
      // Turkish İ/ı and Arabic-Indic or Persian digits must not make a valid
      // code look invalid; the app then gets the plain ASCII form.
      let hash = "";
      try { hash = decodeURIComponent(location.hash.slice(1)); } catch (e) { hash = ""; }
      const raw = hash.trim()
        .replace(/[İIı]/g, "i")
        .replace(/[\u0660-\u0669]/g, (d) => String(d.charCodeAt(0) - 0x0660))
        .replace(/[\u06F0-\u06F9]/g, (d) => String(d.charCodeAt(0) - 0x06F0))
        .toLowerCase();
      const ok = /^[0-9]{1,6}(-[a-z]{3,8}){2,3}$/.test(raw);
      hasCodeEl.hidden = !ok;
      noCodeEl.hidden = ok;
      currentCode = ok ? raw : "";
      if (ok) {
        codeEl.textContent = raw;
        openEl.href = receiveHref(raw, navigator);
        copyEl.textContent = t("r.copy");
      } else {
        codeEl.textContent = "";
        openEl.href = "#";
      }
    };

    copyEl.addEventListener("click", async () => {
      if (!currentCode) return;
      try {
        await navigator.clipboard.writeText(currentCode);
        reportCopy(copyEl, "r.copied");
      } catch (e) { window.getSelection().selectAllChildren(codeEl); }
    });
    window.addEventListener("hashchange", renderReceive);
    renderReceive();
  }

  document.querySelectorAll("button[data-copy]").forEach((b) => {
    b.addEventListener("click", async () => {
      const text = b.dataset.copy;
      if (!text) return;
      try {
        await navigator.clipboard.writeText(text);
        reportCopy(b, "dl.copied");
      } catch (e) {
        const box = b.closest(".cmd-box");
        const pre = (box && box.querySelector("pre")) || b.previousElementSibling;
        if (pre && window.getSelection) window.getSelection().selectAllChildren(pre);
      }
    });
  });

  // Home page specimen: let visitors cycle real BIP-39 transfer codes and
  // four-word verification sets without contacting any server.
  const cycle = document.querySelector("#code-cycle");
  const sampleCode = document.querySelector("#hero-code");
  const sampleWords = document.querySelectorAll("#hero-words li");
  if (cycle && sampleCode && sampleWords.length === 4) {
    const samples = [
      ["7-harbor-rocket", ["north", "valley", "river", "forest"]],
      ["4-planet-silver", ["meadow", "anchor", "bridge", "velvet"]],
      ["12-ocean-marble", ["canyon", "orbit", "timber", "garden"]]
    ];
    let idx = 0;
    cycle.hidden = false;
    cycle.addEventListener("click", () => {
      idx = (idx + 1) % samples.length;
      sampleCode.textContent = samples[idx][0];
      samples[idx][1].forEach((w, i) => { sampleWords[i].textContent = w; });
    });
  }

  // Direct Phone -> PC analytical fluid-physics drop settling into the
  // motionless Monochrome Ink Beam Drop mark (ADR 0030). Uses SVG
  // attributes and CSS classes only (zero inline styles for strict CSP),
  // starts only when visible, pauses when hidden, stops requestAnimationFrame
  // at 3.55s (0% idle CPU), and stays static under prefers-reduced-motion.
  const dropSims = document.querySelectorAll("[data-drop-sim]");
  if (dropSims.length && typeof requestAnimationFrame === "function") {
    const TOTAL = 3.55;
    const EJECTA = [
      { vx: -42, vy: -58, r: 2.1, dx: -5 },
      { vx: -25, vy: -76, r: 1.7, dx: -2 },
      { vx: 27, vy: -72, r: 1.8, dx: 3 },
      { vx: 45, vy: -54, r: 2.2, dx: 5 },
      { vx: -56, vy: -34, r: 1.4, dx: -8 },
      { vx: 58, vy: -32, r: 1.4, dx: 8 },
    ];
    const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
    const lerp = (a, b, u) => a + (b - a) * u;
    const easeOutQuint = (u) => 1 - Math.pow(1 - clamp(u), 5);
    const easeInOutCubic = (u) => (u < 0.5 ? 4 * u * u * u : 1 - Math.pow(-2 * u + 2, 3) / 2);

    const buildPendant = (x0, y0, wTop, wNeck, yNeck, rx, ry, yBulb) => {
      const k = 0.55228;
      const topL = x0 - wTop, topR = x0 + wTop;
      const neckL = x0 - wNeck, neckR = x0 + wNeck;
      const eqL = x0 - rx, eqR = x0 + rx, botY = yBulb + ry;
      return `M${topL.toFixed(2)} ${y0.toFixed(2)}`
        + `C${(x0 - wTop * 0.45).toFixed(2)} ${(y0 + (yNeck - y0) * 0.12).toFixed(2)} ${neckL.toFixed(2)} ${(yNeck - (yNeck - y0) * 0.36).toFixed(2)} ${neckL.toFixed(2)} ${yNeck.toFixed(2)}`
        + `C${neckL.toFixed(2)} ${(yNeck + (yBulb - yNeck) * 0.42).toFixed(2)} ${eqL.toFixed(2)} ${(yBulb - ry * 0.62).toFixed(2)} ${eqL.toFixed(2)} ${yBulb.toFixed(2)}`
        + `C${eqL.toFixed(2)} ${(yBulb + ry * k).toFixed(2)} ${(x0 - rx * k).toFixed(2)} ${botY.toFixed(2)} ${x0.toFixed(2)} ${botY.toFixed(2)}`
        + `C${(x0 + rx * k).toFixed(2)} ${botY.toFixed(2)} ${eqR.toFixed(2)} ${(yBulb + ry * k).toFixed(2)} ${eqR.toFixed(2)} ${yBulb.toFixed(2)}`
        + `C${eqR.toFixed(2)} ${(yBulb - ry * 0.62).toFixed(2)} ${neckR.toFixed(2)} ${(yNeck + (yBulb - yNeck) * 0.42).toFixed(2)} ${neckR.toFixed(2)} ${yNeck.toFixed(2)}`
        + `C${neckR.toFixed(2)} ${(yNeck - (yNeck - y0) * 0.36).toFixed(2)} ${(x0 + wTop * 0.45).toFixed(2)} ${(y0 + (yNeck - y0) * 0.12).toFixed(2)} ${topR.toFixed(2)} ${y0.toFixed(2)}Z`;
    };

    const buildFalling = (rx, ry, tipPull, flatBot) => {
      const k = 0.55228;
      const topY = -ry * (1 + tipPull * 0.62);
      const botY = ry * (1 - flatBot * 0.12);
      const topCtrlX = rx * (1 - tipPull * 0.88);
      const topCtrlY = -ry * (1 - tipPull * 0.28);
      return `M0 ${topY.toFixed(2)}`
        + `C${(topCtrlX * k).toFixed(2)} ${topCtrlY.toFixed(2)} ${rx.toFixed(2)} ${(-ry * (k - tipPull * 0.14)).toFixed(2)} ${rx.toFixed(2)} 0`
        + `C${rx.toFixed(2)} ${(botY * k * (1 + flatBot * 0.25)).toFixed(2)} ${(rx * k * (1 + flatBot * 0.2)).toFixed(2)} ${botY.toFixed(2)} 0 ${botY.toFixed(2)}`
        + `C${(-rx * k * (1 + flatBot * 0.2)).toFixed(2)} ${botY.toFixed(2)} ${(-rx).toFixed(2)} ${(botY * k * (1 + flatBot * 0.25)).toFixed(2)} ${(-rx).toFixed(2)} 0`
        + `C${(-rx).toFixed(2)} ${(-ry * (k - tipPull * 0.14)).toFixed(2)} ${(-topCtrlX * k).toFixed(2)} ${topCtrlY.toFixed(2)} 0 ${topY.toFixed(2)}Z`;
    };

    const buildCrown = (ySurf, spread, crownH, centerDip) =>
      `M${(-spread * 1.18).toFixed(2)} ${(ySurf + 2).toFixed(2)}`
      + `Q${(-spread * 0.72).toFixed(2)} ${(ySurf + 1).toFixed(2)} ${(-spread * 0.62).toFixed(2)} ${(ySurf - crownH).toFixed(2)}`
      + `Q${(-spread * 0.28).toFixed(2)} ${(ySurf + centerDip).toFixed(2)} 0 ${(ySurf + centerDip).toFixed(2)}`
      + `Q${(spread * 0.28).toFixed(2)} ${(ySurf + centerDip).toFixed(2)} ${(spread * 0.62).toFixed(2)} ${(ySurf - crownH).toFixed(2)}`
      + `Q${(spread * 0.72).toFixed(2)} ${(ySurf + 1).toFixed(2)} ${(spread * 1.18).toFixed(2)} ${(ySurf + 2).toFixed(2)}`
      + `Q0 ${(ySurf + 5.5).toFixed(2)} ${(-spread * 1.18).toFixed(2)} ${(ySurf + 2).toFixed(2)}Z`;

    const buildJet = (ySurf, baseW, jetH, headR) => {
      const topY = ySurf - jetH;
      const neckW = Math.max(1.2, headR * 0.34);
      const neckY = topY + headR * 1.35;
      return `M${(-baseW).toFixed(2)} ${(ySurf + 1).toFixed(2)}`
        + `C${(-baseW * 0.45).toFixed(2)} ${(ySurf - 1).toFixed(2)} ${(-neckW).toFixed(2)} ${(neckY + (ySurf - neckY) * 0.45).toFixed(2)} ${(-neckW).toFixed(2)} ${neckY.toFixed(2)}`
        + `C${(-headR).toFixed(2)} ${(topY + headR * 0.75).toFixed(2)} ${(-headR * 0.65).toFixed(2)} ${topY.toFixed(2)} 0 ${topY.toFixed(2)}`
        + `C${(headR * 0.65).toFixed(2)} ${topY.toFixed(2)} ${headR.toFixed(2)} ${(topY + headR * 0.75).toFixed(2)} ${neckW.toFixed(2)} ${neckY.toFixed(2)}`
        + `C${neckW.toFixed(2)} ${(neckY + (ySurf - neckY) * 0.45).toFixed(2)} ${(baseW * 0.45).toFixed(2)} ${(ySurf - 1).toFixed(2)} ${baseW.toFixed(2)} ${(ySurf + 1).toFixed(2)}Z`;
    };

    const prefersReducedMotion = () => !!(reducedMotion && reducedMotion.matches);

    dropSims.forEach((svg) => {
      const q = (part) => svg.querySelector(`[data-part="${part}"]`);
      const phone = q("phone"), phoneBody = q("phone-body"), phoneLiq = q("phone-liquid");
      const pcRig = q("pc-rig"), pcShell = q("pc-shell"), pcBody = q("pc-body"), pcNeck = q("pc-neck"), pcBase = q("pc-base"), pcTint = q("pc-tint");
      const logoRig = q("logo-rig"), halo = q("halo");
      const pendant = q("pendant"), stub = q("stub"), falling = q("falling"), sat = q("sat");
      const crown = q("crown"), jet = q("jet");
      const rips = [q("rip-0"), q("rip-1"), q("rip-2")];
      const ejs = EJECTA.map((_, i) => q("ej-" + i));
      const required = [
        phone, phoneBody, phoneLiq,
        pcRig, pcShell, pcBody, pcNeck, pcBase, pcTint,
        logoRig, halo, pendant, stub, falling, sat, crown, jet,
        ...rips, ...ejs,
      ];
      if (required.some((el) => !el)) return;

      let raf = 0, simT = TOTAL, lastTs = null, pausedByHidden = false, hasPlayed = false;
      let observer = null;

      const render = (t) => {
        const T_SNAP = 0.86, T_HIT = 1.24, T_JET = 1.56, T_ZOOM0 = 1.72, T_ZOOM1 = 2.44, T_DISS0 = 2.86;
        const surfY = 17, orifX = 260, orifY = 63, pcY0 = 154;

        pendant.setAttribute("opacity", "0");
        stub.setAttribute("opacity", "0");
        falling.setAttribute("opacity", "0");
        sat.setAttribute("opacity", "0");
        crown.setAttribute("opacity", "0");
        jet.setAttribute("opacity", "0");
        halo.setAttribute("opacity", "0");
        rips.forEach((r) => r.setAttribute("opacity", "0"));
        ejs.forEach((e) => e.setAttribute("opacity", "0"));

        // 1. Phone sender kinematics & rim recoil
        let phY = 36, phOp = 1, phLit = false;
        if (t < T_SNAP) {
          const u = t / T_SNAP;
          phLit = u > 0.08;
          const drain = clamp(1 - u * 1.05);
          phoneLiq.setAttribute("opacity", (0.14 * drain).toFixed(3));
          phoneLiq.setAttribute("y", (23 - 25 * drain).toFixed(2));
          phoneLiq.setAttribute("height", (25 * drain).toFixed(2));
        } else {
          phoneLiq.setAttribute("opacity", "0");
          const ts = t - T_SNAP;
          phY = 36 - 2.8 * Math.exp(-10 * ts) * Math.sin(24 * ts);
          phLit = ts < 0.24;
          if (t > T_HIT + 0.16) {
            const ef = easeInOutCubic(clamp((t - (T_HIT + 0.16)) / 0.58));
            phOp = 1 - ef;
            phY -= 22 * ef;
          }
        }
        phone.setAttribute("transform", `translate(260 ${phY.toFixed(2)})`);
        phone.setAttribute("opacity", phOp.toFixed(3));
        phoneBody.classList.toggle("is-lit", phLit);

        // 2. Pendant swelling & Plateau-Rayleigh necking
        if (t < T_SNAP) {
          const u = clamp(t / T_SNAP);
          const swell = Math.pow(Math.min(1, u / 0.58), 0.72);
          const pinch = clamp((u - 0.50) / 0.50);
          const neckFactor = Math.pow(Math.max(0.002, 1 - pinch * 0.99), 0.67);
          const rBase = 11.8 * swell;
          const rx = rBase * (1 - 0.14 * pinch);
          const ry = rBase * (1 + 0.26 * pinch);
          const yBulb = orifY + 3.5 * swell + 27 * Math.pow(u, 2.15);
          const yNeck = orifY + (yBulb - orifY) * lerp(0.46, 0.34, pinch);
          const wTop = lerp(4, 12.2, swell) * (1 - 0.22 * pinch);
          const wNeck = Math.max(0.55, rx * 0.82 * neckFactor);
          pendant.setAttribute("d", buildPendant(orifX, orifY, wTop, wNeck, yNeck, rx, ry, yBulb));
          pendant.setAttribute("opacity", clamp(u * 8).toFixed(3));
        }

        // 3. Upper rim recoil stub + quadratic gravity fall with Rayleigh n=2 oscillation + satellite drop
        if (t >= T_SNAP && t < T_SNAP + 0.22) {
          const tr = t - T_SNAP;
          const hStub = Math.max(0, 10.5 * Math.exp(-15 * tr) * Math.cos(26 * tr));
          const wStub = Math.max(0.5, 9.5 * Math.exp(-8 * tr));
          if (hStub > 0.35) {
            stub.setAttribute("d", `M${(orifX - wStub).toFixed(2)} ${orifY}Q${orifX} ${(orifY + hStub * 1.8).toFixed(2)} ${(orifX + wStub).toFixed(2)} ${orifY}Z`);
            stub.setAttribute("opacity", clamp(1 - tr / 0.20).toFixed(3));
          }
        }
        if (t >= T_SNAP && t <= T_HIT + 0.03) {
          const tf = t - T_SNAP, durF = T_HIT - T_SNAP, uf = clamp(tf / durF);
          const yStart = orifY + 30.5, yEnd = pcY0 + surfY - 4, v0 = 42;
          const g = (2 * ((yEnd - yStart) - v0 * durF)) / (durF * durF);
          const y = yStart + v0 * tf + 0.5 * g * tf * tf;
          const R = 11.4, osc = 0.30 * Math.exp(-3.1 * tf) * Math.cos(25 * tf);
          const rx = R * (1 - osc * 0.85), ry = (R * R) / rx;
          falling.setAttribute("d", buildFalling(rx, ry, Math.exp(-9.5 * tf), clamp((uf - 0.55) / 0.45) * 0.35));
          falling.setAttribute("transform", `translate(${orifX} ${y.toFixed(2)})`);
          falling.setAttribute("opacity", t > T_HIT ? clamp(1 - (t - T_HIT) / 0.03).toFixed(3) : "1");

          const satT = Math.max(0, tf - 0.035), satU = clamp(satT / durF);
          if (satU < 0.94) {
            const sy = (orifY + 13) + 22 * satT + 0.5 * 580 * satT * satT;
            const sR = 2.65 * (1 - 0.25 * satU), sOsc = 0.22 * Math.sin(38 * satT);
            sat.setAttribute("d", buildFalling(sR * (1 - sOsc), sR * (1 + sOsc), 0.15 * Math.exp(-12 * satT), 0));
            sat.setAttribute("transform", `translate(${orifX} ${sy.toFixed(2)})`);
            sat.setAttribute("opacity", clamp(1 - satU * 0.7).toFixed(3));
          }
        }

        // 4. Pro Display kinetic recoil, camera focus, and mist dissolve
        let pcY = pcY0, pcScale = 1.0, pcShellOp = 1.0, pcShellScale = 1.0, pcLit = false, tintOp = 0;
        if (t >= T_HIT) {
          const th = t - T_HIT;
          pcY += 4.6 * Math.exp(-8.5 * th) * Math.sin(19 * th);
          if (t < T_DISS0) {
            pcLit = true;
            tintOp = 0.065 * clamp(th / 0.14);
          } else {
            const du = clamp((t - T_DISS0) / (TOTAL - T_DISS0));
            const ed = easeInOutCubic(du);
            tintOp = 0.065 * (1 - clamp(du * 1.8));
            pcShellOp = 1 - ed;
            pcShellScale = 1 + 0.075 * ed;
            pcLit = du < 0.35;
          }
        }
        if (t >= T_ZOOM0) {
          const ez = easeOutQuint(clamp((t - T_ZOOM0) / (T_ZOOM1 - T_ZOOM0)));
          pcY = lerp(pcY, 113, ez);
          pcScale = lerp(1.0, 1.54, ez);
        }
        pcRig.setAttribute("transform", `translate(260 ${pcY.toFixed(2)}) scale(${pcScale.toFixed(4)})`);
        pcShell.setAttribute("opacity", pcShellOp.toFixed(3));
        pcShell.setAttribute("transform", `scale(${pcShellScale.toFixed(4)})`);
        pcTint.setAttribute("opacity", tintOp.toFixed(3));
        [pcBody, pcNeck, pcBase].forEach((el) => el.classList.toggle("is-lit", pcLit));

        // 5. Screen-clipped splash crown, ballistic ejecta, ripples, and Worthington rebound jet
        if (t >= T_HIT) {
          const th = t - T_HIT;
          rips.forEach((rip, idx) => {
            const rt = th - idx * 0.11;
            if (rt > 0 && rt < 0.88) {
              const ru = rt / 0.88, rad = 6 + 44 * Math.pow(ru, 0.72);
              rip.setAttribute("rx", rad.toFixed(2));
              rip.setAttribute("ry", (rad * 0.26).toFixed(2));
              rip.setAttribute("opacity", ((1 - ru) * (1 - ru) * (0.78 - idx * 0.16)).toFixed(3));
            }
          });
          if (th < 0.22) {
            const cu = th / 0.22, flare = Math.sin(cu * Math.PI);
            crown.setAttribute("d", buildCrown(surfY, 8 + 20 * Math.pow(cu, 0.6), 13.5 * flare, 3.5 * flare - 2 * cu));
            crown.setAttribute("opacity", clamp(flare * 1.45).toFixed(3));
          }
          if (th < 0.42) {
            EJECTA.forEach((ej, i) => {
              const x = ej.dx + ej.vx * th;
              const y = surfY - 2 + ej.vy * th + 180 * th * th;
              if (y <= surfY + 4) {
                const fade = clamp(1 - th / 0.36);
                ejs[i].setAttribute("cx", x.toFixed(2));
                ejs[i].setAttribute("cy", y.toFixed(2));
                ejs[i].setAttribute("r", (ej.r * (0.55 + 0.45 * fade)).toFixed(2));
                ejs[i].setAttribute("opacity", (fade * 0.9).toFixed(3));
              }
            });
          }
          if (th >= 0.11 && th < 0.34) {
            const ju = (th - 0.11) / 0.23;
            const rise = Math.sin(Math.min(1, ju * 1.2) * Math.PI * 0.5);
            jet.setAttribute("d", buildJet(surfY, lerp(16, 4.0, ju), 29 * rise, lerp(3.5, 13.0, Math.pow(ju, 0.72))));
            jet.setAttribute("opacity", (ju < 0.86 ? clamp(ju * 6) : clamp(1 - (ju - 0.86) / 0.14)).toFixed(3));
          }
        }

        // 6. Sculpted Beam Drop mark bloom -> completely motionless solo logo
        if (t < T_JET - 0.02) {
          logoRig.setAttribute("opacity", "0");
        } else {
          const tl = Math.max(0, t - (T_JET - 0.02));
          const damp = Math.exp(-6.5 * tl), wobble = 0.24 * damp * Math.cos(19 * tl);
          const ed = easeInOutCubic(clamp((t - T_DISS0) / (TOTAL - T_DISS0)));
          const baseScale = lerp(0.51, 0.68, ed);
          const yOff = lerp(-3.0, 0.0, ed) + 5 * Math.exp(-12 * tl);
          logoRig.setAttribute("transform", `translate(0 ${yOff.toFixed(2)}) scale(${(baseScale * (1 - wobble)).toFixed(4)} ${(baseScale * (1 + wobble)).toFixed(4)})`);
          logoRig.setAttribute("opacity", clamp(tl / 0.055).toFixed(3));
        }

        if (t >= T_DISS0 + 0.12 && t < TOTAL) {
          const hu = (t - (T_DISS0 + 0.12)) / (TOTAL - (T_DISS0 + 0.12));
          halo.setAttribute("r", (32 + 19 * easeOutQuint(hu)).toFixed(2));
          halo.setAttribute("opacity", (Math.sin(hu * Math.PI) * 0.3).toFixed(3));
        }
      };

      const stop = () => {
        if (raf) {
          cancelAnimationFrame(raf);
          raf = 0;
        }
      };

      const settle = () => {
        stop();
        pausedByHidden = false;
        simT = TOTAL;
        lastTs = null;
        render(TOTAL);
      };

      const step = (ts) => {
        if (lastTs === null) lastTs = ts;
        simT = Math.min(TOTAL, simT + Math.min(0.05, Math.max(0, (ts - lastTs) / 1000)));
        lastTs = ts;
        render(simT);
        if (simT < TOTAL) raf = requestAnimationFrame(step);
        else raf = 0;
      };

      const play = () => {
        stop();
        if (observer) { observer.disconnect(); observer = null; }
        pausedByHidden = false;
        if (prefersReducedMotion()) { settle(); return; }
        hasPlayed = true;
        simT = 0;
        lastTs = null;
        render(0);
        if (document.hidden) {
          pausedByHidden = true;
          return;
        }
        raf = requestAnimationFrame(step);
      };

      const trigger = svg.closest("[data-drop-replay]");
      const syncTrigger = () => {
        if (trigger) trigger.disabled = prefersReducedMotion();
      };
      syncTrigger();
      if (trigger) trigger.addEventListener("click", play);

      document.addEventListener("visibilitychange", () => {
        if (document.hidden) {
          if (raf) {
            stop();
            pausedByHidden = true;
          }
        } else if (pausedByHidden && simT < TOTAL && !prefersReducedMotion()) {
          pausedByHidden = false;
          lastTs = null;
          raf = requestAnimationFrame(step);
        }
      });

      if (reducedMotion && typeof reducedMotion.addEventListener === "function") {
        reducedMotion.addEventListener("change", () => {
          syncTrigger();
          if (prefersReducedMotion()) {
            if (observer) { observer.disconnect(); observer = null; }
            settle();
          }
        });
      }

      if (prefersReducedMotion()) {
        settle();
      } else if (typeof IntersectionObserver === "function") {
        // Wait until the stage enters the viewport before running the one-shot drop
        // so off-screen stages (such as /brand/#motion) do not finish before scroll.
        observer = new IntersectionObserver((entries) => {
          for (const entry of entries) {
            if (entry.isIntersecting && !hasPlayed) {
              if (observer) { observer.disconnect(); observer = null; }
              play();
              break;
            }
          }
        }, { threshold: 0.25 });
        observer.observe(svg);
      } else {
        play();
      }
    });
  }
  // Homepage Protocol Flow (#791): Direct QUIC vs Blind Relay path switcher.
  const pfTransport = document.querySelector("[data-pf-transport]");
  if (pfTransport) {
    const routeGroup = pfTransport.querySelector("[data-pf-route]");
    const routeRadios = routeGroup ? Array.from(routeGroup.querySelectorAll('[role="radio"]')) : [];
    const routeSlots = Array.from(pfTransport.querySelectorAll("[data-route-slot]"));
    function setRoute(route, { focus = false } = {}) {
      if (!route) return;
      routeRadios.forEach((radio) => {
        const on = radio.dataset.route === route;
        radio.setAttribute("aria-checked", on ? "true" : "false");
        radio.tabIndex = on ? 0 : -1;
        if (on && focus) radio.focus();
      });
      routeSlots.forEach((slot) => {
        slot.hidden = slot.dataset.routeSlot === route ? false : "until-found";
      });
    }
    routeRadios.forEach((radio) => {
      radio.addEventListener("click", () => setRoute(radio.dataset.route));
    });
    if (routeGroup) {
      routeGroup.addEventListener("keydown", (e) => {
        const i = routeRadios.indexOf(document.activeElement);
        if (i < 0) return;
        const rtl = document.documentElement.dir === "rtl";
        let next = -1;
        if (e.key === "ArrowRight" || e.key === "ArrowDown") next = (i + (rtl && e.key === "ArrowRight" ? -1 : 1) + routeRadios.length) % routeRadios.length;
        else if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = (i + (rtl && e.key === "ArrowLeft" ? 1 : -1) + routeRadios.length) % routeRadios.length;
        else if (e.key === "Home") next = 0;
        else if (e.key === "End") next = routeRadios.length - 1;
        if (next < 0) return;
        e.preventDefault();
        setRoute(routeRadios[next].dataset.route, { focus: true });
      });
    }
    pfTransport.addEventListener("beforematch", (e) => {
      const target = e.target;
      const slot = target && typeof target.closest === "function" ? target.closest("[data-route-slot]") : null;
      if (slot && slot.dataset.routeSlot) setRoute(slot.dataset.routeSlot);
    });
  }


  // Roadmap progressive enhancement (#884):
  // 1) Platform filter toolbar (revealed only when JS runs; anchor nav works with 0 JS).
  // 2) Same-origin live snapshot refresh from /roadmap/live.json (backed by Cloudflare KV,
  //    falling back silently to the pre-rendered static HTML on any error or offline load).
  //    Strict validation: only integers, whitelisted status enums, semver strings, and
  //    ISO UTC timestamps are accepted — zero raw HTML or untrusted text injection.
  if (PAGE === "roadmap" || PAGE === "home") {
    const SAFE_ISO = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/;
    const SAFE_SEMVER = /^\d+\.\d+\.\d+(?:-[a-z0-9]+(?:\.[a-z0-9]+)*)?$/;
    const SAFE_STATES = new Set([
      "done", "prod", "beta", "closed_beta", "in_review", "in_progress", "split", "planned", "hold", "not_planned",
    ]);
    const isInt = (n) => typeof n === "number" && Number.isInteger(n) && n >= 0 && n <= 1000000;
    const setLive = (name, value) => {
      document.querySelectorAll(`[data-rm-live="${name}"]`).forEach((el) => {
        el.textContent = String(value);
      });
    };

    // Collect already-translated state labels from the static DOM so live badge updates
    // stay localized in all 35 languages without any extra network fetch.
    const stateLabels = {};
    document.querySelectorAll('[data-i18n^="rm.state."]').forEach((el) => {
      const st = el.getAttribute("data-i18n").slice("rm.state.".length);
      if (st && el.textContent.trim()) stateLabels[st] = el.textContent.trim();
    });

    const filterBar = document.querySelector(".rm-filters");
    const filterLive = document.getElementById("rm-filter-live");
    if (PAGE === "roadmap" && filterBar) {
      filterBar.hidden = false;
      const buttons = Array.from(filterBar.querySelectorAll(".rm-filter-btn[data-rm-filter]"));
      const cards = Array.from(document.querySelectorAll(".rm-card[data-rm-tags]"));
      const rows = Array.from(document.querySelectorAll(".rm-matrix tr[data-rm-tags]"));
      const groups = Array.from(document.querySelectorAll(".rm-matrix-group"));
      const phases = Array.from(document.querySelectorAll(".rm-phase[data-rm-phase]"));
      const archive = document.querySelector(".rm-archive");

      const applyFilter = (tag) => {
        let activeLabel = "";
        buttons.forEach((b) => {
          const pressed = b.dataset.rmFilter === tag;
          b.setAttribute("aria-pressed", String(pressed));
          if (pressed) activeLabel = b.textContent.trim();
        });
        let shownCards = 0;
        cards.forEach((card) => {
          const tags = (card.dataset.rmTags || "").split(/\s+/).filter(Boolean);
          const match = tag === "all" || tags.includes(tag);
          card.hidden = !match;
          if (match) shownCards++;
        });
        if (archive) {
          const archivedShown = Array.from(archive.querySelectorAll(".rm-card[data-rm-tags]")).filter((c) => !c.hidden).length;
          archive.hidden = archivedShown === 0;
          archive.open = tag !== "all" && archivedShown > 0;
        }
        phases.forEach((ph) => {
          const anyCard = Array.from(ph.querySelectorAll(".rm-card[data-rm-tags]")).some((c) => !c.hidden);
          ph.hidden = !anyCard;
          if (ph.id) {
            document.querySelectorAll(`.rm-jump a[href="#${ph.id}"]`).forEach((link) => {
              link.hidden = ph.hidden;
            });
          }
        });
        rows.forEach((row) => {
          const tags = (row.dataset.rmTags || "").split(/\s+/).filter(Boolean);
          row.hidden = tag !== "all" && !tags.includes(tag);
        });
        groups.forEach((g) => {
          const anyVisible = Array.from(g.querySelectorAll("tbody tr")).some((r) => !r.hidden);
          g.hidden = !anyVisible;
        });
        if (filterLive) {
          filterLive.textContent = activeLabel ? `${activeLabel}: ${shownCards}` : String(shownCards);
        }
      };

      buttons.forEach((btn) => {
        btn.addEventListener("click", () => applyFilter(btn.dataset.rmFilter || "all"));
      });
    }

    if (typeof fetch === "function" && typeof location === "object" && location && typeof location.protocol === "string" && location.protocol.startsWith("http")) {
      const staticTimeEl = document.querySelector('time[data-rm-live="updated"]');
      const homeSnapEl = document.querySelector("[data-rm-snapshot-at]");
      const staticTsStr = staticTimeEl
        ? (staticTimeEl.getAttribute("datetime") || "")
        : (homeSnapEl ? (homeSnapEl.getAttribute("data-rm-snapshot-at") || "") : "");
      const staticTs = staticTsStr ? Date.parse(staticTsStr) : NaN;
      fetch("/roadmap/live.json", { cache: "no-cache" })
        .then((res) => (res.ok ? res.json() : null))
        .then((snap) => {
          if (!snap || typeof snap !== "object" || snap.schema !== 1) return;
          if (typeof snap.generated_at !== "string" || !SAFE_ISO.test(snap.generated_at)) return;
          const liveTs = Date.parse(snap.generated_at);
          if (!Number.isFinite(liveTs)) return;
          if (Number.isFinite(staticTs) && liveTs < staticTs) return;
          document.querySelectorAll('time[data-rm-live="updated"]').forEach((el) => {
            el.setAttribute("datetime", snap.generated_at);
            el.textContent = snap.generated_at.slice(0, 10) + " UTC";
          });
          document.querySelectorAll("[data-rm-snapshot-at]").forEach((el) => {
            el.setAttribute("data-rm-snapshot-at", snap.generated_at);
          });
          if (snap.versions && typeof snap.versions === "object") {
            if (typeof snap.versions.linux === "string" && SAFE_SEMVER.test(snap.versions.linux)) setLive("ver-linux", snap.versions.linux);
            if (typeof snap.versions.android === "string" && SAFE_SEMVER.test(snap.versions.android)) setLive("ver-android", snap.versions.android);
            if (typeof snap.versions.core === "string" && SAFE_SEMVER.test(snap.versions.core)) setLive("ver-core", snap.versions.core);
          }
          if (snap.kanban && isInt(snap.kanban.total) && isInt(snap.kanban.done) && snap.kanban.done <= snap.kanban.total) {
            const pct = snap.kanban.total > 0 ? Math.round((snap.kanban.done / snap.kanban.total) * 100) : 0;
            setLive("kanban-ratio", `${snap.kanban.done} / ${snap.kanban.total}`);
            document.querySelectorAll('[data-rm-live="kanban-pct"] bdi').forEach((el) => { el.textContent = `${pct}%`; });
            document.querySelectorAll('progress[data-rm-live="kanban-meter"]').forEach((el) => {
              el.value = snap.kanban.done;
              el.max = Math.max(snap.kanban.total, 1);
            });
            if (isInt(snap.kanban.in_review)) setLive("kanban-review", snap.kanban.in_review);
            if (isInt(snap.kanban.in_progress)) setLive("kanban-progress", snap.kanban.in_progress);
          }
          if (snap.org_prs && isInt(snap.org_prs.ready) && isInt(snap.org_prs.draft)) {
            setLive("prs-ready", snap.org_prs.ready);
            setLive("prs-draft", snap.org_prs.draft);
          }
          if (snap.milestones && typeof snap.milestones === "object") {
            Object.entries(snap.milestones).forEach(([num, m]) => {
              if (!/^\d+$/.test(num) || !m || !isInt(m.open) || !isInt(m.closed) || !isInt(m.pct) || m.pct > 100) return;
              const total = m.open + m.closed;
              document.querySelectorAll(`progress[data-rm-ms-meter="${num}"]`).forEach((el) => {
                el.value = m.closed;
                el.max = Math.max(total, 1);
              });
              document.querySelectorAll(`[data-rm-ms-ratio="${num}"]`).forEach((el) => {
                el.textContent = `${m.closed} / ${total} · ${m.pct}%`;
              });
            });
          }
          if (PAGE === "roadmap" && snap.items && typeof snap.items === "object") {
            Object.entries(snap.items).forEach(([id, item]) => {
              if (!/^[a-z0-9.]+$/.test(id) || !item || !SAFE_STATES.has(item.status)) return;
              const card = document.querySelector(`.rm-card[data-rm-item="${id}"]`);
              const badge = document.querySelector(`[data-rm-badge="${id}"]`);
              if (card) card.dataset.rmState = item.status;
              if (badge) {
                badge.dataset.state = item.status;
                if (stateLabels[item.status]) badge.textContent = stateLabels[item.status];
              }
              if (Array.isArray(item.issues)) {
                item.issues.forEach((iss) => {
                  if (!iss || !isInt(iss.n) || (iss.state !== "open" && iss.state !== "closed")) return;
                  if (typeof iss.repo !== "string" || !/^[a-z0-9._-]+$/.test(iss.repo)) return;
                  const link = document.querySelector(`a[data-rm-issue="${iss.repo}#${iss.n}"]`);
                  if (!link) return;
                  link.dataset.state = iss.state;
                  const bdi = link.querySelector("bdi");
                  if (bdi) {
                    const base = bdi.textContent.replace(/\s*✓$/, "");
                    bdi.textContent = iss.state === "closed" ? `${base} ✓` : base;
                  }
                });
              }
              if (card && Array.isArray(item.prs)) {
                const refsEl = card.querySelector(".rm-refs");
                if (refsEl) {
                  refsEl.querySelectorAll("a.rm-pr-ref").forEach((el) => el.remove());
                  const validPrs = item.prs.filter(
                    (pr) => pr
                      && typeof pr.repo === "string"
                      && /^[a-zA-Z0-9._-]+$/.test(pr.repo)
                      && isInt(pr.n) && pr.n > 0
                      && (pr.state === "ready" || pr.state === "draft")
                  );
                  const anchor = refsEl.querySelector("a.rm-adr-ref");
                  const insertRef = (node) => {
                    if (anchor) refsEl.insertBefore(node, anchor);
                    else refsEl.appendChild(node);
                  };
                  validPrs.slice(0, 3).forEach((pr) => {
                    const a = document.createElement("a");
                    a.className = "rm-ref rm-pr-ref";
                    a.setAttribute("data-rm-pr", `${pr.repo}#${pr.n}`);
                    a.setAttribute("data-state", pr.state);
                    a.setAttribute("href", `https://github.com/totaldrop-app/${pr.repo}/pull/${pr.n}`);
                    const bdi = document.createElement("bdi");
                    bdi.setAttribute("dir", "ltr");
                    bdi.textContent = pr.repo === "totaldrop" ? `PR #${pr.n}` : `${pr.repo.replace(/^totaldrop-/, "")} PR #${pr.n}`;
                    a.appendChild(bdi);
                    insertRef(a);
                  });
                  if (validPrs.length > 3) {
                    const extra = document.createElement("a");
                    extra.className = "rm-ref rm-pr-ref";
                    extra.setAttribute("data-state", "ready");
                    extra.setAttribute("href", `https://github.com/totaldrop-app/${validPrs[0].repo}/pulls`);
                    const bdi = document.createElement("bdi");
                    bdi.setAttribute("dir", "ltr");
                    bdi.textContent = `+${validPrs.length - 3} PR`;
                    extra.appendChild(bdi);
                    insertRef(extra);
                  }
                  refsEl.hidden = refsEl.children.length === 0;
                }
              }
            });
          }
          if (PAGE === "roadmap" && Array.isArray(snap.platforms)) {
            snap.platforms.forEach((p) => {
              if (!p || typeof p.id !== "string" || !/^[a-z0-9-]+$/.test(p.id)) return;
              const stEl = document.querySelector(`[data-rm-plat-status="${p.id}"]`);
              if (stEl && SAFE_STATES.has(p.status)) {
                stEl.dataset.state = p.status;
                if (stateLabels[p.status]) stEl.textContent = stateLabels[p.status];
              }
              const relEl = document.querySelector(`[data-rm-plat-release="${p.id}"]`);
              if (relEl && (p.release === null || (typeof p.release === "string" && SAFE_SEMVER.test(p.release)))) {
                relEl.textContent = p.release || "—";
              }
              const prEl = document.querySelector(`[data-rm-plat-prs="${p.id}"]`);
              if (prEl && isInt(p.open_prs)) prEl.textContent = String(p.open_prs);
            });
          }
        })
        .catch(() => { /* Static HTML fallback stays intact. */ });
    }
  }
})(typeof window !== "undefined" ? window : globalThis);

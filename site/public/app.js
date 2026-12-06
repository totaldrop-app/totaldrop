// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

(() => {
  "use strict";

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
  const { LANGUAGES, REVIEWED, negotiate } = window.TDLang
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
    button.dataset.copiedKey = copiedKey;
    button.setAttribute("data-copied", "");
    const label = t(copiedKey);
    button.textContent = label;
    syncNodeLang(button, copiedKey);
    let message = label;
    if (message === lastAnnouncement) message += "\u00a0";
    lastAnnouncement = message;
    copyStatus.textContent = "";
    requestAnimationFrame(() => { if (copyStatus) copyStatus.textContent = message; });
    copyTimers.set(button, setTimeout(() => {
      delete button.dataset.copiedKey;
      button.removeAttribute("data-copied");
      const restKey = button.dataset.i18n;
      if (restKey) {
        button.textContent = t(restKey);
        syncNodeLang(button, restKey);
      }
      if (copyStatus) copyStatus.textContent = "";
    }, 2000));
  }

  // Download page: mark the card for the device in hand in place (zero CLS, #734/#788).
  const cards = document.querySelectorAll("[data-platform]");
  if (cards.length) {
    const ua = navigator.userAgent || "";
    const hint = (navigator.userAgentData && navigator.userAgentData.platform) || "";
    const p = /android/i.test(ua) ? "android"
      : /iphone|ipad|ipod/i.test(ua) ? "ios"
      : /mac/i.test(hint || ua) ? "macos"
      : /win/i.test(hint || ua) ? "windows"
      : /linux|cros/i.test(hint || ua) ? "linux" : "";
    const mine = document.querySelector('[data-platform="' + p + '"]');
    if (mine) {
      mine.classList.add("is-yours");
      // Where the desktop app is still planned, highlight the CLI card in place.
      const cli = document.querySelector('[data-platform="cli"]');
      if (cli && ["macos", "windows"].includes(p)) cli.classList.add("is-yours");
    }
  }

  // Reusable WAI-ARIA tabs controller ([data-tabs]): selection follows focus,
  // RTL-aware arrow keys, hidden="until-found" + beforematch sync, and inline jumpers.
  const tabControllers = new Map();
  document.querySelectorAll("[data-tabs]").forEach((group) => {
    const list = group.querySelector('[role="tablist"]');
    if (!list) return;
    const tabs = Array.from(list.querySelectorAll('[role="tab"]'));
    const panels = Array.from(group.children).filter((el) => el.getAttribute("role") === "tabpanel");
    if (!tabs.length || !panels.length) return;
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
        try { tab.scrollIntoView({ block: "nearest", inline: "center", container: "nearest" }); }
        catch (e) { tab.scrollIntoView({ block: "nearest", inline: "center" }); }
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
      const panel = target && typeof target.closest === "function" ? target.closest('[role="tabpanel"]') : null;
      if (!panel || !panels.includes(panel)) return;
      const tab = tabs.find((item) => item.id === panel.getAttribute("aria-labelledby"));
      if (tab) activate(tab, { focus: false, scroll: true });
    });
  });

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
    const releaseRe = /^https:\/\/github\.com\/totaldrop-app\/totaldrop\/releases\/download\/(linux-v([0-9]+\.[0-9]+\.[0-9]+(?:-[a-z0-9.-]+)?))\/([A-Za-z0-9._-]+)$/;
    const slotDefs = [
      { id: "arch-x64", key: "dl.linux.arch", kind: "pacman" },
      { id: "deb-x64", key: "dl.linux.deb", kind: "apt" },
      { id: "deb-arm64", key: "dl.linux.deb.arm", kind: "apt" },
      { id: "rpm-x64", key: "dl.linux.rpm", kind: "dnf" },
      { id: "rpm-arm64", key: "dl.linux.rpm.arm", kind: "dnf" },
      { id: "flatpak-x64", key: "dl.linux.flatpak", kind: "flatpak" },
      { id: "flatpak-arm64", key: "dl.linux.flatpak.arm", kind: "flatpak" },
    ];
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

      const oneDisplay = kind === "flatpak"
        ? "curl -fLO " + href + " && \\\n  curl -fLO " + base + "/SHA256SUMS && \\\n  sha256sum -c --ignore-missing SHA256SUMS && \\\n  " + FLATHUB_ADD + " && \\\n  flatpak install --user ./" + file + " && \\\n  " + FLATHUB_RUN
        : "curl -fLO " + href + " && \\\n  curl -fLO " + base + "/SHA256SUMS && \\\n  sha256sum -c --ignore-missing SHA256SUMS && \\\n  " + localInstall;
      const oneCopy = "curl -fLO " + href + " && curl -fLO " + base + "/SHA256SUMS && sha256sum -c --ignore-missing SHA256SUMS && " + localInstall;
      setBoxCmd(linuxHub.querySelector('[data-slot-oneline="' + id + '"]'), oneDisplay, oneCopy);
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
      const shaCmd = "cd ~/Downloads && curl -fLO " + info.base + "/SHA256SUMS && sha256sum -c --ignore-missing SHA256SUMS";
      const shaDisp = "cd ~/Downloads && \\\n  curl -fLO " + info.base + "/SHA256SUMS && \\\n  sha256sum -c --ignore-missing SHA256SUMS";
      const attestCmd = "gh attestation verify ~/Downloads/" + info.file + " --repo totaldrop-app/totaldrop";
      const bundleCmd = "cd ~/Downloads && curl -fLO " + info.base + "/" + bundle + " && gh attestation verify " + info.file + " --repo totaldrop-app/totaldrop --bundle " + bundle;
      const bundleDisp = "cd ~/Downloads && \\\n  curl -fLO " + info.base + "/" + bundle + " && \\\n  gh attestation verify " + info.file + " --repo totaldrop-app/totaldrop --bundle " + bundle;
      setBoxCmd(linuxHub.querySelector('[data-verify-cmd="sha"]'), shaDisp, shaCmd);
      setBoxCmd(linuxHub.querySelector('[data-verify-cmd="attest"]'), attestCmd, attestCmd);
      setBoxCmd(linuxHub.querySelector('[data-verify-cmd="bundle"]'), bundleDisp, bundleCmd);
      const fileLabel = linuxHub.querySelector("[data-verify-file]");
      if (fileLabel) fileLabel.textContent = info.file;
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
    window.addEventListener("hashchange", () => location.reload());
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
    document.getElementById(ok ? "r-has-code" : "r-no-code").hidden = false;
    if (ok) {
      document.getElementById("r-code").textContent = raw;
      document.getElementById("r-open").href = "totaldrop://r/" + raw;
      const copy = document.getElementById("r-copy");
      copy.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(raw);
          reportCopy(copy, "r.copied");
        } catch (e) { window.getSelection().selectAllChildren(document.getElementById("r-code")); }
      });
    }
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
})();

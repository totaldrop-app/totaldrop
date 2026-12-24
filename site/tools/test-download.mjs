// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Regression tests for the guided /download/ Linux installation hub (#788):
// - zero-CLS in-place device highlight (no .platform prepend reordering);
// - accessible WAI-ARIA distro tabs + architecture radiogroup with hidden="until-found";
// - Flathub --user remote prerequisite, Qt 6.8 / LTS callouts, and no-JS safety;
// - dynamic command hydration with HTTPS-pinned curl and target-scoped SHA-256 checks;
// - LTR & RTL keyboard navigation, inline jumpers, beforematch, and live-region copy feedback;
// - RTL <bdi dir="ltr"> isolation in build.mjs and 35-language parity for dl.* keys.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { translate } from "./build.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(root, p), "utf8");

function parseReleaseLinks(html) {
  const links = {};
  for (const m of html.matchAll(/<a[^>]+href="(https:\/\/github\.com\/totaldrop-app\/totaldrop\/releases\/download\/[^"]+)"[^>]+data-i18n="(dl\.linux\.[a-z.]+)"/g)) {
    links[m[2]] = m[1];
  }
  return links;
}

function bootDownloadApp({
  ua = "Mozilla/5.0 (X11; Linux x86_64)",
  dir = "ltr",
  linksOverride = null,
} = {}) {
  const js = read("site/public/app.js");
  const html = read("site/public/download/index.html");
  const links = linksOverride ?? parseReleaseLinks(html);
  const scrollCalls = [];
  const timeouts = [];
  const rafs = [];
  let nextTimerId = 1;
  const cancelledTimers = new Set();

  const mkEl = (tag, attrs = {}) => {
    const listeners = {};
    const classSet = new Set();
    const el = {
      tagName: tag.toUpperCase(),
      id: attrs.id || "",
      attrs: { ...attrs },
      dataset: {},
      children: [],
      hidden: attrs.hidden ?? false,
      tabIndex: 0,
      textContent: "",
      className: "",
      classList: {
        add: (...c) => c.forEach((x) => classSet.add(x)),
        remove: (...c) => c.forEach((x) => classSet.delete(x)),
        contains: (c) => classSet.has(c),
      },
      getAttribute(k) { return k in this.attrs ? String(this.attrs[k]) : null; },
      setAttribute(k, v) { this.attrs[k] = String(v); },
      removeAttribute(k) { delete this.attrs[k]; },
      hasAttribute(k) { return k in this.attrs; },
      addEventListener(type, fn) { (listeners[type] ||= []).push(fn); },
      dispatch(type, ev = {}) {
        const event = { preventDefault() { event.defaultPrevented = true; }, ...ev };
        (listeners[type] || []).forEach((fn) => fn(event));
        return event;
      },
      focus() { doc.activeElement = this; },
      scrollIntoView(opts) { scrollCalls.push({ el: this, opts }); },
      querySelector(sel) { return this._q ? this._q(sel) : null; },
      querySelectorAll(sel) { return this._qa ? this._qa(sel) : []; },
      closest(sel) { return this._closest ? this._closest(sel) : null; },
    };
    return el;
  };

  const tabDefs = [
    ["dl-tab-arch", "arch"],
    ["dl-tab-deb", "deb"],
    ["dl-tab-rpm", "rpm"],
    ["dl-tab-flatpak", "flatpak"],
  ];
  const tabs = tabDefs.map(([id, distro], idx) => {
    const t = mkEl("button", { id, role: "tab", "aria-selected": idx === 0 ? "true" : "false" });
    t.dataset.distro = distro;
    return t;
  });
  const panels = tabDefs.map(([id, distro], idx) => {
    const p = mkEl("div", { role: "tabpanel", "aria-labelledby": id, tabindex: "0" });
    p.dataset.distroPanel = distro;
    p.hidden = idx === 0 ? false : "until-found";
    p._closest = (sel) => (sel === '[role="tabpanel"]' ? p : null);
    return p;
  });
  const tablist = mkEl("div", { role: "tablist" });
  tablist._qa = (sel) => (sel === '[role="tab"]' ? tabs : []);
  const tabsGroup = mkEl("div", { "data-tabs": "" });
  tabsGroup.children = [tablist, ...panels];
  tabsGroup._q = (sel) => (sel === '[role="tablist"]' ? tablist : null);

  const radios = ["x64", "arm64"].map((arch, idx) => {
    const r = mkEl("button", { id: "dl-arch-" + arch, role: "radio", "aria-checked": idx === 0 ? "true" : "false" });
    r.dataset.arch = arch;
    return r;
  });
  const archGroup = mkEl("div", { role: "radiogroup" });
  archGroup._qa = (sel) => (sel === '[role="radio"]' ? radios : []);
  const archSlots = ["x64", "arm64"].map((arch, idx) => {
    const s = mkEl("div");
    s.dataset.archSlot = arch;
    s.hidden = idx === 0 ? false : "until-found";
    s._closest = (sel) => (sel === "[data-arch-slot]" ? s : null);
    return s;
  });

  const makeBox = (withDetails = false) => {
    const code = mkEl("code");
    const btn = mkEl("button", { "data-copy": "" });
    btn.dataset.i18n = "dl.copy";
    btn.textContent = "Copy command";
    const details = withDetails ? mkEl("details", { hidden: true }) : null;
    const box = mkEl("div");
    box._q = (sel) => (sel === "code" ? code : sel === "button[data-copy]" ? btn : null);
    box._closest = (sel) => (sel === "details" ? details : null);
    box._code = code;
    box._btn = btn;
    box._details = details;
    btn._closest = (sel) => (sel === ".cmd-box" ? box : null);
    return box;
  };
  const slotCmdBoxes = {};
  const slotOneBoxes = {};
  for (const id of ["arch-x64", "deb-x64", "deb-arm64", "rpm-x64", "rpm-arm64", "flatpak-x64", "flatpak-arm64"]) {
    slotCmdBoxes[id] = makeBox(false);
    slotOneBoxes[id] = makeBox(true);
  }
  const verifyBoxes = { sha: makeBox(), attest: makeBox(), bundle: makeBox() };
  const verifyFiles = [mkEl("span"), mkEl("span")];
  const versionBadge = mkEl("code");
  const tabJumper = mkEl("button");
  tabJumper.dataset.tabTarget = "dl-tab-flatpak";
  const archJumper = mkEl("button");
  archJumper.dataset.archTarget = "dl-arch-x64";

  const copyButtons = [
    slotCmdBoxes["arch-x64"]._btn,
    slotCmdBoxes["deb-x64"]._btn,
  ];

  let prependCalls = 0;
  const platformParent = { prepend() { prependCalls++; } };
  const platformCards = Object.fromEntries(
    ["android", "ios", "macos", "windows", "linux", "cli"].map((p) => {
      const card = mkEl("li", { "data-platform": p });
      card.parentElement = platformParent;
      return [p, card];
    }),
  );
  const appendedToBody = [];

  const linuxHub = mkEl("div");
  linuxHub._q = (sel) => {
    if (sel === "[data-tabs]") return tabsGroup;
    if (sel === "[data-arch-group]") return archGroup;
    if (sel === "[data-verify-file]") return verifyFiles[0];
    let m = /^a\[data-i18n="([^"]+)"\]$/.exec(sel);
    if (m && links[m[1]]) return mkEl("a", { href: links[m[1]] });
    m = /^\[data-slot-cmd="([^"]+)"\]$/.exec(sel);
    if (m) return slotCmdBoxes[m[1]] || null;
    m = /^\[data-slot-oneline="([^"]+)"\]$/.exec(sel);
    if (m) return slotOneBoxes[m[1]] || null;
    m = /^\[data-verify-cmd="([^"]+)"\]$/.exec(sel);
    if (m) return verifyBoxes[m[1]] || null;
    return null;
  };
  linuxHub._qa = (sel) => {
    if (sel === "[data-arch-slot]") return archSlots;
    if (sel === "[data-verify-file]") return verifyFiles;
    if (sel === "[data-arch-target]") return [archJumper];
    return [];
  };

  const byId = Object.fromEntries([...tabs, ...radios].map((el) => [el.id, el]));
  const doc = {
    body: {
      dataset: { page: "download", copied: "Copied" },
      append(el) { appendedToBody.push(el); },
    },
    documentElement: { lang: "en", dir },
    title: "Download TotalDrop",
    activeElement: null,
    getElementById: (id) => byId[id] || null,
    createElement: (tag) => mkEl(tag),
    querySelector(sel) {
      if (sel === "[data-linux-hub]") return linuxHub;
      const m = /^\[data-platform="([^"]+)"\]$/.exec(sel);
      if (m) return platformCards[m[1]] || null;
      return null;
    },
    querySelectorAll(sel) {
      if (sel === "[data-platform]") return Object.values(platformCards);
      if (sel === "[data-tabs]") return [tabsGroup];
      if (sel === "[data-tab-target]") return [tabJumper];
      if (sel === "[data-linux-version]") return [versionBadge];
      if (sel === "[data-i18n]") return copyButtons;
      if (sel === "button[data-copy]") return copyButtons;
      return [];
    },
  };

  const clipboardWrites = [];
  const win = {
    document: doc,
    navigator: {
      userAgent: ua,
      languages: ["en"],
      clipboard: {
        writeText(text) {
          clipboardWrites.push(text);
          return Promise.resolve();
        },
      },
    },
    location: { pathname: "/download/", hostname: "download.totaldrop.app", search: "", hash: "", origin: "https://download.totaldrop.app" },
    addEventListener() {},
    matchMedia: () => ({ matches: false }),
    requestAnimationFrame(fn) { rafs.push(fn); },
    setTimeout(fn, ms) {
      const id = nextTimerId++;
      timeouts.push({ id, fn, ms });
      return id;
    },
    clearTimeout(id) { cancelledTimers.add(id); },
    URL,
    Intl,
  };
  win.window = win;
  vm.runInNewContext(js, win);

  return {
    doc,
    win,
    tabs,
    panels,
    tablist,
    tabsGroup,
    radios,
    archGroup,
    archSlots,
    linuxHub,
    slotCmdBoxes,
    slotOneBoxes,
    verifyBoxes,
    verifyFiles,
    versionBadge,
    tabJumper,
    archJumper,
    platformCards,
    copyButtons,
    appendedToBody,
    clipboardWrites,
    scrollCalls,
    flushRaf() { while (rafs.length) rafs.shift()(); },
    runTimer(index) {
      const entry = timeouts[index];
      if (entry && !cancelledTimers.has(entry.id)) entry.fn();
    },
    timeouts,
    getPrependCalls: () => prependCalls,
  };
}

test("download page exposes guided Linux hub with accessible controls, no-JS safety, and 7 release links", () => {
  const html = read("site/public/download/index.html");
  assert.match(html, /class="dl-linux-hub"\s+data-linux-hub/);
  assert.match(html, /role="radiogroup"\s+data-arch-group/);
  for (const arch of ["x64", "arm64"]) {
    assert.match(html, new RegExp(`role="radio"[^>]+data-arch="${arch}"`));
  }
  for (const distro of ["arch", "deb", "rpm", "flatpak"]) {
    assert.match(html, new RegExp(`role="tab"[^>]+data-distro="${distro}"`));
    assert.match(html, new RegExp(`role="tabpanel"[^>]+tabindex="0"[^>]+data-distro-panel="${distro}"`));
  }
  assert.doesNotMatch(html, /role="tab"[^>]+aria-controls=/, "tabs omit aria-controls per WAI-ARIA/modern-web-guidance");
  assert.doesNotMatch(html, /<summary\b[^>]*>(?:(?!<\/summary>)[\s\S])*?<h[1-6]\b/i, "no headings inside <summary>");
  assert.match(html, /flatpak remote-add --user --if-not-exists flathub https:\/\/dl\.flathub\.org\/repo\/flathub\.flatpakrepo/);
  assert.match(html, /org\.kde\.Platform\/\/6\.11/);
  assert.match(html, /Ubuntu 24\.04 LTS/);
  assert.match(html, /Fedora 43/);

  // 806-R1: Step 3 static fallback uses explicit placeholders (no broken totaldrop-* glob) and links to Releases.
  assert.doesNotMatch(html, /gh attestation verify[^\n<]*totaldrop-\*/, "static attestation commands must not use broken totaldrop-* glob");
  assert.match(html, /gh attestation verify ~\/Downloads\/&lt;package-file&gt; --repo totaldrop-app\/totaldrop/);
  assert.match(html, /--bundle totaldrop-linux-&lt;version&gt;\.sigstore\.json/);
  assert.match(html, /awk -v f=&lt;package-file&gt; '\$2 == f' SHA256SUMS \| sha256sum -c -/);
  assert.match(html, /<a href="https:\/\/github\.com\/totaldrop-app\/totaldrop\/releases" data-i18n="dl\.all">/);

  // 806-R2: All 7 JS-only one-liner disclosures start hidden in HTML so blocked/failed JS never shows empty boxes.
  const jsOnlyDetails = html.match(/<details class="dl-disclosure dl-js-only"[^>]*>/g) || [];
  assert.equal(jsOnlyDetails.length, 7);
  for (const tag of jsOnlyDetails) {
    assert.match(tag, /\bhidden\b/, `missing hidden attribute on ${tag}`);
  }

  // 806-R6: Every copy button and every <pre role="group"> links via aria-describedby to a unique existing ID.
  const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
  assert.equal(new Set(ids).size, ids.length, "download/index.html must have unique id attributes");
  const idSet = new Set(ids);
  const copyTags = html.match(/<button class="copy"[^>]*>/g) || [];
  assert.equal(copyTags.length, 25);
  for (const tag of copyTags) {
    const m = /\baria-describedby="([^"]+)"/.exec(tag);
    assert.ok(m && idSet.has(m[1]), `copy button missing valid aria-describedby: ${tag}`);
  }
  const preTags = html.match(/<pre\b[^>]*role="group"[^>]*>/g) || [];
  assert.equal(preTags.length, 26);
  for (const tag of preTags) {
    const m = /\baria-describedby="([^"]+)"/.exec(tag);
    assert.ok(m && idSet.has(m[1]), `<pre role="group"> missing valid aria-describedby: ${tag}`);
  }

  const releaseLinks = html.match(/https:\/\/github\.com\/totaldrop-app\/totaldrop\/releases\/download\/linux-v[^"']+/g) || [];
  assert.equal(releaseLinks.length, 7, "exactly 7 canonical Linux release links must remain for tools/linux-release-links.mjs");
});

test("styles.css keeps .yours out of flow, zero chrome on hidden=until-found containers, and no-JS reveal", () => {
  const css = read("site/public/styles.css");
  assert.match(css, /\.platform\s*\{[^}]*position:\s*relative;/);
  assert.match(css, /\.yours\s*\{[^}]*position:\s*absolute;/);
  assert.match(css, /\.yours\s*\{[^}]*white-space:\s*nowrap;/);
  assert.match(css, /\.yours\s*\{[^}]*text-overflow:\s*ellipsis;/);
  assert.match(css, /\.dl-arch-slot\s*\{[^}]*margin:\s*0;[^}]*padding:\s*0;[^}]*border:\s*0;/);
  assert.match(css, /@media\s*\(scripting:\s*none\)[\s\S]*?\.dl-arch-slot\[hidden="until-found"\]\s*\{\s*display:\s*block;\s*content-visibility:\s*visible;\s*\}/);
});

test("app.js keeps platform cards in place, pins HTTPS curl and target-scoped sha256sum, and reveals hydrated one-liners", () => {
  const js = read("site/public/app.js");
  assert.doesNotMatch(js, /mine\.parentElement\.prepend|cli\.parentElement\.prepend/, "app.js must not reorder .platform cards after paint");
  assert.match(js, /b\.closest\("\.cmd-box"\)/, "copy fallback resolves <pre> inside .cmd-box");
  assert.match(js, /addEventListener\("beforematch"/, "hidden=until-found panels sync on beforematch");

  const app = bootDownloadApp();
  assert.ok(app.platformCards.linux.classList.contains("is-yours"), "Linux visitor highlights Linux card in place");
  assert.ok(!app.platformCards.cli.classList.contains("is-yours"), "Linux visitor does not dual-highlight CLI");
  assert.match(app.versionBadge.textContent, /^0\.\d+\.\d+/);

  assert.match(app.slotCmdBoxes["arch-x64"]._btn.dataset.copy, /^sudo pacman -U ~\/Downloads\/totaldrop-[^\s]+\.pkg\.tar\.zst$/);
  assert.match(app.slotCmdBoxes["deb-x64"]._btn.dataset.copy, /^sudo apt install ~\/Downloads\/totaldrop_[^\s]+_amd64\.deb$/);
  assert.match(app.slotCmdBoxes["deb-arm64"]._btn.dataset.copy, /^sudo apt install ~\/Downloads\/totaldrop_[^\s]+_arm64\.deb$/);
  assert.match(app.slotCmdBoxes["rpm-x64"]._btn.dataset.copy, /^sudo dnf install ~\/Downloads\/totaldrop-[^\s]+\.x86_64\.rpm$/);
  assert.match(app.slotCmdBoxes["rpm-arm64"]._btn.dataset.copy, /^sudo dnf install ~\/Downloads\/totaldrop-[^\s]+\.aarch64\.rpm$/);
  assert.match(app.slotCmdBoxes["flatpak-x64"]._btn.dataset.copy, /flatpak remote-add --user --if-not-exists flathub .* && flatpak install --user ~\/Downloads\/totaldrop-[^\s]+-x86_64\.flatpak && flatpak run app\.totaldrop\.TotalDrop$/);

  // 806-R2 & 806-R3: All 7 one-line disclosures are unhidden after hydration and enforce HTTPS curl + target-scoped awk/sha256sum.
  for (const [id, box] of Object.entries(app.slotOneBoxes)) {
    assert.equal(box._details.hidden, false, `${id} one-line disclosure should unhide after hydration`);
    const cmd = box._btn.dataset.copy;
    assert.match(cmd, /^curl --proto '=https' --tlsv1\.2 -fLO https:\/\/.* && curl --proto '=https' --tlsv1\.2 -fLO https:\/\/.*\/SHA256SUMS && awk -v f=[^\s]+ '\$2 == f' SHA256SUMS \| sha256sum -c - && /, `${id} one-liner must pin HTTPS curl and target-scoped sha256sum`);
    assert.doesNotMatch(cmd, /--ignore-missing/, `${id} one-liner must not use --ignore-missing`);
  }

  // Unmatched/missing release link leaves its .dl-js-only <details> hidden (806-R2).
  const partialLinks = parseReleaseLinks(read("site/public/download/index.html"));
  delete partialLinks["dl.linux.rpm.arm"];
  const partialApp = bootDownloadApp({ linksOverride: partialLinks });
  assert.equal(partialApp.slotOneBoxes["rpm-arm64"]._details.hidden, true, "unhydrated one-line disclosure must stay hidden");
  assert.equal(partialApp.slotOneBoxes["arch-x64"]._details.hidden, false);

  // Switching to Flatpak + ARM64 updates tabs, slots, and Step 3 verification commands & both [data-verify-file] labels.
  app.tabs[3].dispatch("click");
  app.radios[1].dispatch("click");
  assert.equal(app.tabs[3].getAttribute("aria-selected"), "true");
  assert.equal(app.panels[3].hidden, false);
  assert.equal(app.panels[0].hidden, "until-found");
  assert.equal(app.archSlots[1].hidden, false);
  assert.equal(app.archSlots[0].hidden, "until-found");
  assert.match(app.verifyBoxes.sha._btn.dataset.copy, /^cd ~\/Downloads && curl --proto '=https' --tlsv1\.2 -fLO https:\/\/.*\/SHA256SUMS && awk -v f=[^\s]+aarch64\.flatpak '\$2 == f' SHA256SUMS \| sha256sum -c -$/);
  assert.match(app.verifyBoxes.attest._btn.dataset.copy, /aarch64\.flatpak --repo totaldrop-app\/totaldrop$/);
  assert.match(app.verifyBoxes.bundle._btn.dataset.copy, /^cd ~\/Downloads && curl --proto '=https' --tlsv1\.2 -fLO https:\/\/.*--bundle totaldrop-linux-[0-9.A-Za-z-]+\.sigstore\.json$/);
  for (const label of app.verifyFiles) {
    assert.match(label.textContent, /aarch64\.flatpak$/);
  }

  // Arch + ARM64 falls back to Flatpak ARM64 in Step 3 verification and updates both file labels (806-N3).
  app.tabs[0].dispatch("click");
  assert.match(app.verifyBoxes.attest._btn.dataset.copy, /aarch64\.flatpak --repo totaldrop-app\/totaldrop$/);
  for (const label of app.verifyFiles) {
    assert.match(label.textContent, /aarch64\.flatpak$/);
  }

  // Find-in-page beforematch on a hidden panel switches tabs WITHOUT scrolling the viewport (806-R4).
  const scrollBefore = app.scrollCalls.length;
  app.tabsGroup.dispatch("beforematch", { target: app.panels[1] });
  assert.equal(app.tabs[1].getAttribute("aria-selected"), "true");
  assert.equal(app.panels[1].hidden, false);
  assert.equal(app.scrollCalls.length, scrollBefore, "beforematch must not call scrollIntoView");
  for (const label of app.verifyFiles) {
    assert.match(label.textContent, /arm64\.deb$/);
  }

  // Find-in-page beforematch on an arch slot switches architecture radio (806-R7).
  app.linuxHub.dispatch("beforematch", { target: app.archSlots[0] });
  assert.equal(app.radios[0].getAttribute("aria-checked"), "true");
  assert.equal(app.archSlots[0].hidden, false);
  assert.match(app.verifyFiles[0].textContent, /amd64\.deb$/);
});

test("keyboard navigation (LTR & RTL), inline jumpers, dual desktop highlight, and reportCopy live region work", async () => {
  // LTR keyboard navigation on tabs and arch radios + inline jumpers.
  const ltr = bootDownloadApp({ dir: "ltr" });
  ltr.tabs[0].focus();
  ltr.tablist.dispatch("keydown", { key: "ArrowRight" });
  assert.equal(ltr.tabs[1].getAttribute("aria-selected"), "true");
  assert.equal(ltr.doc.activeElement, ltr.tabs[1]);
  ltr.tablist.dispatch("keydown", { key: "End" });
  assert.equal(ltr.tabs[3].getAttribute("aria-selected"), "true");
  ltr.tablist.dispatch("keydown", { key: "Home" });
  assert.equal(ltr.tabs[0].getAttribute("aria-selected"), "true");
  ltr.tablist.dispatch("keydown", { key: "ArrowLeft" });
  assert.equal(ltr.tabs[3].getAttribute("aria-selected"), "true");

  ltr.radios[0].focus();
  ltr.archGroup.dispatch("keydown", { key: "ArrowRight" });
  assert.equal(ltr.radios[1].getAttribute("aria-checked"), "true");
  assert.equal(ltr.doc.activeElement, ltr.radios[1]);
  ltr.archGroup.dispatch("keydown", { key: "ArrowUp" });
  assert.equal(ltr.radios[0].getAttribute("aria-checked"), "true");
  ltr.archGroup.dispatch("keydown", { key: "ArrowDown" });
  assert.equal(ltr.radios[1].getAttribute("aria-checked"), "true");

  // Inline jumpers switch tab/arch and move focus.
  ltr.tabs[0].dispatch("click");
  ltr.tabJumper.dispatch("click");
  assert.equal(ltr.tabs[3].getAttribute("aria-selected"), "true");
  assert.equal(ltr.doc.activeElement, ltr.tabs[3]);
  ltr.archJumper.dispatch("click");
  assert.equal(ltr.radios[0].getAttribute("aria-checked"), "true");
  assert.equal(ltr.doc.activeElement, ltr.radios[0]);

  // RTL keyboard navigation flips ArrowRight/ArrowLeft on both tabs and arch radiogroup.
  const rtl = bootDownloadApp({ dir: "rtl" });
  rtl.tabs[0].focus();
  rtl.tablist.dispatch("keydown", { key: "ArrowLeft" });
  assert.equal(rtl.tabs[1].getAttribute("aria-selected"), "true");
  rtl.tablist.dispatch("keydown", { key: "ArrowRight" });
  assert.equal(rtl.tabs[0].getAttribute("aria-selected"), "true");

  rtl.radios[0].focus();
  rtl.archGroup.dispatch("keydown", { key: "ArrowLeft" });
  assert.equal(rtl.radios[1].getAttribute("aria-checked"), "true");
  rtl.archGroup.dispatch("keydown", { key: "ArrowRight" });
  assert.equal(rtl.radios[0].getAttribute("aria-checked"), "true");

  // macOS and Windows highlight both their planned desktop card and the CLI card in place.
  const mac = bootDownloadApp({ ua: "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_7)" });
  assert.ok(mac.platformCards.macos.classList.contains("is-yours"));
  assert.ok(mac.platformCards.cli.classList.contains("is-yours"));
  assert.equal(mac.getPrependCalls(), 0);
  const win = bootDownloadApp({ ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)" });
  assert.ok(win.platformCards.windows.classList.contains("is-yours"));
  assert.ok(win.platformCards.cli.classList.contains("is-yours"));
  assert.equal(win.getPrependCalls(), 0);
  // Android and iOS highlight only their own card in place with zero DOM reordering (#730).
  const android = bootDownloadApp({ ua: "Mozilla/5.0 (Linux; Android 15; Pixel 9)" });
  assert.ok(android.platformCards.android.classList.contains("is-yours"));
  assert.ok(!android.platformCards.cli.classList.contains("is-yours"));
  assert.equal(android.getPrependCalls(), 0);
  const ios = bootDownloadApp({ ua: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X)" });
  assert.ok(ios.platformCards.ios.classList.contains("is-yours"));
  assert.ok(!ios.platformCards.cli.classList.contains("is-yours"));
  assert.equal(ios.getPrependCalls(), 0);
  assert.equal(ltr.getPrependCalls(), 0);

  // reportCopy announces via live region and guards overlapping timers with announceSeq (806-N3).
  ltr.copyButtons[0].dispatch("click");
  await new Promise((r) => setImmediate(r));
  ltr.flushRaf();
  assert.equal(ltr.appendedToBody.length, 1);
  const statusEl = ltr.appendedToBody[0];
  assert.equal(statusEl.getAttribute("role"), "status");
  assert.equal(statusEl.getAttribute("aria-live"), "polite");
  assert.equal(statusEl.textContent, "Copied");

  // Second copy on another button toggles NBSP so VoiceOver re-announces, and first timer must not erase it.
  ltr.copyButtons[1].dispatch("click");
  await new Promise((r) => setImmediate(r));
  ltr.flushRaf();
  assert.equal(statusEl.textContent, "Copied\u00a0");
  ltr.runTimer(0);
  assert.equal(statusEl.textContent, "Copied\u00a0", "stale timer from button 0 must not clear button 1 announcement");
  assert.equal(ltr.copyButtons[0].textContent, "Copy command");
  ltr.runTimer(1);
  assert.equal(statusEl.textContent, "");
});

test("build.mjs isolates technical LTR runs with <bdi dir=\"ltr\"> on all 4 RTL locales without corrupting Hebrew prefixes or <title>", () => {
  const html = read("site/public/download/index.html");
  for (const tag of ["ar", "fa", "he", "ur"]) {
    const dict = JSON.parse(read(`site/public/i18n/${tag}.json`));
    const out = translate(html, tag, dict);
    assert.match(out, new RegExp(`<html lang="${tag}" dir="rtl">`));
    assert.match(out, /<bdi dir="ltr">~\/Downloads\/<\/bdi>/, `${tag} must isolate ~/Downloads/`);
    assert.match(out, /<bdi dir="ltr">\.\/<\/bdi>/, `${tag} must isolate ./`);
    assert.match(out, /<bdi dir="ltr">--user<\/bdi>/, `${tag} must isolate --user`);
    assert.match(out, /<bdi dir="ltr">org\.kde\.Platform\/\/6\.11<\/bdi>/, `${tag} must isolate Flatpak runtime`);
    assert.match(out, /<summary data-i18n="dl\.linux\.help\.runtime\.t"><bdi dir="rtl">[^<]*<bdi dir="ltr">org\.kde\.Platform\/\/6\.11<\/bdi>[^<]*<\/bdi><\/summary>/, `${tag} flex summary must keep isolated text in one <bdi dir="rtl"> flex item`);
    assert.match(out, /<bdi dir="ltr">\.deb<\/bdi>/, `${tag} must isolate .deb`);
    assert.match(out, /<bdi dir="ltr">\.rpm<\/bdi>/, `${tag} must isolate .rpm`);
    assert.match(out, /<bdi dir="ltr">nautilus -q<\/bdi>/, `${tag} must isolate nautilus -q`);
    const title = /<title>([^<]*)<\/title>/.exec(out);
    assert.ok(title && !title[1].includes("<bdi"), `${tag} <title> must remain plain text`);
    if (tag === "he") {
      assert.doesNotMatch(out, /<bdi dir="ltr">-Flatpak<\/bdi>/, "Hebrew prefix ב-Flatpak must not be split");
      assert.doesNotMatch(out, /<bdi dir="ltr">-Fedora<\/bdi>/, "Hebrew prefix ל-Fedora must not be split");
    }
  }
});

test("all 35 locales translate every dl.* key in en.json, keep keys sorted, and drop orphan dl.* keys", () => {
  const dir = join(root, "site", "public", "i18n");
  const en = JSON.parse(read("site/public/i18n/en.json"));
  const dlKeys = Object.keys(en).filter((k) => k.startsWith("dl."));
  const orphans = ["dl.linux.arm", "dl.linux.r1", "dl.verify.v4", "dl.verify.v5"];
  const files = readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35);
  for (const file of files) {
    const dict = JSON.parse(readFileSync(join(dir, file), "utf8"));
    const keys = Object.keys(dict);
    assert.deepEqual(keys, [...keys].sort(), `${file} keys must be sorted alphabetically`);
    for (const orphan of orphans) {
      assert.equal(orphan in dict, false, `${file} must not contain orphan key ${orphan}`);
    }
    for (const key of dlKeys) {
      assert.equal(typeof dict[key], "string", `${file} missing ${key}`);
      assert.ok(dict[key].trim().length > 0, `${file} empty ${key}`);
    }
  }
});

test("OS console tabs auto-select by device and respond to URL hash and hashchange", () => {
  const js = read("site/public/app.js");
  const bootOsTabs = ({ ua, hash = "" }) => {
    const winListeners = {};
    const mkEl = (tag, attrs = {}) => {
      const listeners = {};
      const classSet = new Set();
      return {
        tagName: tag.toUpperCase(),
        id: attrs.id || "",
        attrs: { ...attrs },
        dataset: {},
        children: [],
        hidden: attrs.hidden ?? false,
        tabIndex: 0,
        textContent: "",
        classList: {
          add: (...c) => c.forEach((x) => classSet.add(x)),
          remove: (...c) => c.forEach((x) => classSet.delete(x)),
          contains: (c) => classSet.has(c),
        },
        getAttribute(k) { return k in this.attrs ? String(this.attrs[k]) : null; },
        setAttribute(k, v) { this.attrs[k] = String(v); },
        removeAttribute(k) { delete this.attrs[k]; },
        hasAttribute(k) { return k in this.attrs; },
        addEventListener(type, fn) { (listeners[type] ||= []).push(fn); },
        matches(sel) { return sel === "[data-os-panel]" && "osPanel" in this.dataset; },
        querySelector() { return null; },
        querySelectorAll() { return []; },
        closest() { return null; },
        focus() {},
        scrollIntoView() {},
      };
    };
    const calls = { focused: [], scrolled: [] };
    const osKeys = ["linux", "android", "cli", "soon"];
    const tabs = osKeys.map((k, idx) => {
      const t = mkEl("button", { id: `os-tab-${k}`, role: "tab", "aria-selected": idx === 0 ? "true" : "false" });
      t.dataset.osTab = k;
      t.focus = () => calls.focused.push(k);
      t.scrollIntoView = () => calls.scrolled.push(k);
      return t;
    });
    const panels = osKeys.map((k, idx) => {
      const p = mkEl("div", { role: "tabpanel", "aria-labelledby": `os-tab-${k}`, tabindex: "0" });
      p.dataset.osPanel = k;
      p.hidden = idx === 0 ? false : "until-found";
      return p;
    });
    const tablist = mkEl("div", { role: "tablist" });
    tablist.querySelectorAll = (sel) => (sel === '[role="tab"]' ? tabs : []);
    const osGroup = mkEl("div", { "data-os-tabs": "" });
    osGroup.children = [tablist, ...panels];
    osGroup.querySelector = (sel) => (sel === ':scope > [role="tablist"]' || sel === '[role="tablist"]' ? tablist : null);
    const platformCards = Object.fromEntries(
      ["android", "ios", "macos", "windows", "linux", "cli"].map((p) => [p, mkEl("li", { "data-platform": p })]),
    );
    const location = { pathname: "/download/", hostname: "download.totaldrop.app", search: "", hash, origin: "https://download.totaldrop.app" };
    const win = {
      document: {
        body: { dataset: { page: "download" }, append() {} },
        documentElement: { lang: "en", dir: "ltr" },
        title: "Download TotalDrop",
        activeElement: null,
        getElementById: (id) => tabs.find((t) => t.id === id) || null,
        createElement: (tag) => mkEl(tag),
        querySelector: (sel) => {
          if (sel === "[data-os-tabs]") return osGroup;
          const m = /^\[data-platform="([^"]+)"\]$/.exec(sel);
          return m ? platformCards[m[1]] || null : null;
        },
        querySelectorAll: (sel) => (sel === "[data-platform]" ? Object.values(platformCards) : []),
      },
      navigator: { userAgent: ua, languages: ["en"] },
      location,
      addEventListener: (type, fn) => { (winListeners[type] ||= []).push(fn); },
      matchMedia: () => ({ matches: false }),
      requestAnimationFrame: (fn) => fn(),
      setTimeout: () => 1,
      clearTimeout() {},
      URL,
      Intl,
    };
    const docListeners = {};
    const origAdd = win.document.addEventListener;
    win.document.addEventListener = (type, fn) => {
      (docListeners[type] ||= []).push(fn);
      if (typeof origAdd === "function") origAdd(type, fn);
    };
    win.window = win;
    vm.runInNewContext(js, win);
    const selected = () => tabs.find((t) => t.getAttribute("aria-selected") === "true")?.dataset.osTab;
    const setHash = (next) => {
      location.hash = next;
      (winListeners.hashchange || []).forEach((fn) => fn());
    };
    const clickHashLink = (href, extra = {}) => {
      const link = { getAttribute: (k) => (k === "href" ? href : null) };
      const target = { closest: (sel) => (sel === 'a[href^="#"]' ? link : null) };
      const ev = { target, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...extra };
      (docListeners.click || []).forEach((fn) => fn(ev));
      return ev;
    };
    return { selected, panels, setHash, clickHashLink, calls };
  };

  assert.equal(bootOsTabs({ ua: "Mozilla/5.0 (X11; Linux x86_64)" }).selected(), "linux");
  assert.equal(bootOsTabs({ ua: "Mozilla/5.0 (Linux; Android 15; Pixel 9)" }).selected(), "android");
  assert.equal(bootOsTabs({ ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)" }).selected(), "cli");
  assert.equal(bootOsTabs({ ua: "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_7)" }).selected(), "cli");
  assert.equal(bootOsTabs({ ua: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X)" }).selected(), "soon");

  const hashed = bootOsTabs({ ua: "Mozilla/5.0 (Linux; Android 15; Pixel 9)", hash: "#cli" });
  assert.equal(hashed.selected(), "cli");
  assert.equal(hashed.panels[2].hidden, false);
  assert.equal(hashed.panels[1].hidden, "until-found");
  assert.deepEqual(hashed.calls.scrolled, []);

  hashed.setHash("#android");
  assert.equal(hashed.selected(), "android");
  assert.equal(hashed.panels[1].hidden, false);
  assert.equal(hashed.panels[2].hidden, "until-found");
  assert.deepEqual(hashed.calls.focused, ["android"]);
  assert.deepEqual(hashed.calls.scrolled, ["android"]);

  // Re-clicking #android when location.hash is already #android still scrolls/focuses the tab.
  const normalClick = hashed.clickHashLink("#android");
  assert.equal(normalClick.defaultPrevented, true);
  assert.deepEqual(hashed.calls.focused, ["android", "android"]);
  assert.deepEqual(hashed.calls.scrolled, ["android", "android"]);

  // Modified or non-primary clicks must keep default browser navigation behavior.
  for (const mod of [{ ctrlKey: true }, { metaKey: true }, { shiftKey: true }, { altKey: true }, { button: 1 }, { defaultPrevented: true }]) {
    const ev = hashed.clickHashLink("#cli", mod);
    assert.equal(hashed.selected(), "android", `click with ${JSON.stringify(mod)} must not switch tab`);
    if (!mod.defaultPrevented) {
      assert.equal(ev.defaultPrevented, false, `click with ${JSON.stringify(mod)} must not call preventDefault`);
    }
  }
  assert.deepEqual(hashed.calls.focused, ["android", "android"]);
  assert.deepEqual(hashed.calls.scrolled, ["android", "android"]);

  // Unrelated anchor jumps must not reset a manually selected OS tab.
  hashed.setHash("#cli");
  assert.equal(hashed.selected(), "cli");
  for (const anchor of ["#languages", "#dl-new", "#dl-req", "#dl-verify", "#dl-troubleshoot"]) {
    hashed.setHash(anchor);
    assert.equal(hashed.selected(), "cli", `${anchor} must keep manual OS tab`);
  }
});

// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Regression tests for the guided /download/ Linux installation hub (#788):
// - zero-CLS in-place device highlight (no .platform prepend reordering);
// - accessible WAI-ARIA distro tabs + architecture radiogroup with hidden="until-found";
// - Flathub --user remote prerequisite and Qt 6.8 / LTS callouts;
// - dynamic command hydration from the 7 canonical Linux release links;
// - 35-language parity for every dl.* key.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(root, p), "utf8");

test("download page exposes guided Linux hub with 4 distro tabs, 2 arch radios, and Flathub/Qt callouts", () => {
  const html = read("site/public/download/index.html");
  assert.match(html, /class="dl-linux-hub"\s+data-linux-hub/);
  assert.match(html, /role="radiogroup"\s+data-arch-group/);
  for (const arch of ["x64", "arm64"]) {
    assert.match(html, new RegExp(`role="radio"[^>]+data-arch="${arch}"`));
  }
  for (const distro of ["arch", "deb", "rpm", "flatpak"]) {
    assert.match(html, new RegExp(`role="tab"[^>]+data-distro="${distro}"`));
    assert.match(html, new RegExp(`role="tabpanel"[^>]+data-distro-panel="${distro}"`));
  }
  assert.doesNotMatch(html, /role="tab"[^>]+aria-controls=/, "tabs omit aria-controls per WAI-ARIA/modern-web-guidance");
  assert.doesNotMatch(html, /<summary\b[^>]*>(?:(?!<\/summary>)[\s\S])*?<h[1-6]\b/i, "no headings inside <summary>");
  assert.match(html, /flatpak remote-add --user --if-not-exists flathub https:\/\/dl\.flathub\.org\/repo\/flathub\.flatpakrepo/);
  assert.match(html, /org\.kde\.Platform\/\/6\.11/);
  assert.match(html, /Ubuntu 24\.04 LTS/);
  assert.match(html, /Fedora 43/);
  const releaseLinks = html.match(/https:\/\/github\.com\/totaldrop-app\/totaldrop\/releases\/download\/linux-v[^"']+/g) || [];
  assert.equal(releaseLinks.length, 7, "exactly 7 canonical Linux release links must remain for tools/linux-release-links.mjs");
});

test("styles.css keeps .yours out of flow, zero chrome on hidden=until-found containers, and no-JS reveal", () => {
  const css = read("site/public/styles.css");
  assert.match(css, /\.yours\s*\{[^}]*position:\s*absolute;/);
  assert.match(css, /\.dl-arch-slot\s*\{[^}]*margin:\s*0;[^}]*padding:\s*0;[^}]*border:\s*0;/);
  assert.match(css, /@media\s*\(scripting:\s*none\)[\s\S]*?\.dl-arch-slot\[hidden="until-found"\]\s*\{\s*display:\s*block;\s*content-visibility:\s*visible;\s*\}/);
});

test("app.js keeps platform cards in place (zero CLS), handles tabs/arch/beforematch, and hydrates all 7 release commands", () => {
  const js = read("site/public/app.js");
  assert.doesNotMatch(js, /mine\.parentElement\.prepend|cli\.parentElement\.prepend/, "app.js must not reorder .platform cards after paint");
  assert.match(js, /b\.closest\("\.cmd-box"\)/, "copy fallback resolves <pre> inside .cmd-box");
  assert.match(js, /addEventListener\("beforematch"/, "hidden=until-found panels sync on beforematch");

  const html = read("site/public/download/index.html");
  const links = {};
  for (const m of html.matchAll(/<a[^>]+href="(https:\/\/github\.com\/totaldrop-app\/totaldrop\/releases\/download\/[^"]+)"[^>]+data-i18n="(dl\.linux\.[a-z.]+)"/g)) {
    links[m[2]] = m[1];
  }
  assert.equal(Object.keys(links).length, 7);

  // Build minimal DOM harness for [data-tabs] + [data-linux-hub] + [data-platform].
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
      dispatch(type, ev = {}) { (listeners[type] || []).forEach((fn) => fn(ev)); },
      focus() { doc.activeElement = this; },
      scrollIntoView() {},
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
    const p = mkEl("div", { role: "tabpanel", "aria-labelledby": id });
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

  const makeBox = () => {
    const code = mkEl("code");
    const btn = mkEl("button");
    const box = mkEl("div");
    box._q = (sel) => (sel === "code" ? code : sel === "button[data-copy]" ? btn : null);
    box._code = code;
    box._btn = btn;
    return box;
  };
  const slotCmdBoxes = {};
  const slotOneBoxes = {};
  for (const id of ["arch-x64", "deb-x64", "deb-arm64", "rpm-x64", "rpm-arm64", "flatpak-x64", "flatpak-arm64"]) {
    slotCmdBoxes[id] = makeBox();
    slotOneBoxes[id] = makeBox();
  }
  const verifyBoxes = { sha: makeBox(), attest: makeBox(), bundle: makeBox() };
  const verifyFile = mkEl("span");
  const versionBadge = mkEl("code");
  const linuxCard = mkEl("li", { "data-platform": "linux" });
  const cliCard = mkEl("li", { "data-platform": "cli" });

  const linuxHub = mkEl("div");
  linuxHub._q = (sel) => {
    if (sel === "[data-tabs]") return tabsGroup;
    if (sel === "[data-arch-group]") return archGroup;
    if (sel === "[data-verify-file]") return verifyFile;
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
  linuxHub._qa = (sel) => (sel === "[data-arch-slot]" ? archSlots : []);

  const byId = Object.fromEntries([...tabs, ...radios].map((el) => [el.id, el]));
  const doc = {
    body: { dataset: { page: "download", copied: "Copied" }, append() {} },
    documentElement: { lang: "en", dir: "ltr" },
    title: "Download TotalDrop",
    activeElement: null,
    getElementById: (id) => byId[id] || null,
    createElement: (tag) => mkEl(tag),
    querySelector(sel) {
      if (sel === "[data-linux-hub]") return linuxHub;
      if (sel === '[data-platform="linux"]') return linuxCard;
      if (sel === '[data-platform="cli"]') return cliCard;
      return null;
    },
    querySelectorAll(sel) {
      if (sel === "[data-platform]") return [linuxCard, cliCard];
      if (sel === "[data-tabs]") return [tabsGroup];
      if (sel === "[data-linux-version]") return [versionBadge];
      return [];
    },
  };

  const win = {
    document: doc,
    navigator: { userAgent: "Mozilla/5.0 (X11; Linux x86_64)", languages: ["en"] },
    location: { pathname: "/download/", hostname: "download.totaldrop.app", search: "", hash: "", origin: "https://download.totaldrop.app" },
    addEventListener() {},
    matchMedia: () => ({ matches: false }),
    URL,
    Intl,
  };
  win.window = win;
  vm.runInNewContext(js, win);

  assert.ok(linuxCard.classList.contains("is-yours"), "Linux visitor highlights Linux card in place");
  assert.match(versionBadge.textContent, /^0\.\d+\.\d+/);
  assert.match(slotCmdBoxes["arch-x64"]._btn.dataset.copy, /^sudo pacman -U ~\/Downloads\/totaldrop-[^\s]+\.pkg\.tar\.zst$/);
  assert.match(slotCmdBoxes["deb-x64"]._btn.dataset.copy, /^sudo apt install ~\/Downloads\/totaldrop_[^\s]+_amd64\.deb$/);
  assert.match(slotCmdBoxes["deb-arm64"]._btn.dataset.copy, /^sudo apt install ~\/Downloads\/totaldrop_[^\s]+_arm64\.deb$/);
  assert.match(slotCmdBoxes["rpm-x64"]._btn.dataset.copy, /^sudo dnf install ~\/Downloads\/totaldrop-[^\s]+\.x86_64\.rpm$/);
  assert.match(slotCmdBoxes["rpm-arm64"]._btn.dataset.copy, /^sudo dnf install ~\/Downloads\/totaldrop-[^\s]+\.aarch64\.rpm$/);
  assert.match(slotCmdBoxes["flatpak-x64"]._btn.dataset.copy, /flatpak remote-add --user --if-not-exists flathub .* && flatpak install --user ~\/Downloads\/totaldrop-[^\s]+-x86_64\.flatpak && flatpak run app\.totaldrop\.TotalDrop$/);
  assert.match(slotOneBoxes["flatpak-arm64"]._btn.dataset.copy, /^curl -fLO https:\/\/.*aarch64\.flatpak && curl -fLO https:\/\/.*\/SHA256SUMS && sha256sum -c --ignore-missing SHA256SUMS && flatpak remote-add --user/);

  // Switching to Flatpak + ARM64 updates tabs, slots, and Step 3 verification commands.
  tabs[3].dispatch("click");
  radios[1].dispatch("click");
  assert.equal(tabs[3].getAttribute("aria-selected"), "true");
  assert.equal(panels[3].hidden, false);
  assert.equal(panels[0].hidden, "until-found");
  assert.equal(archSlots[1].hidden, false);
  assert.equal(archSlots[0].hidden, "until-found");
  assert.match(verifyBoxes.attest._btn.dataset.copy, /aarch64\.flatpak --repo totaldrop-app\/totaldrop$/);
  assert.match(verifyBoxes.bundle._btn.dataset.copy, /--bundle totaldrop-linux-[0-9.a-z-]+\.sigstore\.json$/);

  // Find-in-page beforematch on a hidden panel switches back to that distro tab.
  tabsGroup.dispatch("beforematch", { target: panels[1] });
  assert.equal(tabs[1].getAttribute("aria-selected"), "true");
  assert.equal(panels[1].hidden, false);
  assert.match(verifyFile.textContent, /arm64\.deb$/);
});

test("all 35 locales translate every dl.* key in en.json", () => {
  const dir = join(root, "site", "public", "i18n");
  const en = JSON.parse(read("site/public/i18n/en.json"));
  const dlKeys = Object.keys(en).filter((k) => k.startsWith("dl."));
  const files = readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35);
  for (const file of files) {
    const dict = JSON.parse(readFileSync(join(dir, file), "utf8"));
    for (const key of dlKeys) {
      assert.equal(typeof dict[key], "string", `${file} missing ${key}`);
      assert.ok(dict[key].trim().length > 0, `${file} empty ${key}`);
    }
  }
});

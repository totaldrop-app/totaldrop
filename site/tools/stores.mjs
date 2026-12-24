// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Validates site/stores/stores.json plus the split-licensed icon catalogs and
// renders the flagship store strip (site/public/index.html) and full 24-channel
// directory (site/public/download/index.html).
//
//   node site/tools/stores.mjs --write   # rewrite marker-delimited HTML blocks
//   node site/tools/stores.mjs           # verify catalog, invariants, and sync
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const ACTIVE_STATUSES = new Set(["available", "beta"]);
const UNRELEASED_STATUSES = new Set(["in-preparation", "planned"]);
const CHANNEL_TYPES = new Set([
  "official-store",
  "project-releases",
  "project-repo",
  "distribution-repo",
  "community-repo",
  "registry",
]);
const SAFE_PATH_RE = /^[MmLlHhVvCcSsQqTtZzAa0-9.,eE+\s-]+$/;
const SAFE_HREF_RE = /^(?:#[a-zA-Z0-9_-]+|mailto:[^\s"'<>]+|https:\/\/[^\s"'<>]+)$/;
const SLUG_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

export const ENGLISH_COPY = {
  "dl.beta": "Beta",
  "dl.ready": "Available",
  "rm.later.when": "2027",
  "stores.arch.crates": "8 Linux arches, macOS and Windows",
  "stores.arch.distro": "Distribution build matrix",
  "stores.arch.github": "Arch x86_64 only today",
  "stores.arch.nix": "Nixpkgs Qt 6 platforms",
  "stores.arch.rpm": "plus armv7hl and riscv64 on openSUSE",
  "stores.attribution":
    "Store names and marks belong to their respective owners. TotalDrop is not affiliated with Valve, Apple, Google, or Microsoft.",
  "stores.cat.apple.d":
    "Requires a paid Apple Developer account (99 USD a year) to sign, notarise and publish.",
  "stores.cat.apple.t": "Apple",
  "stores.cat.bsd.cta": "Open command-line instructions",
  "stores.cat.bsd.d":
    "BSD port bootstraps, Homebrew and Rust registry publishing for the headless totaldrop CLI.",
  "stores.cat.bsd.note":
    "The totaldrop command-line client is already available today via Cargo from GitHub and bundled inside Linux packages.",
  "stores.cat.bsd.t": "BSD and CLI",
  "stores.cat.linux.d":
    "Direct packages on GitHub Releases today, plus stores, signed repositories and distribution channels in preparation.",
  "stores.cat.linux.t": "Linux",
  "stores.cat.mobile.d":
    "Android today via invite-only closed beta on Google Play, with community distribution planned.",
  "stores.cat.mobile.t": "Mobile, TV and wearables",
  "stores.cat.windows.d":
    "Native Windows 11 app on the Microsoft Store and CLI packages for winget and Scoop.",
  "stores.cat.windows.t": "Windows",
  "stores.cta.github": "Open GitHub Releases",
  "stores.cta.play": "Go to Android beta instructions",
  "stores.eyebrow": "All platforms and channels",
  "stores.format.oneClickRpm": "One-click RPM",
  "stores.lede":
    "Reachable channels appear in full contrast and link directly to their instructions. Channels not yet published are dimmed and non-clickable until verified.",
  "stores.legend.live": "Available or in closed beta today",
  "stores.legend.soon": "In preparation or planned (not yet published)",
  "stores.meta.arches": "Architectures",
  "stores.meta.format": "Format / ID",
  "stores.meta.platforms": "Platforms",
  "stores.meta.trust": "Build and verification",
  "stores.meta.type": "Channel",
  "stores.more": "See all 24 stores and package channels",
  "stores.nav": "Store categories",
  "stores.plat.apple": "planned: tvOS, watchOS, visionOS",
  "stores.plat.play": "planned: Android TV, Wear OS",
  "stores.plat.rustToolchain": "Rust toolchain",
  "stores.plat.ubuntuFlavors": "Ubuntu flavors",
  "stores.status.planned": "Planned",
  "stores.status.prep": "In preparation",
  "stores.strip.title": "Stores and package channels",
  "stores.title": "Every store and package channel",
  "stores.trust.alpine": "Alpine builders (testing)",
  "stores.trust.appimage": "CI .AppImage · SHA-256 · Sigstore",
  "stores.trust.apple": "Apple Developer (99 USD/yr required)",
  "stores.trust.apt": "CI .deb · GPG InRelease",
  "stores.trust.archRepo": "CI .pkg.tar.zst · GPG db.sig",
  "stores.trust.aur": "Source or CI binary · SHA-256",
  "stores.trust.copr": "COPR build farm · SHA-256",
  "stores.trust.crates": "Source or CI binstall",
  "stores.trust.fdroid": "F-Droid build (tracked separately)",
  "stores.trust.flathub": "Flathub buildbot",
  "stores.trust.freebsd": "Ports bootstrap (totaldrop-freebsd)",
  "stores.trust.github": "GitHub Actions · SHA-256 · Sigstore",
  "stores.trust.homebrew": "CI cli-v* archives",
  "stores.trust.mac": "Apple notarized (same 99 USD/yr account)",
  "stores.trust.msstore": "Microsoft Store-signed",
  "stores.trust.nixpkgs": "Hydra or local source build",
  "stores.trust.obs": "OBS build farm · SHA-256",
  "stores.trust.omarchy": "Omarchy build farm (pkgs.omarchy.org)",
  "stores.trust.openbsd": "Ports bootstrap (totaldrop-openbsd)",
  "stores.trust.play": "GitHub Actions · Play-signed",
  "stores.trust.rpm": "CI .rpm · GPG repomd.xml.asc",
  "stores.trust.scoop": "CI archive · SHA-256",
  "stores.trust.snap": "CI .snap · official publisher",
  "stores.trust.winget": "CI archive and Store ID",
  "stores.type.community-repo": "Community repository",
  "stores.type.distribution-repo": "Distribution repository",
  "stores.type.official-store": "Official store",
  "stores.type.project-releases": "Project releases",
  "stores.type.project-repo": "Project repository",
  "stores.type.registry": "Package registry",
};

const SVG_PATH_ARITY = {
  M: 2, m: 2, L: 2, l: 2, T: 2, t: 2,
  H: 1, h: 1, V: 1, v: 1,
  C: 6, c: 6, S: 4, s: 4, Q: 4, q: 4,
  A: 7, a: 7, Z: 0, z: 0,
};
const SVG_NUM_RE = /[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/y;
const SAME_SITE_ORIGINS = new Set(["https://totaldrop.app", "https://download.totaldrop.app"]);

export function isValidSvgPath(d) {
  if (typeof d !== "string" || d.trim().length === 0 || !SAFE_PATH_RE.test(d)) return false;
  let i = 0;
  const n = d.length;
  const skipWs = () => {
    while (i < n && /\s/.test(d[i])) i++;
  };
  const skipSep = () => {
    skipWs();
    if (i < n && d[i] === ",") {
      i++;
      skipWs();
      return true;
    }
    return false;
  };
  skipWs();
  if (i >= n || (d[i] !== "M" && d[i] !== "m")) return false;
  while (i < n) {
    const cmd = d[i];
    if (!(cmd in SVG_PATH_ARITY)) return false;
    i++;
    const arity = SVG_PATH_ARITY[cmd];
    skipWs();
    if (arity === 0) {
      if (i < n && !(d[i] in SVG_PATH_ARITY)) return false;
      continue;
    }
    let tuples = 0;
    while (i < n && !(d[i] in SVG_PATH_ARITY)) {
      if (tuples > 0) {
        const hadComma = skipSep();
        if (hadComma && (i >= n || d[i] in SVG_PATH_ARITY)) return false;
      }
      for (let arg = 0; arg < arity; arg++) {
        if (arg > 0) {
          const hadComma = skipSep();
          if (hadComma && (i >= n || d[i] in SVG_PATH_ARITY)) return false;
        } else if (d[i] === ",") {
          return false;
        }
        if ((cmd === "A" || cmd === "a") && (arg === 3 || arg === 4)) {
          if (d[i] !== "0" && d[i] !== "1") return false;
          i++;
        } else {
          SVG_NUM_RE.lastIndex = i;
          const m = SVG_NUM_RE.exec(d);
          if (!m) return false;
          i = SVG_NUM_RE.lastIndex;
        }
      }
      tuples++;
      skipWs();
    }
    if (tuples === 0) return false;
  }
  return true;
}

function resolveSameSiteTarget(url, targets) {
  if (!SAME_SITE_ORIGINS.has(url.origin)) return null;
  if (url.origin === "https://download.totaldrop.app") {
    if (url.pathname === "/" || url.pathname === "/index.html") {
      return { ids: targets.downloadIds, file: "download/index.html" };
    }
    return null;
  }
  if (url.pathname === "/" || url.pathname === "/index.html") {
    return { ids: targets.homeIds, file: "index.html" };
  }
  if (url.pathname === "/download" || url.pathname === "/download/" || url.pathname === "/download/index.html") {
    return { ids: targets.downloadIds, file: "download/index.html" };
  }
  return null;
}

function checkHrefFragment(label, href, defaultIds, defaultFile, targets, errors) {
  if (href.startsWith("#")) {
    if (!defaultIds.has(href.slice(1))) {
      errors.push(`${label} ${href} target id missing on ${defaultFile}`);
    }
    return;
  }
  if (!href.startsWith("https://")) return;
  let url;
  try {
    url = new URL(href);
  } catch {
    errors.push(`${label}: invalid URL ${href}`);
    return;
  }
  if (url.hash.length <= 1) return;
  if (!SAME_SITE_ORIGINS.has(url.origin)) return;
  const target = resolveSameSiteTarget(url, targets);
  if (!target) {
    errors.push(`${label} ${href}: unverifiable same-site fragment target path ${url.pathname}`);
    return;
  }
  let frag = url.hash.slice(1);
  try {
    frag = decodeURIComponent(frag);
  } catch {
    // Keep raw fragment if percent-decoding fails so validation still rejects unknown IDs.
  }
  if (!target.ids.has(frag)) {
    errors.push(`${label} ${href} target id #${frag} missing on ${target.file}`);
  }
}

const t = (key) => {
  if (!(key in ENGLISH_COPY)) throw new Error(`Unknown English copy key: ${key}`);
  return ENGLISH_COPY[key];
};

export function escapeHtml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export function loadStoreData() {
  const readJson = (rel) => JSON.parse(readFileSync(join(root, rel), "utf8"));
  return {
    catalog: readJson("site/stores/stores.json"),
    simpleIcons: readJson("site/stores/icons-simple.json"),
    customIcons: readJson("site/stores/icons-custom.json"),
  };
}

export function buildIconMap(simpleIcons, customIcons) {
  const map = new Map();
  for (const [key, icon] of Object.entries(simpleIcons.icons || {})) {
    map.set(`simple:${key}`, icon);
  }
  for (const [key, icon] of Object.entries(customIcons.icons || {})) {
    map.set(`custom:${key}`, icon);
  }
  return map;
}

function stripMarkerBlock(html, markerName) {
  const start = `<!-- ${markerName}:start -->`;
  const end = `<!-- ${markerName}:end -->`;
  const s = html.indexOf(start);
  const e = html.indexOf(end);
  if (s === -1 || e === -1 || e < s) return html;
  return html.slice(0, s) + html.slice(e + end.length);
}

function collectIds(html) {
  const ids = new Set();
  for (const m of String(html || "").matchAll(/\bid="([^"]+)"/g)) ids.add(m[1]);
  return ids;
}

function validateIconCatalog(name, data, errors) {
  for (const [key, icon] of Object.entries(data?.icons || {})) {
    if (icon.viewBox !== "0 0 24 24") {
      errors.push(`${name}:${key}: viewBox must be "0 0 24 24"`);
    }
    if (typeof icon.path !== "string" || icon.path.trim().length === 0 || !SAFE_PATH_RE.test(icon.path)) {
      errors.push(`${name}:${key}: SVG path failed strict character allowlist`);
    } else if (!isValidSvgPath(icon.path)) {
      errors.push(`${name}:${key}: SVG path failed command syntax check`);
    }
  }
}

export function validateCatalog(catalog, simpleIcons, customIcons, htmlTargets = {}) {
  const errors = [];
  if (!catalog || !Array.isArray(catalog.categories) || !Array.isArray(catalog.stores)) {
    return ["catalog must have categories and stores arrays"];
  }
  validateIconCatalog("icons-simple", simpleIcons, errors);
  validateIconCatalog("icons-custom", customIcons, errors);

  const iconMap = buildIconMap(simpleIcons, customIcons);
  const categoryIds = new Set();
  for (const cat of catalog.categories) {
    if (!SLUG_RE.test(cat.id || "") || categoryIds.has(cat.id)) {
      errors.push(`invalid or duplicate category id: ${cat.id}`);
    }
    categoryIds.add(cat.id);
    for (const k of [cat.titleKey, cat.descKey, cat.noteKey, cat.noteCtaKey]) {
      if (k && !(k in ENGLISH_COPY)) errors.push(`category ${cat.id}: unknown i18n key ${k}`);
    }
  }

  const homeIds = collectIds(stripMarkerBlock(htmlTargets.homeHtml || "", "stores:featured"));
  const downloadIds = collectIds(stripMarkerBlock(htmlTargets.downloadHtml || "", "stores:directory"));
  downloadIds.add("stores");
  for (const id of categoryIds) downloadIds.add(`stores-${id}`);
  const targets = { homeIds, downloadIds };

  for (const cat of catalog.categories) {
    if (cat.noteHref) {
      if (!SAFE_HREF_RE.test(cat.noteHref)) {
        errors.push(`category ${cat.id}: unsafe noteHref ${cat.noteHref}`);
      } else {
        checkHrefFragment(`category ${cat.id}: noteHref`, cat.noteHref, downloadIds, "download/index.html", targets, errors);
      }
    }
  }

  if (catalog.stores.length !== 24) {
    errors.push(`expected 24 stores, got ${catalog.stores.length}`);
  }
  const featured = catalog.stores.filter((s) => s.featured);
  if (featured.length !== 8) {
    errors.push(`expected 8 featured stores, got ${featured.length}`);
  }

  const seenIds = new Set();
  const seenIcons = new Set();
  for (const store of catalog.stores) {
    if (!SLUG_RE.test(store.id || "") || seenIds.has(store.id)) {
      errors.push(`invalid or duplicate store id: ${store.id}`);
    }
    seenIds.add(store.id);
    if (store.id === "web") errors.push("cancelled web entry is forbidden");
    if (!categoryIds.has(store.category)) errors.push(`${store.id}: unknown category ${store.category}`);
    if (!CHANNEL_TYPES.has(store.channelType)) errors.push(`${store.id}: unknown channelType ${store.channelType}`);

    const iconId = `${store.iconSource}:${store.iconKey}`;
    if (!iconMap.has(iconId)) errors.push(`${store.id}: missing icon ${iconId}`);
    if (seenIcons.has(iconId)) errors.push(`${store.id}: duplicate icon ${iconId}`);
    seenIcons.add(iconId);

    const isActive = ACTIVE_STATUSES.has(store.status);
    const isUnreleased = UNRELEASED_STATUSES.has(store.status);
    if (!isActive && !isUnreleased) errors.push(`${store.id}: invalid status ${store.status}`);

    if (isActive) {
      for (const field of ["homeHref", "downloadHref"]) {
        const href = store[field];
        if (!href || !SAFE_HREF_RE.test(href)) {
          errors.push(`${store.id}: active store requires safe ${field}`);
        } else {
          const targetIds = field === "homeHref" ? homeIds : downloadIds;
          const targetFile = field === "homeHref" ? "index.html" : "download/index.html";
          checkHrefFragment(`${store.id}: ${field}`, href, targetIds, targetFile, targets, errors);
        }
      }
      if (!store.ctaKey || !(store.ctaKey in ENGLISH_COPY)) {
        errors.push(`${store.id}: active store requires valid ctaKey`);
      }
    } else if (isUnreleased) {
      for (const field of ["homeHref", "downloadHref", "ctaKey"]) {
        if (store[field] !== undefined) {
          errors.push(`${store.id}: unreleased store must not define ${field}`);
        }
      }
    }

    if (typeof store.name !== "string" || store.name.trim() === "") {
      errors.push(`${store.id}: missing or blank name`);
    }
    const m = store.meta || {};
    for (const k of [m.platformsPrefixKey, m.platformsSuffixKey, m.platformsNoteKey, m.formatKey, m.archesNoteKey, m.trustKey]) {
      if (k && !(k in ENGLISH_COPY)) errors.push(`${store.id}: unknown meta i18n key ${k}`);
    }
    if (typeof m.platforms !== "string" || m.platforms.trim() === "") {
      errors.push(`${store.id}: missing or blank meta.platforms`);
    }
    if ((typeof m.format !== "string" || m.format.trim() === "") && !m.formatKey) {
      errors.push(`${store.id}: missing meta.format or meta.formatKey`);
    }
    if ((typeof m.arches !== "string" || m.arches.trim() === "") && !m.archesNoteKey) {
      errors.push(`${store.id}: missing meta.arches or meta.archesNoteKey`);
    }
    if (!m.trustKey) errors.push(`${store.id}: missing meta.trustKey`);
  }

  return errors;
}

function renderSprite(stores, iconMap) {
  const symbols = stores
    .map((s) => {
      const icon = iconMap.get(`${s.iconSource}:${s.iconKey}`);
      return `    <symbol id="td-store-${escapeHtml(s.id)}" viewBox="0 0 24 24"><path d="${escapeHtml(icon.path)}"/></symbol>`;
    })
    .join("\n");
  return `  <svg class="store-sprite" aria-hidden="true">\n${symbols}\n  </svg>`;
}

function renderStatusPill(store) {
  if (store.status === "available") {
    return `<span class="pill is-ready" data-i18n="dl.ready">${escapeHtml(t("dl.ready"))}</span>`;
  }
  if (store.status === "beta") {
    return `<span class="pill is-beta" data-i18n="dl.beta">${escapeHtml(t("dl.beta"))}</span>`;
  }
  if (store.status === "in-preparation") {
    return `<span class="pill is-prep" data-i18n="stores.status.prep">${escapeHtml(t("stores.status.prep"))}</span>`;
  }
  if (store.year) {
    return `<span class="pill is-planned"><span data-i18n="stores.status.planned">${escapeHtml(t("stores.status.planned"))}</span> · <span data-i18n="rm.later.when">${escapeHtml(store.year)}</span></span>`;
  }
  return `<span class="pill is-planned" data-i18n="stores.status.planned">${escapeHtml(t("stores.status.planned"))}</span>`;
}

function renderIconUse(store) {
  return `<svg class="store-icon" viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><use href="#td-store-${escapeHtml(store.id)}"></use></svg>`;
}

export function renderFeaturedBlock(catalog, iconMap) {
  const featured = catalog.stores.filter((s) => s.featured);
  const items = featured
    .map((store) => {
      const isLive = ACTIVE_STATUSES.has(store.status);
      const inner = `${renderIconUse(store)}<span class="store-tile-name" lang="en">${escapeHtml(store.name)}</span>${renderStatusPill(store)}`;
      if (isLive) {
        return `            <li><a class="store-tile is-live" data-store="${escapeHtml(store.id)}" data-status="${escapeHtml(store.status)}" href="${escapeHtml(store.homeHref)}">${inner}</a></li>`;
      }
      return `            <li><div class="store-tile is-soon" data-store="${escapeHtml(store.id)}" data-status="${escapeHtml(store.status)}">${inner}</div></li>`;
    })
    .join("\n");

  return [
    renderSprite(featured, iconMap),
    `      <div class="store-strip">`,
    `        <div class="store-strip-head">`,
    `          <h3 data-i18n="stores.strip.title">${escapeHtml(t("stores.strip.title"))}</h3>`,
    `          <a class="store-strip-more" href="https://download.totaldrop.app/#stores" data-i18n="stores.more">${escapeHtml(t("stores.more"))}</a>`,
    `        </div>`,
    `        <ul class="store-strip-grid" role="list">`,
    items,
    `        </ul>`,
    `      </div>`,
  ].join("\n");
}

function renderMetaRow(labelKey, valueHtml) {
  return `              <div><dt data-i18n="${escapeHtml(labelKey)}">${escapeHtml(t(labelKey))}</dt><dd>${valueHtml}</dd></div>`;
}

function renderStoreCard(store) {
  const isLive = ACTIVE_STATUSES.has(store.status);
  const m = store.meta;
  const basePlatforms = m.platformsPrefixKey
    ? `<span data-i18n="${escapeHtml(m.platformsPrefixKey)}">${escapeHtml(t(m.platformsPrefixKey))}</span> (<span lang="en">${escapeHtml(m.platforms)}</span>)`
    : `<span lang="en">${escapeHtml(m.platforms)}</span>`;
  const platformsHtml = m.platformsSuffixKey
    ? `${basePlatforms}, <span data-i18n="${escapeHtml(m.platformsSuffixKey)}">${escapeHtml(t(m.platformsSuffixKey))}</span>`
    : m.platformsNoteKey
      ? `${basePlatforms} (<span data-i18n="${escapeHtml(m.platformsNoteKey)}">${escapeHtml(t(m.platformsNoteKey))}</span>)`
      : basePlatforms;
  const formatHtml = m.formatKey
    ? `<span data-i18n="${escapeHtml(m.formatKey)}">${escapeHtml(t(m.formatKey))}</span>`
    : `<code lang="en">${escapeHtml(m.format)}</code>`;
  const archesHtml = m.arches
    ? m.archesNoteKey
      ? `<code lang="en">${escapeHtml(m.arches)}</code> (<span data-i18n="${escapeHtml(m.archesNoteKey)}">${escapeHtml(t(m.archesNoteKey))}</span>)`
      : `<code lang="en">${escapeHtml(m.arches)}</code>`
    : `<span data-i18n="${escapeHtml(m.archesNoteKey)}">${escapeHtml(t(m.archesNoteKey))}</span>`;
  const typeKey = `stores.type.${store.channelType}`;
  const footer = isLive
    ? `\n            <footer><a class="btn btn-quiet" href="${escapeHtml(store.downloadHref)}" data-i18n="${escapeHtml(store.ctaKey)}">${escapeHtml(t(store.ctaKey))}</a></footer>`
    : "";

  return [
    `            <article class="store-card ${isLive ? "is-live" : "is-soon"}" data-store="${escapeHtml(store.id)}" data-status="${escapeHtml(store.status)}">`,
    `              <header>`,
    `                <div class="store-card-id">${renderIconUse(store)}<h4 lang="en">${escapeHtml(store.name)}</h4></div>`,
    `                ${renderStatusPill(store)}`,
    `              </header>`,
    `              <dl class="store-meta">`,
    renderMetaRow("stores.meta.platforms", platformsHtml),
    renderMetaRow("stores.meta.format", formatHtml),
    renderMetaRow("stores.meta.arches", archesHtml),
    renderMetaRow("stores.meta.trust", `<span data-i18n="${escapeHtml(m.trustKey)}">${escapeHtml(t(m.trustKey))}</span>`),
    renderMetaRow("stores.meta.type", `<span data-i18n="${escapeHtml(typeKey)}">${escapeHtml(t(typeKey))}</span>`),
    `              </dl>${footer}`,
    `            </article>`,
  ].join("\n");
}

export function renderDirectoryBlock(catalog, iconMap) {
  const jumpLinks = catalog.categories
    .map(
      (cat) =>
        `          <a class="store-jump" href="#stores-${escapeHtml(cat.id)}" data-i18n="${escapeHtml(cat.titleKey)}">${escapeHtml(t(cat.titleKey))}</a>`,
    )
    .join("\n");

  const groups = catalog.categories
    .map((cat) => {
      const cards = catalog.stores
        .filter((s) => s.category === cat.id)
        .map(renderStoreCard)
        .join("\n");
      const note = cat.noteKey
        ? [
            `        <div class="callout is-quiet store-cat-note">`,
            `          <p data-i18n="${escapeHtml(cat.noteKey)}">${escapeHtml(t(cat.noteKey))}</p>`,
            `          <a class="dl-inline-action" href="${escapeHtml(cat.noteHref)}" data-i18n="${escapeHtml(cat.noteCtaKey)}">${escapeHtml(t(cat.noteCtaKey))}</a>`,
            `        </div>`,
          ].join("\n")
        : "";
      return [
        `      <section class="store-group" id="stores-${escapeHtml(cat.id)}" aria-labelledby="stores-cat-${escapeHtml(cat.id)}">`,
        `        <div class="store-group-head">`,
        `          <h3 id="stores-cat-${escapeHtml(cat.id)}" data-i18n="${escapeHtml(cat.titleKey)}">${escapeHtml(t(cat.titleKey))}</h3>`,
        `          <p data-i18n="${escapeHtml(cat.descKey)}">${escapeHtml(t(cat.descKey))}</p>`,
        `        </div>`,
        ...(note ? [note] : []),
        `        <div class="store-grid">`,
        cards,
        `        </div>`,
        `      </section>`,
      ].join("\n");
    })
    .join("\n\n");

  return [
    renderSprite(catalog.stores, iconMap),
    `    <section class="block store-directory" id="stores" aria-labelledby="stores-title">`,
    `      <div class="block-head">`,
    `        <p class="eyebrow" data-i18n="stores.eyebrow">${escapeHtml(t("stores.eyebrow"))}</p>`,
    `        <h2 id="stores-title" data-i18n="stores.title">${escapeHtml(t("stores.title"))}</h2>`,
    `        <p data-i18n="stores.lede">${escapeHtml(t("stores.lede"))}</p>`,
    `      </div>`,
    `      <ul class="store-legend" role="list">`,
    `        <li class="store-legend-live"><span class="pill is-ready" data-i18n="dl.ready">${escapeHtml(t("dl.ready"))}</span> <span data-i18n="stores.legend.live">${escapeHtml(t("stores.legend.live"))}</span></li>`,
    `        <li class="store-legend-soon"><span class="pill is-planned" data-i18n="stores.status.planned">${escapeHtml(t("stores.status.planned"))}</span> <span data-i18n="stores.legend.soon">${escapeHtml(t("stores.legend.soon"))}</span></li>`,
    `      </ul>`,
    `      <nav class="store-jump-nav" aria-label="Store categories" data-i18n-label="stores.nav">`,
    jumpLinks,
    `      </nav>`,
    groups,
    `      <p class="note store-attribution" data-i18n="stores.attribution">${escapeHtml(t("stores.attribution"))}</p>`,
    `    </section>`,
  ].join("\n");
}

export function replaceMarkerBlock(html, markerName, content) {
  const start = `<!-- ${markerName}:start -->`;
  const end = `<!-- ${markerName}:end -->`;
  const s = html.indexOf(start);
  const e = html.indexOf(end);
  if (s === -1 || e === -1 || e < s) {
    throw new Error(`Missing or reversed marker block: ${markerName}`);
  }
  return `${html.slice(0, s + start.length)}\n${content}\n${html.slice(e)}`;
}

function main() {
  const write = process.argv.includes("--write");
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const homePath = join(root, "site", "public", "index.html");
  const downloadPath = join(root, "site", "public", "download", "index.html");
  const homeHtml = readFileSync(homePath, "utf8");
  const downloadHtml = readFileSync(downloadPath, "utf8");

  const errors = validateCatalog(catalog, simpleIcons, customIcons, { homeHtml, downloadHtml });
  if (errors.length) {
    for (const err of errors) console.error(err);
    process.exit(1);
  }

  const iconMap = buildIconMap(simpleIcons, customIcons);
  const nextHome = replaceMarkerBlock(homeHtml, "stores:featured", renderFeaturedBlock(catalog, iconMap));
  const nextDownload = replaceMarkerBlock(downloadHtml, "stores:directory", renderDirectoryBlock(catalog, iconMap));

  if (write) {
    writeFileSync(homePath, nextHome);
    writeFileSync(downloadPath, nextDownload);
    console.log("stores.mjs: updated index.html and download/index.html");
    return;
  }

  const drift = [];
  if (nextHome !== homeHtml) drift.push("site/public/index.html");
  if (nextDownload !== downloadHtml) drift.push("site/public/download/index.html");
  if (drift.length) {
    console.error(`stores.mjs: out of sync: ${drift.join(", ")}. Run: node site/tools/stores.mjs --write`);
    process.exit(1);
  }
  console.log("stores.mjs ok: 24 channels, 8 featured, 24 unique icons");
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main();
}

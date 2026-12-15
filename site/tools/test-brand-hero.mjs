// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-brand-hero.mjs
//
// Verifies the Monochrome Ink Beam Drop brand identity, social/press kit
// asset coverage, strict CSP attribute-only fluid-physics animation,
// IntersectionObserver / visibilitychange lifecycle, prefers-reduced-motion
// fallback, and 0% idle CPU stop at 3.55 s (ADR 0030).
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import vm from "node:vm";

const root = new URL("../../", import.meta.url).pathname;
const pub = join(root, "site", "public");
const tools = join(root, "site", "tools");
const read = (...parts) => readFileSync(join(...parts), "utf8");

const BEAM_DROP_PATH =
  "M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z";

test("Beam Drop canonical path and Monochrome Ink tokens are consistent across site files", () => {
  const newsDir = join(pub, "news");
  const newsPostPages = existsSync(newsDir)
    ? readdirSync(newsDir, { withFileTypes: true })
        .filter((e) => e.isDirectory())
        .map((e) => join(newsDir, e.name, "index.html"))
        .sort()
    : [];
  const mustContainBeamDrop = [
    join(pub, "favicon.svg"),
    join(pub, "index.html"),
    join(pub, "brand", "index.html"),
    join(pub, "download", "index.html"),
    join(pub, "news", "index.html"),
    ...newsPostPages,
    join(pub, "donate", "index.html"),
    join(pub, "roadmap", "index.html"),
    join(pub, "team", "index.html"),
    join(pub, "r", "index.html"),
    join(pub, "404.html"),
    join(pub, "privacy.html"),
    join(tools, "news.mjs"),
    join(tools, "privacy.mjs"),
    join(tools, "favicons.mjs"),
    join(tools, "brand-files.mjs"),
  ];
  for (const file of mustContainBeamDrop) {
    const text = read(file);
    assert.ok(text.includes(BEAM_DROP_PATH), `${file}: missing canonical Beam Drop path`);
    assert.ok(!text.includes("M55 15H97V57A42"), `${file}: legacy Kose path remains`);
    assert.ok(!text.includes("M56 12C62 21"), `${file}: superseded Flow path remains`);
  }

  const css = read(pub, "styles.css");
  assert.match(css, /--mark:\s*#14161D;/, "styles.css light --mark is Obsidian Ink #14161D");
  assert.match(css, /--mark:\s*#F2F4F8;/, "styles.css dark --mark is Chalk White #F2F4F8");
  assert.doesNotMatch(css, /#6D4AE0|#A68BFF/i, "styles.css removes legacy violet mark tokens");
  assert.match(
    css,
    /\.bk-social-prev img\s*\{[^}]*height:\s*auto;/,
    "styles.css preserves aspect ratio on .bk-social-prev img at 320 px",
  );
  assert.match(
    css,
    /\.hero-stage-btn:disabled\s*\{\s*cursor:\s*default;\s*\}/,
    "styles.css disables pointer cursor on disabled hero button",
  );

  const fav = read(pub, "favicon.svg");
  assert.match(fav, /#14161D/, "favicon.svg uses Obsidian Ink on light");
  assert.match(fav, /#F2F4F8/, "favicon.svg uses Chalk White on dark");
});

test("brand page publishes all 11 Monochrome Ink social/press PNGs plus OpenGraph preview with localized buttons", () => {
  const brandHtml = read(pub, "brand", "index.html");
  const expected = [
    "/brand/files/totaldrop-avatar-dark.png",
    "/brand/files/totaldrop-avatar-light.png",
    "/brand/files/totaldrop-banner-x-dark.png",
    "/brand/files/totaldrop-banner-x-light.png",
    "/brand/files/totaldrop-banner-facebook-dark.png",
    "/brand/files/totaldrop-banner-facebook-light.png",
    "/brand/files/totaldrop-social-square-dark.png",
    "/brand/files/totaldrop-social-portrait-dark.png",
    "/brand/files/totaldrop-social-vertical-dark.png",
    "/brand/files/totaldrop-press-card-dark.png",
    "/brand/files/totaldrop-press-card-light.png",
    "/social-preview.png",
  ];
  for (const rel of expected) {
    assert.ok(existsSync(join(pub, rel.slice(1))), `missing rendered asset: ${rel}`);
    assert.ok(brandHtml.includes(`href="${rel}"`), `brand/index.html missing download link for ${rel}`);
  }
  // Static hero buttons start disabled for no-JS / reduced-motion safety.
  assert.match(read(pub, "index.html"), /<button class="hero-stage-btn"[^>]*\bdisabled\b/);
  assert.match(brandHtml, /<button class="hero-stage-btn"[^>]*\bdisabled\b/);
  // Social download Dark/Light labels are localized via bk.col.dark / bk.col.light.
  const socialSection = brandHtml.slice(brandHtml.indexOf('id="social-kit"'));
  assert.doesNotMatch(socialSection, />(?:Dark|Light) · \d+</, "social kit download labels must be localized");
  assert.equal((socialSection.match(/data-i18n="bk\.col\.dark"/g) || []).length, 4);
  assert.equal((socialSection.match(/data-i18n="bk\.col\.light"/g) || []).length, 4);
});

test("app.js fluid-physics driver never mutates inline element.style properties (strict CSP)", () => {
  const appJs = read(pub, "app.js");
  const idx = appJs.indexOf("[data-drop-sim]");
  assert.ok(idx > 0, "app.js contains [data-drop-sim] driver");
  const driverSource = appJs.slice(idx);
  assert.doesNotMatch(driverSource, /\.style\b/, "fluid-physics driver must use SVG attributes/classes only");
  assert.doesNotMatch(driverSource, /setAttribute\(\s*["']style["']/, "fluid-physics driver must never set style attribute");
});

function createSimHarness({
  reducedMotion = false,
  withIntersectionObserver = false,
  omitPart = null,
} = {}) {
  const parts = new Map();
  const makeNode = () => {
    const attrs = new Map();
    const classes = new Set();
    return {
      attrs,
      classes,
      setAttribute(k, v) { attrs.set(k, String(v)); },
      getAttribute(k) { return attrs.has(k) ? attrs.get(k) : null; },
      classList: {
        toggle(name, force) {
          if (force) classes.add(name);
          else classes.delete(name);
        },
        contains(name) { return classes.has(name); },
      },
    };
  };

  const partNames = [
    "phone", "phone-body", "phone-liquid",
    "pc-rig", "pc-shell", "pc-body", "pc-neck", "pc-base", "pc-tint",
    "logo-rig", "halo", "pendant", "stub", "falling", "sat", "crown", "jet",
    "rip-0", "rip-1", "rip-2",
    "ej-0", "ej-1", "ej-2", "ej-3", "ej-4", "ej-5",
  ];
  for (const name of partNames) {
    if (name !== omitPart) parts.set(name, makeNode());
  }

  const triggerListeners = [];
  const trigger = {
    disabled: true,
    addEventListener(type, fn) { if (type === "click") triggerListeners.push(fn); },
  };
  const svg = {
    querySelector(sel) {
      const m = /^\[data-part="([^"]+)"\]$/.exec(sel);
      return m ? parts.get(m[1]) || null : null;
    },
    closest(sel) { return sel === "[data-drop-replay]" ? trigger : null; },
  };

  let nextRafId = 1;
  const rafQueue = new Map();
  const requestAnimationFrame = (fn) => {
    const id = nextRafId++;
    rafQueue.set(id, fn);
    return id;
  };
  const cancelAnimationFrame = (id) => { rafQueue.delete(id); };

  const docListeners = new Map();
  const mqlListeners = [];
  let isReduced = reducedMotion;
  const reducedMql = {
    get matches() { return isReduced; },
    addEventListener(type, fn) { if (type === "change") mqlListeners.push(fn); },
  };

  let ioCallback = null;
  let ioDisconnected = false;
  let ioObserved = null;
  const IntersectionObserverMock = withIntersectionObserver
    ? class {
        constructor(cb) { ioCallback = cb; }
        observe(target) { ioObserved = target; }
        disconnect() { ioDisconnected = true; }
      }
    : undefined;

  const noop = () => {};
  const emptyList = { length: 0, forEach: noop };
  const document = {
    hidden: false,
    documentElement: { lang: "en", dir: "ltr", setAttribute: noop, removeAttribute: noop },
    body: { dataset: { page: "" }, append: noop },
    head: { querySelector: () => null },
    querySelector: () => null,
    querySelectorAll(sel) {
      if (sel === "[data-drop-sim]") return [svg];
      return emptyList;
    },
    getElementById: () => null,
    addEventListener(type, fn) {
      if (!docListeners.has(type)) docListeners.set(type, []);
      docListeners.get(type).push(fn);
    },
  };

  const windowObj = {
    matchMedia(q) {
      if (q === "(prefers-reduced-motion: reduce)") return reducedMql;
      return { matches: false, addEventListener: noop };
    },
    addEventListener: noop,
    requestAnimationFrame,
    cancelAnimationFrame,
    location: { origin: "https://totaldrop.app", hostname: "totaldrop.app", pathname: "/", search: "", hash: "" },
  };

  const sandbox = {
    window: windowObj,
    document,
    location: windowObj.location,
    navigator: { userAgent: "", languages: ["en"], language: "en" },
    requestAnimationFrame,
    cancelAnimationFrame,
    IntersectionObserver: IntersectionObserverMock,
    setTimeout,
    clearTimeout,
    URL,
    Intl,
    Math,
    WeakMap,
  };
  vm.runInNewContext(read(pub, "app.js"), sandbox);

  const flushFrame = (ts) => {
    const entries = [...rafQueue.entries()];
    rafQueue.clear();
    for (const [, fn] of entries) fn(ts);
  };

  return {
    parts,
    trigger,
    pendingFrames: () => rafQueue.size,
    flushFrame,
    clickReplay: () => triggerListeners.forEach((fn) => fn()),
    intersect(isIntersecting) {
      if (ioCallback) ioCallback([{ isIntersecting, target: ioObserved }]);
    },
    isObserverDisconnected: () => ioDisconnected,
    setHidden(hidden) {
      document.hidden = hidden;
      (docListeners.get("visibilitychange") || []).forEach((fn) => fn());
    },
    setReducedMotion(val) {
      isReduced = val;
      mqlListeners.forEach((fn) => fn({ matches: val }));
    },
  };
}

test("fluid-physics hero settles immediately and keeps replay disabled under prefers-reduced-motion: reduce", () => {
  const sim = createSimHarness({ reducedMotion: true, withIntersectionObserver: true });
  assert.equal(sim.pendingFrames(), 0, "no animation frame scheduled under reduced motion");
  assert.equal(sim.trigger.disabled, true, "replay button stays disabled under reduced motion");
  assert.equal(sim.parts.get("phone").attrs.get("opacity"), "0.000");
  assert.equal(sim.parts.get("pc-shell").attrs.get("opacity"), "0.000");
  assert.equal(sim.parts.get("logo-rig").attrs.get("opacity"), "1.000");
  assert.equal(sim.parts.get("pc-rig").attrs.get("transform"), "translate(260 113.00) scale(1.5400)");
});

test("fluid-physics hero waits for IntersectionObserver visibility, pauses when hidden, and responds to dynamic reduced-motion toggle", () => {
  const sim = createSimHarness({ reducedMotion: false, withIntersectionObserver: true });
  assert.equal(sim.trigger.disabled, false, "replay button enabled when reduced motion is off");
  assert.equal(sim.pendingFrames(), 0, "does not auto-play while off-screen");

  // Non-intersecting callback does not start animation.
  sim.intersect(false);
  assert.equal(sim.pendingFrames(), 0);
  assert.equal(sim.isObserverDisconnected(), false);

  // Entering viewport triggers one-shot play and disconnects observer.
  sim.intersect(true);
  assert.equal(sim.pendingFrames(), 1, "starts animation once visible");
  assert.equal(sim.isObserverDisconnected(), true, "disconnects observer after first play");

  // Timestamp 0 is handled cleanly without jumping.
  sim.flushFrame(0);
  sim.flushFrame(50);
  assert.equal(sim.pendingFrames(), 1);

  // Hiding tab pauses rAF; showing resumes cleanly.
  sim.setHidden(true);
  assert.equal(sim.pendingFrames(), 0, "pauses rAF while tab is hidden");
  sim.setHidden(false);
  assert.equal(sim.pendingFrames(), 1, "resumes rAF when tab becomes visible");

  // Enabling reduced motion mid-flight stops immediately and disables replay.
  sim.setReducedMotion(true);
  assert.equal(sim.pendingFrames(), 0, "cancels rAF immediately when reduced motion turns on");
  assert.equal(sim.trigger.disabled, true, "disables replay when reduced motion turns on");
  assert.equal(sim.parts.get("logo-rig").attrs.get("opacity"), "1.000");
});

test("fluid-physics hero bails cleanly if any required SVG data-part is missing", () => {
  const sim = createSimHarness({ reducedMotion: false, omitPart: "ej-5" });
  assert.equal(sim.pendingFrames(), 0, "no frames queued when SVG part is missing");
  assert.equal(sim.trigger.disabled, true, "trigger stays disabled when SVG is incomplete");
});

test("fluid-physics hero runs all phases to completion, stops rAF at 3.55 s, and replays on click", () => {
  const sim = createSimHarness({ reducedMotion: false });
  assert.equal(sim.trigger.disabled, false, "replay button enabled");
  assert.equal(sim.pendingFrames(), 1, "initial frame queued on load");
  assert.equal(sim.parts.get("phone").attrs.get("opacity"), "1.000");
  assert.equal(sim.parts.get("logo-rig").attrs.get("opacity"), "0");

  // Step through 3.60 s in 50 ms increments (simulating real timestamps cleanly).
  let sawPendant = false;
  let sawFalling = false;
  let sawSplash = false;
  for (let ms = 1000; ms <= 4700; ms += 50) {
    if (sim.pendingFrames() === 0) break;
    sim.flushFrame(ms);
    if (Number(sim.parts.get("pendant").attrs.get("opacity")) > 0.5) sawPendant = true;
    if (Number(sim.parts.get("falling").attrs.get("opacity")) > 0.5) sawFalling = true;
    if (Number(sim.parts.get("crown").attrs.get("opacity")) > 0.5) sawSplash = true;
  }

  assert.ok(sawPendant, "pendant drop forms during swell/necking phase");
  assert.ok(sawFalling, "detached droplet accelerates during free-fall phase");
  assert.ok(sawSplash, "splash crown forms inside display glass on impact");
  assert.equal(sim.pendingFrames(), 0, "requestAnimationFrame stops completely at 3.55 s (0% idle CPU)");
  assert.equal(sim.parts.get("phone").attrs.get("opacity"), "0.000");
  assert.equal(sim.parts.get("pc-shell").attrs.get("opacity"), "0.000");
  assert.equal(sim.parts.get("logo-rig").attrs.get("opacity"), "1.000");

  // Activating the replay button resets to t=0 and schedules a fresh frame.
  sim.clickReplay();
  assert.equal(sim.pendingFrames(), 1, "clicking replay restarts animation");
  assert.equal(sim.parts.get("phone").attrs.get("opacity"), "1.000");
  assert.equal(sim.parts.get("logo-rig").attrs.get("opacity"), "0");
});

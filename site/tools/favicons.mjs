// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The site's icons, drawn from the Beam Drop mark (ADR 0030, docs/tasarim.md):
//   node site/tools/favicons.mjs           check (CI): files in shape, every page declares them
//   node site/tools/favicons.mjs --write   render the PNG and ICO files (Playwright or Chrome CDP)
//
// Search engines and older browsers do not all read favicon.svg. Google
// shows a site icon only for a square image whose side is a multiple of
// 48 px (SVG has no size rule) that the home page declares with
// rel="icon"; many crawlers and tools also ask for /favicon.ico without
// reading the page. So the site serves, beside favicon.svg:
//   favicon.ico           16, 32 and 48 px, the Obsidian Ink mark on transparent
//   apple-touch-icon.png  180 px, the app icon: Chalk White mark on Obsidian Ink, opaque
//                         (iOS paints transparency black and rounds the corners itself)
// No large PNG is declared as rel="icon": browsers could pick it over the
// SVG and lose the SVG's dark-theme colour (docs/tasarim.md, "Colours");
// the ICO's 48 px entry already meets Google's rule.
// Phase 2 (#840) will re-enable strict cross-checking against app/assets/logo.svg
// once native Android and Linux icons migrate to ADR 0030.
import { readFileSync, writeFileSync, readdirSync, statSync, mkdtempSync, rmSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { buildChromeEnv, findChrome } from "./check-layout-320.mjs";

const site = join(dirname(fileURLToPath(import.meta.url)), "..", "public");
const MARK = "M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z";
const INK = "#14161D";
const CHALK = "#F2F4F8";

// The mark alone, in favicon.svg's light colour (Obsidian Ink).
const markSvg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 112 112"><path fill="${INK}" d="${MARK}"/></svg>`;
// The app tile: Chalk White Beam Drop mark centered at 0.68 scale on Obsidian Ink.
const tileSvg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 112 112"><rect width="112" height="112" fill="${INK}"/><g transform="translate(17.92 17.92) scale(0.68)"><path fill="${CHALK}" d="${MARK}"/></g></svg>`;

export const LINKS = [
  '<link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">',
  '<link rel="icon" href="/favicon.svg" type="image/svg+xml">',
  '<link rel="apple-touch-icon" href="/apple-touch-icon.png">',
];

const ICO_SIZES = [16, 32, 48];

// Width and height from a PNG's IHDR chunk, or null when it is not a PNG.
export function pngSize(buf) {
  const sig = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  if (buf.length < 24 || !sig.every((b, i) => buf[i] === b)) return null;
  if (buf.toString("latin1", 12, 16) !== "IHDR") return null;
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}

// An ICO file whose entries are PNG images (Windows Vista and later, every
// current browser).
export function buildIco(pngs) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(pngs.length, 4);
  const dir = Buffer.alloc(16 * pngs.length);
  let offset = header.length + dir.length;
  pngs.forEach((png, i) => {
    const size = pngSize(png);
    if (!size || size.width !== size.height || size.width < 1 || size.width > 256) throw new Error(`entry ${i}: not a square PNG up to 256 px`);
    const e = i * 16;
    dir.writeUInt8(size.width === 256 ? 0 : size.width, e);
    dir.writeUInt8(size.height === 256 ? 0 : size.height, e + 1);
    dir.writeUInt8(0, e + 2); // no palette
    dir.writeUInt8(0, e + 3);
    dir.writeUInt16LE(1, e + 4); // colour planes
    dir.writeUInt16LE(32, e + 6); // bits per pixel
    dir.writeUInt32LE(png.length, e + 8);
    dir.writeUInt32LE(offset, e + 12);
    offset += png.length;
  });
  return Buffer.concat([header, dir, ...pngs]);
}

// The square sizes of an ICO's entries; throws when the file is malformed.
export function icoSizes(buf) {
  if (buf.length < 6 || buf.readUInt16LE(0) !== 0 || buf.readUInt16LE(2) !== 1) throw new Error("not an ICO file");
  const count = buf.readUInt16LE(4);
  if (count === 0 || buf.length < 6 + 16 * count) throw new Error("ICO directory truncated");
  const sizes = [];
  for (let i = 0; i < count; i++) {
    const e = 6 + i * 16;
    const len = buf.readUInt32LE(e + 8);
    const off = buf.readUInt32LE(e + 12);
    if (off < 6 + 16 * count || off + len > buf.length) throw new Error(`ICO entry ${i} outside the file`);
    const png = pngSize(buf.subarray(off, off + len));
    if (!png) throw new Error(`ICO entry ${i} is not a PNG`);
    const w = buf[e] || 256;
    const h = buf[e + 1] || 256;
    if (png.width !== w || png.height !== h) throw new Error(`ICO entry ${i}: directory says ${w}×${h}, image is ${png.width}×${png.height}`);
    if (w !== h) throw new Error(`ICO entry ${i} is not square`);
    sizes.push(w);
  }
  return sizes;
}

function pages(dir = site) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...pages(p));
    else if (name.endsWith(".html")) out.push(p);
  }
  return out.sort();
}

function check() {
  const problems = [];
  const want = (file, side) => {
    let buf;
    try { buf = readFileSync(join(site, file)); } catch { problems.push(`${file} missing; run with --write`); return; }
    const size = pngSize(buf);
    if (!size) problems.push(`${file} is not a PNG`);
    else if (size.width !== side || size.height !== side) problems.push(`${file} is ${size.width}×${size.height}, expected ${side}×${side}`);
  };
  const source = (file, needles) => {
    let text;
    try { text = readFileSync(file, "utf8"); } catch { problems.push(`${relative(site, file)} missing`); return; }
    for (const n of needles) if (!text.includes(n)) problems.push(`${relative(site, file)} lacks ${n}; the mark changed, update favicons.mjs and run --write`);
  };
  source(join(site, "favicon.svg"), [`d="${MARK}"`, INK, CHALK]);
  want("apple-touch-icon.png", 180);
  try {
    const sizes = icoSizes(readFileSync(join(site, "favicon.ico")));
    if (sizes.join() !== ICO_SIZES.join()) problems.push(`favicon.ico has ${sizes.join(", ")} px, expected ${ICO_SIZES.join(", ")}`);
  } catch (e) {
    problems.push(`favicon.ico: ${e.code === "ENOENT" ? "missing; run with --write" : e.message}`);
  }
  for (const page of pages()) {
    const html = readFileSync(page, "utf8");
    const end = html.indexOf("</head>");
    if (end < 0) { problems.push(`${relative(site, page)}: no </head>`); continue; }
    const head = html.slice(0, end);
    for (const link of LINKS) if (!head.includes(link)) problems.push(`${relative(site, page)}: <head> lacks ${link}`);
  }
  if (problems.length) {
    console.error(problems.join("\n"));
    process.exit(1);
  }
  console.log(`icons in shape; ${pages().length} pages declare them`);
}

function killChromeTree(proc) {
  if (!proc || !proc.pid) return;
  try {
    if (process.platform !== "win32") process.kill(-proc.pid, "SIGKILL");
    else proc.kill("SIGKILL");
  } catch {
    try { proc.kill("SIGKILL"); } catch { /* already exited */ }
  }
}

async function renderWithCdp(jobs) {
  const chrome = findChrome();
  if (!chrome) throw new Error("neither Playwright nor Chrome/Chromium is installed");
  const userDataDir = mkdtempSync(join(tmpdir(), "td-favicons-cdp-"));
  const proc = spawn(
    chrome,
    [
      "--headless=new",
      "--no-sandbox",
      "--disable-dev-shm-usage",
      "--disable-gpu",
      "--no-first-run",
      "--no-default-browser-check",
      "--remote-debugging-port=0",
      `--user-data-dir=${userDataDir}`,
      "about:blank",
    ],
    {
      stdio: ["ignore", "pipe", "pipe"],
      detached: process.platform !== "win32",
      env: buildChromeEnv(),
    },
  );
  proc.stdout.resume();
  let ws = null;
  const out = [];
  try {
    let debugPort = null;
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("Chrome CDP startup timeout")), 15000);
      proc.once("exit", (code) => {
        clearTimeout(timer);
        reject(new Error(`Chrome exited prematurely (${code})`));
      });
      proc.stderr.on("data", (d) => {
        const m = d.toString().match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
        if (m) { debugPort = m[1]; clearTimeout(timer); resolve(); }
      });
    });
    const list = await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json();
    ws = new WebSocket(list.find((t) => t.type === "page").webSocketDebuggerUrl);
    await new Promise((res, rej) => {
      ws.addEventListener("open", res, { once: true });
      ws.addEventListener("error", () => rej(new Error("CDP WebSocket open error")), { once: true });
    });
    let id = 0;
    const send = (method, params = {}) => new Promise((res, rej) => {
      const cid = ++id;
      const h = (e) => {
        const msg = JSON.parse(e.data);
        if (msg.id === cid) { ws.removeEventListener("message", h); msg.error ? rej(msg.error) : res(msg.result); }
      };
      ws.addEventListener("message", h);
      ws.send(JSON.stringify({ id: cid, method, params }));
    });
    await send("Page.enable");
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } });
    for (const { svg, side } of jobs) {
      await send("Emulation.setDeviceMetricsOverride", { width: side, height: side, deviceScaleFactor: 1, mobile: false });
      const html = `<!doctype html><style>html,body{margin:0;background:transparent}svg{display:block;width:${side}px;height:${side}px}</style>${svg}`;
      await send("Page.navigate", { url: "data:text/html;charset=utf-8," + encodeURIComponent(html) });
      await new Promise((r) => setTimeout(r, 120));
      const shot = await send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: side, height: side, scale: 1 } });
      out.push(Buffer.from(shot.data, "base64"));
    }
  } finally {
    if (ws) try { ws.close(); } catch { /* ignore */ }
    killChromeTree(proc);
    rmSync(userDataDir, { recursive: true, force: true });
  }
  return out;
}

async function write() {
  const jobs = [...ICO_SIZES.map((side) => ({ svg: markSvg, side })), { svg: tileSvg, side: 180 }];
  let rendered;
  let playwright = null;
  try {
    playwright = createRequire(import.meta.url)("playwright");
  } catch (err) {
    if (err?.code !== "MODULE_NOT_FOUND" && err?.code !== "ERR_MODULE_NOT_FOUND") throw err;
  }
  if (playwright) {
    const browser = await playwright.chromium.launch();
    try {
      const page = await browser.newPage({ deviceScaleFactor: 1 });
      rendered = [];
      for (const { svg, side } of jobs) {
        await page.setViewportSize({ width: side, height: side });
        await page.setContent(`<!doctype html><style>html,body{margin:0;background:transparent}svg{display:block;width:${side}px;height:${side}px}</style>${svg}`);
        rendered.push(await page.screenshot({ omitBackground: true, clip: { x: 0, y: 0, width: side, height: side } }));
      }
    } finally {
      await browser.close();
    }
  } else {
    rendered = await renderWithCdp(jobs);
  }
  const icoPngs = rendered.slice(0, ICO_SIZES.length);
  const applePng = rendered[ICO_SIZES.length];
  writeFileSync(join(site, "favicon.ico"), buildIco(icoPngs));
  writeFileSync(join(site, "apple-touch-icon.png"), applePng);
  console.log("wrote favicon.ico, apple-touch-icon.png");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv.includes("--write")) await write();
  else check();
}

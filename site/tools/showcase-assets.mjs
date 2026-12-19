// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Generates the deterministic Monochrome Ink Beam Drop showcase PNGs for the
// homepage (#apps) and all 35 READMEs, mirroring each byte-for-byte between
// site/public/assets/ and docs/assets/ (ADR 0030, Mineral v2):
//   node site/tools/showcase-assets.mjs           check (CI)
//   node site/tools/showcase-assets.mjs --write   render and write PNGs
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { buildChromeEnv, findChrome } from "./check-layout-320.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..");
const fontsDir = join(root, "site", "public", "fonts");
const sourcesFile = join(here, "showcase-sources.json");

const MARK = "M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z";
const MARK_DONE = "M56.00 13.00L80.75 37.75A35.00 35.00 0 1 1 31.25 37.75Z";

const markSvg = (fill, size) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 112 112" aria-hidden="true"><path fill="${fill}" d="${MARK}"/></svg>`;

const doneSvg = (fill, check, size) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 112 112" aria-hidden="true"><path fill="${fill}" d="${MARK_DONE}"/><path fill="none" stroke="${check}" stroke-width="9" stroke-linecap="round" stroke-linejoin="round" d="M41 63L52 74L72 52"/></svg>`;

const fontCss = (base) => `
  @font-face { font-family: "Bricolage Grotesque"; font-weight: 700; src: url("${base}/bricolage-grotesque-latin-700-normal.woff2") format("woff2"); }
  @font-face { font-family: "Bricolage Grotesque"; font-weight: 800; src: url("${base}/bricolage-grotesque-latin-800-normal.woff2") format("woff2"); }
  @font-face { font-family: "Atkinson Hyperlegible"; font-weight: 400; src: url("${base}/atkinson-hyperlegible-latin-400-normal.woff2") format("woff2"); }
  @font-face { font-family: "Atkinson Hyperlegible"; font-weight: 700; src: url("${base}/atkinson-hyperlegible-latin-700-normal.woff2") format("woff2"); }
  @font-face { font-family: "IBM Plex Mono"; font-weight: 400; src: url("${base}/ibm-plex-mono-latin-400-normal.woff2") format("woff2"); }
  @font-face { font-family: "IBM Plex Mono"; font-weight: 600; src: url("${base}/ibm-plex-mono-latin-600-normal.woff2") format("woff2"); }
`;

const ALLOWED_FONTS = new Set([
  "bricolage-grotesque-latin-700-normal.woff2",
  "bricolage-grotesque-latin-800-normal.woff2",
  "atkinson-hyperlegible-latin-400-normal.woff2",
  "atkinson-hyperlegible-latin-700-normal.woff2",
  "ibm-plex-mono-latin-400-normal.woff2",
  "ibm-plex-mono-latin-600-normal.woff2",
]);

function androidHtml() {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><style>
    __FONTS__
    *{box-sizing:border-box;margin:0;padding:0}
    html,body{width:1600px;height:849px;overflow:hidden;font-family:"Atkinson Hyperlegible",system-ui,sans-serif;background:#ECECE8;color:#14161D;-webkit-font-smoothing:antialiased}
    .stage{width:1600px;height:849px;display:flex;align-items:center;justify-content:center;gap:54px;padding:42px 64px;background-color:#ECECE8;background-image:radial-gradient(#D2D4DC 1.25px,transparent 1.25px);background-size:28px 28px}
    .phone{width:348px;height:730px;border-radius:42px;border:2px solid #282E3D;padding:12px;display:flex;flex-direction:column}
    .phone.light{background:#1E222E}
    .phone.dark{background:#090A0E}
    .screen{flex:1;border-radius:30px;padding:22px 22px 16px;display:flex;flex-direction:column;gap:12px;overflow:hidden}
    .screen.l{background:#F7F7F5;color:#14161D}
    .screen.d{background:#0F1116;color:#F2F4F8}
    .status{display:flex;justify-content:space-between;align-items:center;font-family:"IBM Plex Mono",monospace;font-size:12px;font-weight:600;opacity:.75;padding:0 4px}
    .top-bar{display:flex;align-items:center;justify-content:space-between;padding:4px 0 8px;border-bottom:1px solid #DFDFE2}
    .screen.d .top-bar{border-bottom-color:#282E3D}
    .brand{display:flex;align-items:center;gap:9px;font-family:"Bricolage Grotesque",sans-serif;font-weight:800;font-size:20px;letter-spacing:-.03em}
    .tag{font-family:"IBM Plex Mono",monospace;font-size:11px;font-weight:600;padding:4px 10px;border-radius:999px;border:1px solid #DFDFE2;background:#EEEEEC;color:#4A4F5C}
    .screen.d .tag{border-color:#282E3D;background:#1E222E;color:#A3ABB9}
    .tag.ok{color:#0B6E4F;border-color:#A7DFC9;background:#EBF8F3}
    .tag.beta{color:#1E47B8;border-color:#C6D7FA;background:#E7EEFC}
    .screen.d .tag.beta{color:#7DB4FF;border-color:#28406E;background:#182642}
    .card{background:#FFFFFF;border:1px solid #DFDFE2;border-radius:12px;padding:15px 16px;display:flex;flex-direction:column;gap:9px}
    .screen.d .card{background:#161922;border-color:#282E3D}
    .eyebrow{font-family:"IBM Plex Mono",monospace;font-size:10px;font-weight:600;letter-spacing:.06em;text-transform:uppercase;color:#4A4F5C}
    .screen.d .eyebrow{color:#A3ABB9}
    .disp{font-family:"Bricolage Grotesque",sans-serif;font-weight:800;font-size:25px;line-height:1.12;letter-spacing:-.03em}
    .code{font-family:"Bricolage Grotesque",sans-serif;font-weight:800;font-size:25px;letter-spacing:-.02em}
    .muted{font-size:13px;line-height:1.45;color:#4A4F5C}
    .screen.d .muted{color:#A3ABB9}
    .btn{display:flex;flex:none;align-items:center;justify-content:center;height:46px;border-radius:10px;font-weight:700;font-size:15px}
    .btn.pri{background:#1E47B8;color:#FFFFFF}
    .screen.d .btn.pri{background:#7DB4FF;color:#0B1220}
    .btn.sec{background:#FFFFFF;border:1px solid #646A78;color:#14161D}
    .screen.d .btn.sec{background:#161922;border:1px solid #8790A1;color:#F2F4F8}
    .words{display:flex;flex-wrap:wrap;gap:6px}
    .word{font-family:"IBM Plex Mono",monospace;font-size:12px;font-weight:600;padding:4px 10px;border-radius:999px;background:#EEEEEC;border:1px solid #DFDFE2;color:#14161D}
    .screen.d .word{background:#1E222E;border-color:#282E3D;color:#F2F4F8}
    .rows{display:grid;gap:8px}
    .row{display:flex;justify-content:space-between;align-items:center;padding:10px 12px;border-radius:8px;background:#EEEEEC;border:1px solid #DFDFE2;font-size:12px}
    .screen.d .row{background:#1E222E;border-color:#282E3D}
    .mono{font-family:"IBM Plex Mono",monospace;font-weight:600}
    .center{display:flex;flex-direction:column;align-items:center;text-align:center;gap:8px;padding:6px 0 2px}
    .home-bar{width:112px;height:4px;flex:none;border-radius:999px;background:#646A78;opacity:.4;margin:auto auto 0}
    .screen.d .home-bar{background:#A3ABB9}
    .meta-strip{display:grid;grid-template-columns:1fr 1fr;gap:8px}
    .stat{padding:9px 11px;border-radius:8px;border:1px solid #DFDFE2;background:#F7F7F5}
    .stat .val{font-family:"IBM Plex Mono",monospace;font-size:13px;font-weight:600;color:#14161D;margin-top:2px}
  </style></head><body><div class="stage">
    <div class="phone light"><div class="screen l">
      <div class="status"><span>09:41</span><span>5G · 94%</span></div>
      <div class="top-bar">
        <span class="brand">${markSvg("#14161D", 24)}TotalDrop</span>
        <span class="tag beta">0.3.0-beta.7</span>
      </div>
      <div class="center">${markSvg("#14161D", 72)}<p class="disp">Direct transfer</p><p class="muted">No account. Post-quantum encrypted end to end.</p></div>
      <div class="btn pri">Send files or folder</div>
      <div class="btn sec">Receive with code</div>
      <div class="card">
        <span class="eyebrow">Quick actions</span>
        <div class="rows">
          <div class="row"><span>Share sheet</span><span class="mono">Gallery · Files</span></div>
          <div class="row"><span>Clipboard text</span><span class="mono">Memory only</span></div>
        </div>
      </div>
      <div class="card" style="padding:12px 16px;gap:4px">
        <span class="eyebrow">Cipher suite</span>
        <span class="mono" style="font-size:12px">CPace · Noise XXpsk3 · ML-KEM-768</span>
      </div>
      <div class="home-bar"></div>
    </div></div>

    <div class="phone dark"><div class="screen d">
      <div class="status"><span>09:41</span><span>Wi-Fi · 94%</span></div>
      <div class="top-bar">
        <span class="brand">${markSvg("#F2F4F8", 24)}TotalDrop</span>
        <span class="tag">DARK</span>
      </div>
      <div class="card">
        <span class="eyebrow">Transfer code</span>
        <p class="code">7-harbor-rocket</p>
        <p class="muted">Share this one-time code with the receiving device.</p>
      </div>
      <div class="card">
        <span class="eyebrow">Four verification words</span>
        <div class="words"><span class="word">north</span><span class="word">valley</span><span class="word">river</span><span class="word">forest</span></div>
        <p class="muted">Compare both screens before confirming the transfer.</p>
      </div>
      <div class="card">
        <span class="eyebrow">Queued payload</span>
        <div class="rows">
          <div class="row"><span class="mono">trip-photos.tar</span><span class="mono">1.42 GB</span></div>
          <div class="row"><span class="mono">field-notes.pdf</span><span class="mono">4.8 MB</span></div>
        </div>
      </div>
      <div class="btn pri">Copy transfer link</div>
      <div class="home-bar"></div>
    </div></div>

    <div class="phone light"><div class="screen l">
      <div class="status"><span>09:42</span><span>Wi-Fi · 93%</span></div>
      <div class="top-bar">
        <span class="brand">${markSvg("#14161D", 24)}TotalDrop</span>
        <span class="tag ok">VERIFIED</span>
      </div>
      <div class="center">${doneSvg("#14161D", "#F7F7F5", 76)}<p class="disp">Transfer complete</p><p class="muted">Saved to Downloads/TotalDrop and checked with SHA-256.</p></div>
      <div class="card">
        <span class="eyebrow">Verification words</span>
        <div class="words"><span class="word">north</span><span class="word">valley</span><span class="word">river</span><span class="word">forest</span></div>
      </div>
      <div class="card">
        <span class="eyebrow">Session summary</span>
        <div class="meta-strip">
          <div class="stat"><span class="eyebrow">Path</span><div class="val">LAN Direct</div></div>
          <div class="stat"><span class="eyebrow">Throughput</span><div class="val">184 MB/s</div></div>
          <div class="stat"><span class="eyebrow">Protocol</span><div class="val">QUIC · v0</div></div>
          <div class="stat"><span class="eyebrow">Alignment</span><div class="val">16 KB OK</div></div>
        </div>
      </div>
      <div class="btn sec">Open received folder</div>
      <div class="home-bar"></div>
    </div></div>
  </div></body></html>`;
}

function linuxHtml() {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><style>
    __FONTS__
    *{box-sizing:border-box;margin:0;padding:0}
    html,body{width:1228px;height:824px;overflow:hidden;font-family:"Atkinson Hyperlegible",system-ui,sans-serif;background:#0F1116;color:#F2F4F8;-webkit-font-smoothing:antialiased}
    .desktop{width:1228px;height:824px;padding:42px 54px;display:flex;flex-direction:column;gap:22px;background-color:#0F1116;background-image:radial-gradient(#232836 1.25px,transparent 1.25px);background-size:26px 26px}
    .topbar{height:38px;display:flex;align-items:center;justify-content:space-between;padding:0 16px;background:#161922;border:1px solid #282E3D;border-radius:8px;font-family:"IBM Plex Mono",monospace;font-size:12px;color:#A3ABB9}
    .topbar strong{color:#F2F4F8}
    .window{flex:1;display:flex;flex-direction:column;background:#161922;border:1px solid #282E3D;border-radius:12px;overflow:hidden}
    .titlebar{height:52px;display:flex;align-items:center;justify-content:space-between;padding:0 22px;background:#11141C;border-bottom:1px solid #282E3D}
    .win-brand{display:flex;align-items:center;gap:10px;font-family:"Bricolage Grotesque",sans-serif;font-weight:800;font-size:18px;letter-spacing:-.025em;color:#F2F4F8}
    .win-meta{display:flex;align-items:center;gap:12px}
    .badge{font-family:"IBM Plex Mono",monospace;font-size:11px;font-weight:600;padding:4px 10px;border-radius:999px;border:1px solid #28406E;background:#182642;color:#7DB4FF}
    .badge.ok{border-color:#1F5C48;background:#0F2A22;color:#6EE7B7}
    .win-dots{display:flex;gap:8px}
    .win-dot{width:11px;height:11px;border-radius:50%;border:1.5px solid #4A5266}
    .body{flex:1;display:grid;grid-template-columns:236px 1fr;min-height:0}
    .rail{background:#12151D;border-right:1px solid #282E3D;padding:20px 16px;display:flex;flex-direction:column;gap:6px}
    .nav{display:flex;align-items:center;gap:10px;padding:11px 14px;border-radius:8px;font-size:14px;font-weight:700;color:#A3ABB9}
    .nav.active{background:#182642;color:#7DB4FF;border:1px solid #28406E}
    .nav svg{width:18px;height:18px;fill:none;stroke:currentColor;stroke-width:1.75;stroke-linecap:round;stroke-linejoin:round}
    .rail-foot{margin-top:auto;padding:14px;border:1px solid #282E3D;border-radius:8px;background:#161922;display:flex;flex-direction:column;gap:6px}
    .eyebrow{font-family:"IBM Plex Mono",monospace;font-size:10px;font-weight:600;letter-spacing:.06em;text-transform:uppercase;color:#A3ABB9}
    .mono{font-family:"IBM Plex Mono",monospace;font-weight:600}
    .pane{padding:28px 32px;display:flex;flex-direction:column;gap:20px}
    .pane-head{display:flex;align-items:flex-end;justify-content:space-between;gap:16px}
    .pane-head h1{font-family:"Bricolage Grotesque",sans-serif;font-weight:800;font-size:28px;letter-spacing:-.03em}
    .sub{font-size:14px;color:#A3ABB9;margin-top:4px}
    .grid-2{display:grid;grid-template-columns:1.1fr .9fr;gap:16px}
    .panel{background:#0F1116;border:1px solid #282E3D;border-radius:10px;padding:20px;display:flex;flex-direction:column;gap:12px}
    .code{font-family:"Bricolage Grotesque",sans-serif;font-weight:800;font-size:30px;letter-spacing:-.02em;color:#F2F4F8}
    .words{display:flex;flex-wrap:wrap;gap:6px}
    .word{font-family:"IBM Plex Mono",monospace;font-size:12px;font-weight:600;padding:4px 10px;border-radius:999px;background:#1E222E;border:1px solid #282E3D;color:#F2F4F8}
    .prog-head{display:flex;justify-content:space-between;font-family:"IBM Plex Mono",monospace;font-size:12px;color:#A3ABB9}
    .prog-head strong{color:#F2F4F8}
    .track{height:10px;border-radius:999px;background:#1E222E;overflow:hidden;border:1px solid #282E3D}
    .fill{width:78%;height:100%;background:#7DB4FF;border-radius:999px}
    .files{display:grid;gap:8px}
    .file{display:flex;justify-content:space-between;align-items:center;padding:11px 14px;background:#161922;border:1px solid #282E3D;border-radius:8px;font-size:13px}
    .file-l{display:flex;align-items:center;gap:10px}
    .file-r{font-family:"IBM Plex Mono",monospace;font-size:12px;color:#A3ABB9}
    .footer-strip{display:grid;grid-template-columns:1.25fr .75fr;gap:16px}
    .cli-box{background:#161922;border:1px solid #282E3D;border-radius:10px;padding:14px 18px;display:flex;align-items:center;justify-content:space-between;gap:12px}
    .cli-cmd{font-family:"IBM Plex Mono",monospace;font-size:13px;color:#F2F4F8}
    .cli-cmd span{color:#7DB4FF}
  </style></head><body><div class="desktop">
    <div class="topbar">
      <span><strong>Omarchy · Hyprland</strong> &nbsp;|&nbsp; Qt 6.8 Wayland &nbsp;|&nbsp; Workspace 2</span>
      <span>14:22 &nbsp;·&nbsp; IPv6 Direct &nbsp;·&nbsp; System Theme Synced</span>
    </div>
    <div class="window">
      <div class="titlebar">
        <span class="win-brand">${markSvg("#F2F4F8", 22)}TotalDrop</span>
        <div class="win-meta">
          <span class="badge ok">ML-KEM-768 · DIRECT</span>
          <span class="badge">0.3.0-beta.7</span>
          <div class="win-dots"><span class="win-dot"></span><span class="win-dot"></span><span class="win-dot"></span></div>
        </div>
      </div>
      <div class="body">
        <div class="rail">
          <div class="nav active"><svg viewBox="0 0 24 24"><path d="M12 19V5M5 12l7-7 7 7"/></svg>Send</div>
          <div class="nav"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12l7 7 7-7"/></svg>Receive</div>
          <div class="nav"><svg viewBox="0 0 24 24"><rect x="6" y="4" width="12" height="16" rx="2"/><path d="M9 8h6M9 12h6"/></svg>Clipboard</div>
          <div class="nav"><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3"/></svg>Settings</div>
          <div class="rail-foot">
            <span class="eyebrow">Transport</span>
            <span class="mono" style="font-size:12px;color:#6EE7B7">LAN Direct · QUIC</span>
            <span style="font-size:12px;color:#A3ABB9">PCP port closed on exit</span>
          </div>
        </div>
        <div class="pane">
          <div class="pane-head">
            <div>
              <h1>Active transfer</h1>
              <p class="sub">Peer verified with four matching words. Encrypted on device with ephemeral keys.</p>
            </div>
            <span class="badge">SENDING 2 ITEMS</span>
          </div>
          <div class="grid-2">
            <div class="panel">
              <span class="eyebrow">One-time transfer code</span>
              <p class="code">7-harbor-rocket</p>
              <span class="eyebrow" style="margin-top:4px">Verification words</span>
              <div class="words"><span class="word">north</span><span class="word">valley</span><span class="word">river</span><span class="word">forest</span></div>
            </div>
            <div class="panel">
              <span class="eyebrow">Throughput &amp; progress</span>
              <div class="prog-head"><strong>78% complete</strong><span>312 MB/s</span></div>
              <div class="track"><div class="fill"></div></div>
              <div class="prog-head" style="margin-top:4px"><span>1.11 GB / 1.42 GB</span><span>ETA 1 s</span></div>
              <span style="font-size:12px;color:#A3ABB9;margin-top:auto">Idle suspend inhibited via systemd-logind</span>
            </div>
          </div>
          <div class="panel" style="gap:10px">
            <span class="eyebrow">Transfer queue</span>
            <div class="files">
              <div class="file"><span class="file-l"><span class="mono" style="color:#7DB4FF">ARCHIVE</span><span class="mono">trip-photos.tar</span></span><span class="file-r">1.42 GB · Streaming</span></div>
              <div class="file"><span class="file-l"><span class="mono" style="color:#6EE7B7">DONE</span><span class="mono">architecture-notes.pdf</span></span><span class="file-r">4.8 MB · SHA-256 OK</span></div>
            </div>
          </div>
        </div>
      </div>
    </div>
    <div class="footer-strip">
      <div class="cli-box">
        <span class="cli-cmd"><span>$</span> totaldrop receive 7-harbor-rocket</span>
        <span class="eyebrow">CLI INCLUDED</span>
      </div>
      <div class="cli-box">
        <span class="mono" style="font-size:12px;color:#F2F4F8">Dolphin · Files · Nemo</span>
        <span class="eyebrow">CONTEXT MENU</span>
      </div>
    </div>
  </div></body></html>`;
}

const ASSETS = [
  { name: "android.png", width: 1600, height: 849, html: androidHtml() },
  { name: "linux.png", width: 1228, height: 824, html: linuxHtml() },
];

const sha = (s) => createHash("sha256").update(s).digest("hex");

function killChromeTree(proc) {
  if (!proc || !proc.pid) return;
  try {
    if (process.platform !== "win32") process.kill(-proc.pid, "SIGKILL");
    else proc.kill("SIGKILL");
  } catch {
    try { proc.kill("SIGKILL"); } catch { /* already exited */ }
  }
}

async function renderCdp(jobs, baseUrl) {
  const chrome = findChrome();
  if (!chrome) throw new Error("Chrome/Chromium is required to render showcase PNGs");
  const userDataDir = mkdtempSync(join(tmpdir(), "td-showcase-cdp-"));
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
    { stdio: ["ignore", "pipe", "pipe"], detached: process.platform !== "win32", env: buildChromeEnv() },
  );
  proc.stdout.resume();
  let ws = null;
  try {
    let debugPort = null;
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("Chrome CDP startup timeout")), 15000);
      proc.once("exit", (code) => { clearTimeout(timer); reject(new Error(`Chrome exited (${code})`)); });
      proc.stderr.on("data", (d) => {
        const m = d.toString().match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
        if (m) { debugPort = m[1]; clearTimeout(timer); resolve(); }
      });
    });
    const list = await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json();
    ws = new WebSocket(list.find((t) => t.type === "page").webSocketDebuggerUrl);
    await new Promise((res, rej) => {
      ws.addEventListener("open", res, { once: true });
      ws.addEventListener("error", () => rej(new Error("CDP open error")), { once: true });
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
    for (const job of jobs) {
      await send("Emulation.setDeviceMetricsOverride", { width: job.width, height: job.height, deviceScaleFactor: 1, mobile: false });
      job.serve(job.html.replace("__FONTS__", fontCss(baseUrl)));
      await send("Page.navigate", { url: `${baseUrl}/render?asset=${encodeURIComponent(job.name)}` });
      await send("Runtime.evaluate", { expression: "document.fonts ? document.fonts.ready : Promise.resolve()", awaitPromise: true });
      await new Promise((r) => setTimeout(r, 120));
      const shot = await send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: job.width, height: job.height, scale: 1 } });
      const buf = Buffer.from(shot.data, "base64");
      writeFileSync(join(root, "site", "public", "assets", job.name), buf);
      writeFileSync(join(root, "docs", "assets", job.name), buf);
    }
  } finally {
    if (ws) try { ws.close(); } catch { /* ignore */ }
    killChromeTree(proc);
    rmSync(userDataDir, { recursive: true, force: true });
  }
}

const doWrite = process.argv.includes("--write");
if (doWrite) {
  let currentHtml = "";
  const server = createServer((req, res) => {
    const urlPath = (req.url || "/").split("?")[0];
    if (urlPath === "/render") {
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
      res.end(currentHtml);
      return;
    }
    const fontName = urlPath.replace(/^\/+/, "");
    if (ALLOWED_FONTS.has(fontName)) {
      const fp = join(fontsDir, fontName);
      if (existsSync(fp) && statSync(fp).isFile()) {
        res.writeHead(200, { "Content-Type": "font/woff2" });
        res.end(readFileSync(fp));
        return;
      }
    }
    res.writeHead(404);
    res.end();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;
  try {
    await renderCdp(ASSETS.map((a) => ({ ...a, serve: (h) => { currentHtml = h; } })), baseUrl);
  } finally {
    server.close();
  }
  const record = Object.fromEntries(ASSETS.map((a) => [a.name, sha(a.html)]));
  writeFileSync(sourcesFile, JSON.stringify(record, null, 2) + "\n");
}

const errors = [];
const recorded = existsSync(sourcesFile) ? JSON.parse(readFileSync(sourcesFile, "utf8")) : {};
for (const a of ASSETS) {
  const pubPath = join(root, "site", "public", "assets", a.name);
  const docPath = join(root, "docs", "assets", a.name);
  if (!existsSync(pubPath) || !existsSync(docPath)) {
    errors.push(`${a.name} missing: run node site/tools/showcase-assets.mjs --write`);
    continue;
  }
  if (recorded[a.name] !== sha(a.html)) {
    errors.push(`${a.name} stale: run node site/tools/showcase-assets.mjs --write`);
    continue;
  }
  const pBuf = readFileSync(pubPath);
  const dBuf = readFileSync(docPath);
  if (!pBuf.equals(dBuf)) errors.push(`docs/assets/${a.name} differs from site/public/assets/${a.name}`);
  if (pBuf.readUInt32BE(16) !== a.width || pBuf.readUInt32BE(20) !== a.height) {
    errors.push(`${a.name} has wrong PNG dimensions`);
  }
}

if (errors.length) {
  console.error(errors.join("\n"));
  process.exit(1);
}
console.log(`showcase assets ok: ${ASSETS.length} Monochrome Ink PNGs`);

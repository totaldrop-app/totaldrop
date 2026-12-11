// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The brand page's downloads, social media kit, press cards, OpenGraph preview,
// and README lockups, generated deterministically from the Monochrome Ink Beam
// Drop mark geometry (ADR 0030, docs/tasarim.md) and the Bricolage Grotesque
// wordmark outline:
//   node site/tools/brand-files.mjs           check the files are up to date (CI)
//   node site/tools/brand-files.mjs --write   write the SVG files
//   node site/tools/brand-files.mjs --png     write SVGs and render every PNG
// Each PNG's source hash is recorded in png-sources.json beside this script so
// stale PNGs fail CI. The desktop icon is cross-checked against
// packaging/linux/app.totaldrop.TotalDrop.svg and its symbolic variant.
import { readFileSync, writeFileSync, existsSync, statSync, mkdtempSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { buildChromeEnv, findChrome } from "./check-layout-320.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const out = join(root, "site", "public", "brand", "files");
const fontsDir = join(root, "site", "public", "fonts");

// Canonical Beam Drop mark on its 112-unit canvas (ADR 0030) and Monochrome Ink palette.
const MARK = "M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z";
const INK = "#14161D";
const CHALK = "#F2F4F8";
const ALABASTER = "#F7F7F5";
const OBSIDIAN = "#0F1116";
const SURFACE_L = "#FFFFFF";
const SURFACE_D = "#161922";
const RULE_L = "#DFDFE2";
const RULE_D = "#282E3D";
const MUTED_L = "#4A4F5C";
const MUTED_D = "#A3ABB9";

// "TotalDrop" in Bricolage Grotesque 800, from site/tools/wordmark.py:
// font units, 1000 per em, baseline at y = 0, 4541 units wide, cap height 660.
const WORDMARK = "M208 0V-660H370V0ZM16 -526V-660H564V-526Z M784 14Q704 14 642 -17Q581 -48 546 -110Q511 -172 511 -265Q511 -358 546 -420Q581 -481 643 -512Q705 -542 785 -542Q865 -542 927 -511Q989 -480 1024 -418Q1059 -357 1059 -264Q1059 -169 1023 -107Q987 -45 924 -16Q862 14 784 14ZM789 -103Q825 -103 849 -120Q873 -136 885 -170Q897 -204 897 -254Q897 -307 884 -344Q871 -380 846 -400Q820 -419 780 -419Q746 -419 722 -402Q697 -386 685 -352Q673 -318 673 -267Q673 -185 704 -144Q734 -103 789 -103Z M1324 13Q1231 13 1187 -36Q1143 -86 1143 -195V-402H1068L1071 -527H1125Q1157 -528 1174 -537Q1190 -546 1194 -571L1207 -645H1298V-528H1425V-397H1298V-202Q1298 -168 1314 -152Q1331 -136 1365 -136Q1384 -136 1401 -140Q1418 -144 1429 -151V-2Q1397 8 1370 10Q1344 13 1324 13Z M1613 14Q1569 14 1535 -4Q1501 -21 1482 -54Q1463 -88 1463 -136Q1463 -181 1480 -210Q1498 -240 1532 -258Q1565 -275 1612 -286Q1659 -298 1719 -307Q1748 -312 1768 -316Q1787 -321 1797 -331Q1807 -341 1807 -360Q1807 -385 1789 -403Q1771 -421 1731 -421Q1703 -421 1680 -411Q1658 -401 1642 -382Q1626 -363 1618 -336L1476 -378Q1489 -420 1512 -451Q1536 -482 1569 -502Q1602 -523 1644 -532Q1687 -542 1735 -542Q1815 -542 1866 -516Q1916 -491 1940 -438Q1965 -384 1965 -300V-219Q1965 -183 1966 -146Q1968 -110 1970 -74Q1973 -37 1977 0H1835Q1831 -23 1827 -56Q1823 -88 1821 -122H1802Q1788 -84 1762 -52Q1735 -21 1698 -4Q1660 14 1613 14ZM1686 -100Q1704 -100 1722 -106Q1741 -113 1758 -124Q1775 -136 1789 -153Q1803 -170 1810 -190L1808 -269L1830 -264Q1811 -252 1788 -245Q1765 -238 1742 -234Q1718 -230 1696 -226Q1673 -221 1656 -214Q1638 -207 1628 -195Q1618 -183 1618 -162Q1618 -134 1637 -117Q1656 -100 1686 -100Z M2049 0V-720H2207V0Z M2379 0V-130H2570Q2622 -130 2657 -152Q2692 -174 2710 -218Q2727 -262 2727 -328Q2727 -381 2716 -419Q2705 -457 2684 -482Q2662 -506 2628 -518Q2595 -530 2550 -530H2379V-660H2544Q2667 -660 2745 -621Q2823 -582 2859 -510Q2895 -437 2895 -336Q2895 -258 2876 -201Q2858 -144 2826 -106Q2794 -67 2752 -44Q2711 -20 2666 -10Q2620 0 2575 0ZM2304 0V-660H2465V0Z M2967 0V-245V-528H3099L3102 -349H3122Q3129 -419 3148 -460Q3168 -502 3204 -521Q3241 -540 3295 -540Q3303 -540 3313 -540Q3323 -539 3336 -537L3330 -365Q3314 -373 3296 -376Q3277 -378 3263 -378Q3224 -378 3196 -363Q3167 -348 3150 -317Q3134 -286 3129 -239V0Z M3621 14Q3541 14 3480 -17Q3418 -48 3383 -110Q3348 -172 3348 -265Q3348 -358 3383 -420Q3418 -481 3480 -512Q3542 -542 3622 -542Q3702 -542 3764 -511Q3826 -480 3861 -418Q3896 -357 3896 -264Q3896 -169 3860 -107Q3824 -45 3762 -16Q3699 14 3621 14ZM3626 -103Q3662 -103 3686 -120Q3710 -136 3722 -170Q3734 -204 3734 -254Q3734 -307 3721 -344Q3708 -380 3682 -400Q3657 -419 3617 -419Q3583 -419 3558 -402Q3534 -386 3522 -352Q3510 -318 3510 -267Q3510 -185 3540 -144Q3571 -103 3626 -103Z M3955 169V-258V-528H4087L4089 -378L4107 -376Q4116 -432 4139 -469Q4162 -506 4198 -524Q4235 -542 4282 -542Q4352 -542 4402 -508Q4453 -474 4480 -411Q4507 -348 4507 -260Q4507 -182 4484 -120Q4460 -58 4412 -22Q4365 14 4292 14Q4243 14 4209 -4Q4175 -21 4152 -55Q4128 -89 4112 -140H4093Q4099 -113 4104 -85Q4109 -57 4112 -31Q4116 -5 4116 19V169ZM4233 -113Q4266 -113 4290 -131Q4313 -149 4326 -182Q4339 -215 4339 -259Q4339 -306 4326 -340Q4312 -373 4287 -392Q4262 -410 4229 -410Q4198 -410 4176 -396Q4155 -383 4142 -362Q4128 -340 4122 -316Q4116 -292 4116 -271V-249Q4116 -230 4121 -211Q4126 -192 4136 -174Q4146 -157 4160 -143Q4174 -129 4192 -121Q4211 -113 4233 -113Z";

const svg = (viewBox, body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${viewBox}">${body}</svg>\n`;
const mark = (fill) => svg("0 0 112 112", `<path fill="${fill}" d="${MARK}"/>`);

// The logo: the mark, then the wordmark, matching the site's header.
const logo = (markFill, nameFill) => {
  const box = 1333, gap = 260, k = box / 112, top = -330 - box / 2;
  return svg(`0 ${Math.round(top)} ${box + gap + 4541} ${box}`,
    `<path fill="${markFill}" transform="translate(0 ${top}) scale(${k.toFixed(4)})" d="${MARK}"/>` +
    `<path fill="${nameFill}" transform="translate(${box + gap} 0)" d="${WORDMARK}"/>`);
};

// The Monochrome Ink app icon squircle: Chalk White Beam Drop mark at 0.68 on Obsidian Ink.
const icon = svg("0 0 128 128", `<rect x="8" y="8" width="112" height="112" rx="28" fill="${INK}"/><g transform="translate(25.92 25.92) scale(0.68)"><path fill="${CHALK}" d="${MARK}"/></g>`);

// README lockups (docs/assets/lockup-light.svg & lockup-dark.svg), keeping clean compact viewBox.
const readmeLockup = (fill) => {
  const box = 1333, gap = 260, k = box / 112, top = -330 - box / 2;
  const vb = `0 ${Math.round(top)} ${box + gap + 4541} ${box}`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${vb}" width="588" height="128" role="img" aria-label="TotalDrop">` +
    `<path fill="${fill}" transform="translate(0 ${top}) scale(${k.toFixed(4)})" d="${MARK}"/>` +
    `<path fill="${fill}" transform="translate(${box + gap} 0)" d="${WORDMARK}"/></svg>\n`;
};

const FILES = {
  "totaldrop-mark.svg": mark(INK),
  "totaldrop-mark-dark.svg": mark(CHALK),
  "totaldrop-mark-black.svg": mark("#000000"),
  "totaldrop-mark-white.svg": mark("#FFFFFF"),
  "totaldrop-logo.svg": logo(INK, INK),
  "totaldrop-logo-dark.svg": logo(CHALK, CHALK),
  "totaldrop-icon.svg": icon,
};

// Editorial Mineral Monochrome HTML templates for Social Media, Press & OpenGraph PNGs.
const fontCss = (base) => `
  @font-face { font-family: "Bricolage Grotesque"; font-weight: 800; src: url("${base}/bricolage-grotesque-latin-800-normal.woff2") format("woff2"); }
  @font-face { font-family: "Atkinson Hyperlegible"; font-weight: 400; src: url("${base}/atkinson-hyperlegible-latin-400-normal.woff2") format("woff2"); }
  @font-face { font-family: "Atkinson Hyperlegible"; font-weight: 700; src: url("${base}/atkinson-hyperlegible-latin-700-normal.woff2") format("woff2"); }
  @font-face { font-family: "IBM Plex Mono"; font-weight: 600; src: url("${base}/ibm-plex-mono-latin-600-normal.woff2") format("woff2"); }
`;

const lockupInline = (fill, hPx) => {
  const box = 1333, gap = 260, k = box / 112, top = -330 - box / 2;
  const wPx = Math.round((hPx * (box + gap + 4541)) / box);
  return `<svg width="${wPx}" height="${hPx}" viewBox="0 ${Math.round(top)} ${box + gap + 4541} ${box}" aria-hidden="true">` +
    `<path fill="${fill}" transform="translate(0 ${top}) scale(${k.toFixed(4)})" d="${MARK}"/>` +
    `<path fill="${fill}" transform="translate(${box + gap} 0)" d="${WORDMARK}"/></svg>`;
};

const markInline = (fill, sizePx) =>
  `<svg width="${sizePx}" height="${sizePx}" viewBox="0 0 112 112" aria-hidden="true"><path fill="${fill}" d="${MARK}"/></svg>`;

// Crisp minimalist Phone -> PC direct-drop illustration (zero vendor logos, zero text).
const directDropGraphic = (fg, muted, surface, rule, scale = 1) => `
  <svg width="${Math.round(220 * scale)}" height="${Math.round(260 * scale)}" viewBox="0 0 220 260" aria-hidden="true">
    <!-- Minimalist Phone (top) -->
    <rect x="86" y="10" width="48" height="74" rx="11" fill="${surface}" stroke="${fg}" stroke-width="2.5"/>
    <rect x="92" y="16" width="36" height="62" rx="7" fill="none" stroke="${rule}" stroke-width="1.5"/>
    <line x1="104" y1="22" x2="116" y2="22" stroke="${muted}" stroke-width="2" stroke-linecap="round"/>
    <line x1="103" y1="73" x2="117" y2="73" stroke="${muted}" stroke-width="2" stroke-linecap="round"/>
    <!-- Falling liquid droplet + satellite micro-drop -->
    <circle cx="110" cy="98" r="3.4" fill="${fg}"/>
    <path fill="${fg}" d="M110 107 C113 113 119 120 119 125 A9 9 0 1 1 101 125 C101 120 107 113 110 107 Z"/>
    <!-- Minimalist Pro Display (bottom) with Beam Drop mark inside -->
    <path d="M97 230 L90 247 L130 247 L123 230 Z" fill="${surface}" stroke="${fg}" stroke-width="2.4" stroke-linejoin="round"/>
    <line x1="74" y1="248" x2="146" y2="248" stroke="${fg}" stroke-width="2.8" stroke-linecap="round"/>
    <rect x="30" y="138" width="160" height="94" rx="12" fill="${surface}" stroke="${fg}" stroke-width="2.5"/>
    <rect x="37" y="145" width="146" height="80" rx="6" fill="none" stroke="${rule}" stroke-width="1.5"/>
    <circle cx="48" cy="154" r="2.2" fill="${muted}"/>
    <circle cx="56" cy="154" r="2.2" fill="${muted}"/>
    <circle cx="64" cy="154" r="2.2" fill="${muted}"/>
    <ellipse cx="110" cy="208" rx="46" ry="10" fill="none" stroke="${muted}" stroke-width="1.5" opacity="0.55"/>
    <ellipse cx="110" cy="208" rx="28" ry="6" fill="none" stroke="${fg}" stroke-width="1.5" opacity="0.45"/>
    <g transform="translate(83 156) scale(0.48)"><path fill="${fg}" d="${MARK}"/></g>
  </svg>
`;

function cardShell(w, h, theme, innerHtml) {
  const dark = theme === "dark";
  const bg = dark ? OBSIDIAN : ALABASTER;
  const fg = dark ? CHALK : INK;
  const dot = dark ? "#232836" : "#D6D8DF";
  return `<!doctype html><html><head><meta charset="utf-8"><style>
    __FONTS__
    *{box-sizing:border-box;margin:0;padding:0}
    html,body{width:${w}px;height:${h}px;overflow:hidden;background:${bg};color:${fg};
      font-family:"Atkinson Hyperlegible",system-ui,sans-serif;-webkit-font-smoothing:antialiased}
    .canvas{position:relative;width:${w}px;height:${h}px;background:${bg};
      background-image:radial-gradient(${dot} 1.3px, transparent 1.3px);background-size:28px 28px;
      display:flex;align-items:center;justify-content:center;overflow:hidden}
    .mono{font-family:"IBM Plex Mono",ui-monospace,monospace;font-weight:600;letter-spacing:0.06em;text-transform:uppercase}
    .disp{font-family:"Bricolage Grotesque",system-ui,sans-serif;font-weight:800;letter-spacing:-0.035em;line-height:1.06}
  </style></head><body><div class="canvas">${innerHtml}</div></body></html>`;
}

function avatarHtml(theme) {
  const dark = theme === "dark";
  const bg = dark ? INK : ALABASTER;
  const fg = dark ? CHALK : INK;
  return `<!doctype html><html><head><meta charset="utf-8"><style>
    *{box-sizing:border-box;margin:0;padding:0}
    html,body{width:1080px;height:1080px;background:${bg};display:flex;align-items:center;justify-content:center}
  </style></head><body>${markInline(fg, 580)}</body></html>`;
}

function bannerXHtml(theme) {
  const dark = theme === "dark";
  const fg = dark ? CHALK : INK;
  const muted = dark ? MUTED_D : MUTED_L;
  const rule = dark ? RULE_D : RULE_L;
  const surface = dark ? SURFACE_D : SURFACE_L;
  // Keep bottom-left avatar overlay zone (x < 340, y > 320) completely clean.
  return cardShell(1500, 500, theme, `
    <div style="width:100%;height:100%;padding:56px 96px 56px 360px;display:flex;flex-direction:column;justify-content:space-between;align-items:flex-start">
      ${lockupInline(fg, 74)}
      <div style="display:flex;flex-direction:column;gap:14px">
        <p class="disp" style="font-size:52px;color:${fg}">Send files straight to another device.</p>
        <p style="font-size:24px;color:${muted}">End-to-end encrypted with post-quantum keys. No accounts, no cloud middleman.</p>
      </div>
      <div class="mono" style="font-size:17px;color:${muted};padding:10px 18px;border:1.5px solid ${rule};border-radius:999px;background:${surface}">
        ML-KEM-768 · Direct P2P · 35 Languages · Open Source · totaldrop.app
      </div>
    </div>
  `);
}

function bannerFbHtml(theme) {
  const dark = theme === "dark";
  const fg = dark ? CHALK : INK;
  const muted = dark ? MUTED_D : MUTED_L;
  const rule = dark ? RULE_D : RULE_L;
  const surface = dark ? SURFACE_D : SURFACE_L;
  // Centered strictly inside 1060px wide x 480px tall mobile-safe region.
  return cardShell(1640, 624, theme, `
    <div style="width:1040px;display:flex;flex-direction:column;align-items:center;text-align:center;gap:24px">
      ${lockupInline(fg, 88)}
      <p class="disp" style="font-size:56px;color:${fg};max-width:940px">Send files and text straight to another device.</p>
      <p style="font-size:25px;color:${muted};max-width:820px">Post-quantum encrypted, direct peer-to-peer, free and open source.</p>
      <div class="mono" style="font-size:18px;color:${fg};padding:11px 22px;border:1.5px solid ${rule};border-radius:999px;background:${surface}">
        totaldrop.app · Android · Linux · CLI
      </div>
    </div>
  `);
}

function socialSquareHtml() {
  return cardShell(1080, 1080, "dark", `
    <div style="width:100%;height:100%;padding:84px;display:flex;flex-direction:column;justify-content:space-between">
      <div style="display:flex;align-items:center;justify-content:space-between">
        ${lockupInline(CHALK, 58)}
        <span class="mono" style="font-size:18px;color:${MUTED_D};padding:8px 16px;border:1.5px solid ${RULE_D};border-radius:999px;background:${SURFACE_D}">FREE · OPEN SOURCE</span>
      </div>
      <div style="display:flex;align-items:center;justify-content:center;padding:12px 0">
        ${directDropGraphic(CHALK, MUTED_D, SURFACE_D, RULE_D, 1.55)}
      </div>
      <div style="display:flex;flex-direction:column;gap:14px">
        <p class="disp" style="font-size:54px;color:${CHALK}">Direct encrypted file transfer.</p>
        <div style="display:flex;align-items:center;justify-content:space-between;gap:20px">
          <p style="font-size:26px;color:${MUTED_D}">No accounts. No cloud middleman.</p>
          <span class="mono" style="font-size:22px;color:${CHALK}">totaldrop.app</span>
        </div>
      </div>
    </div>
  `);
}

function socialPortraitHtml() {
  return cardShell(1080, 1350, "dark", `
    <div style="width:100%;height:100%;padding:84px;display:flex;flex-direction:column;justify-content:space-between">
      <div style="display:flex;align-items:center;justify-content:space-between">
        ${lockupInline(CHALK, 56)}
        <span class="mono" style="font-size:17px;color:${MUTED_D}">@totaldropapp</span>
      </div>
      <div style="display:flex;flex-direction:column;align-items:center;text-align:center;gap:32px">
        ${markInline(CHALK, 230)}
        <p class="disp" style="font-size:62px;color:${CHALK};max-width:860px">Send files straight to another device.</p>
        <p style="font-size:28px;color:${MUTED_D};max-width:780px;line-height:1.45">Share a short transfer code. Nobody in between can read what you send.</p>
      </div>
      <div style="display:grid;grid-template-columns:1fr 1fr;gap:18px">
        <div style="background:${SURFACE_D};border:1.5px solid ${RULE_D};border-radius:24px;padding:24px 28px">
          <p class="mono" style="font-size:15px;color:${MUTED_D};margin-bottom:8px">ENCRYPTION</p>
          <p class="disp" style="font-size:30px;color:${CHALK}">ML-KEM-768</p>
        </div>
        <div style="background:${SURFACE_D};border:1.5px solid ${RULE_D};border-radius:24px;padding:24px 28px">
          <p class="mono" style="font-size:15px;color:${MUTED_D};margin-bottom:8px">ARCHITECTURE</p>
          <p class="disp" style="font-size:30px;color:${CHALK}">Direct P2P</p>
        </div>
        <div style="background:${SURFACE_D};border:1.5px solid ${RULE_D};border-radius:24px;padding:24px 28px">
          <p class="mono" style="font-size:15px;color:${MUTED_D};margin-bottom:8px">LOCALIZATION</p>
          <p class="disp" style="font-size:30px;color:${CHALK}">35 Languages</p>
        </div>
        <div style="background:${SURFACE_D};border:1.5px solid ${RULE_D};border-radius:24px;padding:24px 28px">
          <p class="mono" style="font-size:15px;color:${MUTED_D};margin-bottom:8px">PRIVACY</p>
          <p class="disp" style="font-size:30px;color:${CHALK}">Zero Accounts</p>
        </div>
      </div>
      <div style="display:flex;align-items:center;justify-content:space-between;border-top:1.5px solid ${RULE_D};padding-top:26px">
        <span class="mono" style="font-size:20px;color:${MUTED_D}">ANDROID · LINUX · CLI</span>
        <span class="mono" style="font-size:22px;color:${CHALK}">totaldrop.app</span>
      </div>
    </div>
  `);
}

function socialVerticalHtml() {
  // Respect Instagram Reels & TikTok UI safe zones (top 270px, bottom 440px, right 150px clear).
  return cardShell(1080, 1920, "dark", `
    <div style="width:100%;height:100%;padding:290px 150px 450px 100px;display:flex;flex-direction:column;justify-content:space-between;align-items:center;text-align:center">
      ${lockupInline(CHALK, 68)}
      <div style="display:flex;flex-direction:column;align-items:center;gap:34px">
        ${directDropGraphic(CHALK, MUTED_D, SURFACE_D, RULE_D, 1.8)}
        <p class="disp" style="font-size:64px;color:${CHALK};max-width:780px">Direct encrypted file transfer.</p>
        <p style="font-size:30px;color:${MUTED_D};max-width:700px;line-height:1.45">Post-quantum keys. Zero accounts. Free and open source.</p>
      </div>
      <div class="mono" style="font-size:22px;color:${CHALK};padding:16px 32px;border:1.5px solid ${RULE_D};border-radius:999px;background:${SURFACE_D}">
        totaldrop.app
      </div>
    </div>
  `);
}

function pressCardHtml(w, h, theme) {
  const dark = theme === "dark";
  const fg = dark ? CHALK : INK;
  const muted = dark ? MUTED_D : MUTED_L;
  const surface = dark ? SURFACE_D : SURFACE_L;
  const raised = dark ? "#1E222E" : "#EEEEEC";
  const rule = dark ? RULE_D : RULE_L;
  const compact = w < 1400;
  const pad = compact ? "58px 68px" : "80px 92px";
  const h1Size = compact ? 52 : 66;
  const subSize = compact ? 22 : 27;
  const codeSize = compact ? 32 : 40;
  const logoH = compact ? 54 : 68;
  const dropS = compact ? 136 : 176;
  return cardShell(w, h, theme, `
    <div style="width:100%;height:100%;padding:${pad};display:grid;grid-template-columns:1.22fr 0.78fr;gap:${compact ? 48 : 68}px;align-items:center">
      <div style="display:flex;flex-direction:column;gap:${compact ? 24 : 32}px;align-items:flex-start">
        ${lockupInline(fg, logoH)}
        <p class="disp" style="font-size:${h1Size}px;color:${fg}">Send files and text straight to another device.</p>
        <p style="font-size:${subSize}px;color:${muted};line-height:1.45;max-width:660px">End-to-end encrypted with post-quantum ML-KEM-768 keys. Share a short code; nobody in between can read what you send.</p>
        <div class="mono" style="font-size:${compact ? 15 : 18}px;color:${muted};padding:10px 18px;border:1.5px solid ${rule};border-radius:999px;background:${surface}">
          Post-quantum · Direct P2P · 35 Languages · Zero Accounts
        </div>
      </div>
      <div style="display:flex;flex-direction:column;align-items:center;gap:${compact ? 22 : 28}px">
        ${markInline(fg, dropS)}
        <div style="width:100%;background:${surface};border:1.5px solid ${rule};border-radius:26px;padding:${compact ? 24 : 30}px;display:flex;flex-direction:column;gap:${compact ? 14 : 18}px">
          <span class="mono" style="font-size:${compact ? 13 : 15}px;color:${muted}">TRANSFER CODE</span>
          <p class="disp" style="font-size:${codeSize}px;color:${fg}">7-harbor-rocket</p>
          <div style="border-top:1.5px solid ${rule};padding-top:${compact ? 12 : 16}px;display:flex;flex-wrap:wrap;gap:8px">
            ${["north", "valley", "river", "forest"].map((word) => `<span class="mono" style="font-size:${compact ? 13 : 15}px;color:${fg};background:${raised};padding:6px 14px;border-radius:999px;text-transform:none;letter-spacing:0">${word}</span>`).join("")}
          </div>
        </div>
      </div>
    </div>
  `);
}

// Core transparent vector PNGs rendered from SVG FILES: [svgName, pngName, width].
const PNGS = [
  ["totaldrop-mark.svg", "totaldrop-mark.png", 1024],
  ["totaldrop-mark-dark.svg", "totaldrop-mark-dark.png", 1024],
  ["totaldrop-logo.svg", "totaldrop-logo.png", 2400],
  ["totaldrop-logo-dark.svg", "totaldrop-logo-dark.png", 2400],
  ["totaldrop-icon.svg", "totaldrop-icon.png", 1024],
];

// Social media, press & OpenGraph PNGs rendered from Mineral Monochrome HTML templates.
const SOCIAL_PNGS = [
  { file: "totaldrop-avatar-dark.png", dest: out, width: 1080, height: 1080, html: avatarHtml("dark") },
  { file: "totaldrop-avatar-light.png", dest: out, width: 1080, height: 1080, html: avatarHtml("light") },
  { file: "totaldrop-banner-x-dark.png", dest: out, width: 1500, height: 500, html: bannerXHtml("dark") },
  { file: "totaldrop-banner-x-light.png", dest: out, width: 1500, height: 500, html: bannerXHtml("light") },
  { file: "totaldrop-banner-facebook-dark.png", dest: out, width: 1640, height: 624, html: bannerFbHtml("dark") },
  { file: "totaldrop-banner-facebook-light.png", dest: out, width: 1640, height: 624, html: bannerFbHtml("light") },
  { file: "totaldrop-social-square-dark.png", dest: out, width: 1080, height: 1080, html: socialSquareHtml() },
  { file: "totaldrop-social-portrait-dark.png", dest: out, width: 1080, height: 1350, html: socialPortraitHtml() },
  { file: "totaldrop-social-vertical-dark.png", dest: out, width: 1080, height: 1920, html: socialVerticalHtml() },
  { file: "totaldrop-press-card-dark.png", dest: out, width: 1600, height: 900, html: pressCardHtml(1600, 900, "dark") },
  { file: "totaldrop-press-card-light.png", dest: out, width: 1600, height: 900, html: pressCardHtml(1600, 900, "light") },
  { file: "social-preview.png", dest: join(root, "site", "public"), mirror: join(root, "docs", "assets", "social-preview.png"), width: 1280, height: 640, html: pressCardHtml(1280, 640, "dark") },
];

const DOC_SVGS = [
  [join(root, "docs", "assets", "lockup-light.svg"), readmeLockup(INK)],
  [join(root, "docs", "assets", "lockup-dark.svg"), readmeLockup(CHALK)],
];

const ALLOWED_FONTS = new Set([
  "bricolage-grotesque-latin-800-normal.woff2",
  "atkinson-hyperlegible-latin-400-normal.woff2",
  "atkinson-hyperlegible-latin-700-normal.woff2",
  "ibm-plex-mono-latin-600-normal.woff2",
]);

const args = process.argv.slice(2);
const doWrite = args.includes("--write") || args.includes("--png");
const doPng = args.includes("--png");
const errors = [];

for (const [name, text] of Object.entries(FILES)) {
  const path = join(out, name);
  if (doWrite) writeFileSync(path, text);
  else if (!existsSync(path) || readFileSync(path, "utf8") !== text) errors.push(`${name} is out of date: run node site/tools/brand-files.mjs --write`);
}
for (const [path, text] of DOC_SVGS) {
  if (doWrite) writeFileSync(path, text);
  else if (!existsSync(path) || readFileSync(path, "utf8") !== text) errors.push(`${path} is out of date: run node site/tools/brand-files.mjs --write`);
}
const linuxIcon = join(root, "packaging", "linux", "app.totaldrop.TotalDrop.svg");
if (!existsSync(linuxIcon) || readFileSync(linuxIcon, "utf8") !== FILES["totaldrop-icon.svg"]) {
  errors.push("packaging/linux/app.totaldrop.TotalDrop.svg differs from totaldrop-icon.svg");
}
const linuxSymbolic = join(root, "packaging", "linux", "app.totaldrop.TotalDrop-symbolic.svg");
if (!existsSync(linuxSymbolic) || !readFileSync(linuxSymbolic, "utf8").includes(`d="${MARK}"`)) {
  errors.push("packaging/linux/app.totaldrop.TotalDrop-symbolic.svg does not match the canonical Beam Drop mark");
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

async function renderBatchWithCdp(jobs, fontBaseUrl) {
  const chrome = findChrome();
  if (!chrome) throw new Error("neither Playwright nor Chrome/Chromium is installed");
  const userDataDir = mkdtempSync(join(tmpdir(), "td-brand-cdp-"));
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
    for (const job of jobs) {
      await send("Emulation.setDefaultBackgroundColorOverride", { color: job.transparent ? { r: 0, g: 0, b: 0, a: 0 } : { r: 15, g: 17, b: 22, a: 1 } });
      await send("Emulation.setDeviceMetricsOverride", { width: job.width, height: job.height, deviceScaleFactor: 1, mobile: false });
      const html = job.html.replace("__FONTS__", fontCss(fontBaseUrl));
      const pageUrl = `${fontBaseUrl}/render?id=${encodeURIComponent(job.key)}`;
      job.serve(html);
      await send("Page.navigate", { url: pageUrl });
      await send("Runtime.evaluate", { expression: "document.fonts ? document.fonts.ready : Promise.resolve()", awaitPromise: true });
      await new Promise((r) => setTimeout(r, 80));
      const shot = await send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: job.width, height: job.height, scale: 1 } });
      const buf = Buffer.from(shot.data, "base64");
      writeFileSync(job.path, buf);
      if (job.mirror) writeFileSync(job.mirror, buf);
    }
  } finally {
    if (ws) try { ws.close(); } catch { /* ignore */ }
    killChromeTree(proc);
    rmSync(userDataDir, { recursive: true, force: true });
  }
}

if (doPng) {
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
      const fontPath = join(fontsDir, fontName);
      try {
        if (statSync(fontPath).isFile()) {
          res.writeHead(200, { "Content-Type": "font/woff2" });
          res.end(readFileSync(fontPath));
          return;
        }
      } catch {
        // Fall through to 404.
      }
    }
    res.writeHead(404);
    res.end();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const fontBaseUrl = `http://127.0.0.1:${server.address().port}`;
  const jobs = [
    ...PNGS.map(([from, to, width]) => {
      const text = FILES[from];
      const [, , w, h] = /viewBox="([^"]+)"/.exec(text)[1].split(" ").map(Number);
      const height = Math.round((width * h) / w);
      return {
        key: to,
        path: join(out, to),
        width,
        height,
        transparent: true,
        html: `<!doctype html><style>html,body{margin:0;background:transparent}svg{display:block;width:${width}px;height:${height}px}</style>${text}`,
        serve: (hStr) => { currentHtml = hStr; },
      };
    }),
    ...SOCIAL_PNGS.map((s) => ({
      key: s.file,
      path: join(s.dest, s.file),
      mirror: s.mirror,
      width: s.width,
      height: s.height,
      transparent: false,
      html: s.html,
      serve: (hStr) => { currentHtml = hStr; },
    })),
  ];

  try {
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
        for (const job of jobs) {
          await page.setViewportSize({ width: job.width, height: job.height });
          currentHtml = job.html.replace("__FONTS__", fontCss(fontBaseUrl));
          await page.goto(`${fontBaseUrl}/render?id=${encodeURIComponent(job.key)}`, { waitUntil: "networkidle" });
          const buf = await page.screenshot({ omitBackground: job.transparent });
          writeFileSync(job.path, buf);
          if (job.mirror) writeFileSync(job.mirror, buf);
        }
      } finally {
        await browser.close();
      }
    } else {
      await renderBatchWithCdp(jobs, fontBaseUrl);
    }
  } finally {
    server.close();
  }
}

const sources = join(dirname(fileURLToPath(import.meta.url)), "png-sources.json");
const hash = (text) => createHash("sha256").update(text).digest("hex");
if (doPng) {
  const record = {
    ...Object.fromEntries(PNGS.map(([from, to]) => [to, hash(FILES[from])])),
    ...Object.fromEntries(SOCIAL_PNGS.map((s) => [s.file, hash(s.html)])),
  };
  writeFileSync(sources, JSON.stringify(record, null, 2) + "\n");
}
const recorded = existsSync(sources) ? JSON.parse(readFileSync(sources, "utf8")) : {};
for (const [from, png, width] of PNGS) {
  const path = join(out, png);
  if (!existsSync(path)) { errors.push(`${png} is missing: run node site/tools/brand-files.mjs --png`); continue; }
  if (recorded[png] !== hash(FILES[from])) { errors.push(`${png} was rendered from an older ${from}: run node site/tools/brand-files.mjs --png`); continue; }
  const head = readFileSync(path).subarray(0, 24);
  const [, , w, h] = /viewBox="([^"]+)"/.exec(FILES[from])[1].split(" ").map(Number);
  if (head.readUInt32BE(16) !== width || head.readUInt32BE(20) !== Math.round((width * h) / w)) errors.push(`${png} has the wrong size`);
}
for (const s of SOCIAL_PNGS) {
  const path = join(s.dest, s.file);
  if (!existsSync(path)) { errors.push(`${s.file} is missing: run node site/tools/brand-files.mjs --png`); continue; }
  if (recorded[s.file] !== hash(s.html)) { errors.push(`${s.file} is stale: run node site/tools/brand-files.mjs --png`); continue; }
  const buf = readFileSync(path);
  if (buf.readUInt32BE(16) !== s.width || buf.readUInt32BE(20) !== s.height) errors.push(`${s.file} has the wrong size`);
  if (s.mirror && (!existsSync(s.mirror) || !buf.equals(readFileSync(s.mirror)))) errors.push(`${s.mirror} differs from ${path}`);
}

if (errors.length) { console.error(errors.join("\n")); process.exit(1); }
console.log(`brand files ok: ${Object.keys(FILES).length} SVG, ${PNGS.length} brand PNG, ${SOCIAL_PNGS.length} social/press PNG`);

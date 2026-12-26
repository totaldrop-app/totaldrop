// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The team page (site/public/team/, #288, #883). Contributors are discovered
// from GitHub across the organization, sorted descending by public GitHub
// commit count with no hierarchy titles, while keeping any explicitly listed
// governance members in site/team/team.json (`overrides`). Optional display
// preferences (display-name casing override, translated one-line bio,
// discipline tags, Buy Me a Coffee page) live under `overrides`; contributors
// (and accounts such as web-flow) can be omitted via `exclude`:
//   node site/tools/team.mjs           check the page and the avatars match
//                                      the snapshot (CI, offline)
//   node site/tools/team.mjs --write   rewrite the page from the snapshot
//   node site/tools/team.mjs --fetch   take a fresh snapshot from GitHub's
//                                      public API, copy the avatars, and
//                                      rewrite the page
// The snapshot is site/team/github.json, refreshed daily via CI. Visitors'
// browsers talk only to totaldrop.app (static HTML, zero third-party calls).
// --fetch reads GITHUB_TOKEN if set (a higher rate limit), never prints it.
import { readFileSync, writeFileSync, existsSync, mkdirSync, readdirSync, unlinkSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createHash } from "node:crypto";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const CONFIG = join(root, "site", "team", "team.json");
const SNAPSHOT = join(root, "site", "team", "github.json");
const PAGE = join(root, "site", "public", "team", "index.html");
const AVATARS = join(root, "site", "public", "team", "avatars");
const I18N = join(root, "site", "public", "i18n");
const API = "https://api.github.com/";
const AVATAR_MAX = 256 * 1024;
const PAGES_MAX = 50; // 5,000 commits per path

const errors = [];
const fail = (msg) => { errors.push(msg); };

// --- Input rules --------------------------------------------------------

export const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9]|-(?=[A-Za-z0-9])){0,38}(?:\[bot\])?$/;
export const ORG = /^[A-Za-z0-9](?:[A-Za-z0-9]|-(?=[A-Za-z0-9])){0,38}$/;
// A Buy Me a Coffee page name: letters, digits, "_" and "-" (#486).
export const COFFEE = /^[A-Za-z0-9_-]{1,64}$/;
const HELPER_KINDS = ["ai", "bot"];
// Disciplines, in page order, with their English text (translations:
// site/public/i18n/<tag>.json, keys tm.a.<key> and tm.a.<key>.d).
const AREAS = {
  core: ["Core and cryptography", "The Rust library every app shares: the transfer protocol, encryption and the code that reads untrusted input, with its fuzz tests."],
  formal: ["Formal verification", "Tamarin models that check the security of the account design before it is built."],
  android: ["Android", "The Flutter app for phones and tablets, in Material 3 and in the system's colours."],
  // iOS and macOS have no code in the repository yet (#309): for now they
  // only tag people. They get a description, in all 35 languages, when
  // they become disciplines with paths.
  ios: ["iOS", ""],
  macos: ["macOS", ""],
  linux: ["Linux desktop", "The Qt 6 app for KDE, GNOME, Hyprland and Omarchy, and its deb, rpm and Arch packages."],
  cli: ["Command line", "The totaldrop command, for terminals and scripts."],
  site: ["Web site", "totaldrop.app in 35 languages, without trackers or third-party requests."],
  servers: ["Servers and infrastructure", "The rendezvous and relay servers on Cloudflare, and the automated builds, checks and deployments."],
  l10n: ["Translations", "Interface text in 35 languages and the rules for writing it."],
  docs: ["Documentation and security", "Decision records, protocol notes, the threat model and the security policy."],
};

// Strip what could change how text around it is shown: control
// characters, direction controls and isolates, line and paragraph
// separators. Then collapse spaces and cut to length.
export function clean(s, max) {
  if (typeof s !== "string") return "";
  const t = s.replace(/[\u0000-\u001f\u007f-\u009f\u061c\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff\u{e0000}-\u{e007f}]/gu, " ")
    .replace(/\s+/gu, " ").trim();
  const chars = Array.from(t);
  return chars.length > max ? chars.slice(0, max - 1).join("").trimEnd() + "\u2026" : t;
}

// A profile's website: https only, no user name or password, no port.
export function website(s) {
  const t = clean(s, 200);
  if (!t) return null;
  let u;
  try { u = new URL(/^[a-z][a-z0-9+.-]*:/i.test(t) ? t : "https://" + t); } catch (e) { return null; }
  if (u.protocol !== "https:" || u.username || u.password || u.port || !u.hostname.includes(".")) return null;
  return u.href;
}

export const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const shown = (href) => href.replace(/^https:\/\//, "").replace(/\/$/, "");

// True when team.json's bio for a person is set but not one clean line.
export const badBio = (b) => b !== undefined && (typeof b !== "string" || b === "" || b !== clean(b, 240));

// The language files in an i18n folder (<tag>.json), sorted.
const langFiles = (dir) => readdirSync(dir).filter((f) => /^[a-z]{2,3}(-[A-Za-z0-9]+)*\.json$/.test(f)).sort();

// Read and parse one language file; failures are recorded in errors.
function readLangFile(dir, f) {
  const shownAs = relative(root, join(dir, f));
  let text, v;
  try { text = readFileSync(join(dir, f), "utf8"); } catch (e) { fail(`${shownAs}: cannot be read (${e.code || e.message})`); return null; }
  try { v = JSON.parse(text); } catch { fail(`${shownAs}: not valid JSON`); return null; }
  if (v === null || typeof v !== "object" || Array.isArray(v)) { fail(`${shownAs}: not a JSON object`); return null; }
  return v;
}

// The language files of an i18n folder, read once, as { tag: messages }.
// A file that cannot be read, is not valid JSON or is not an object is
// left out and reported to the error list (see collectErrors).
export function readLangs(dir) {
  const langs = {};
  for (const f of langFiles(dir)) {
    const v = readLangFile(dir, f);
    if (v !== null) langs[f.slice(0, -5)] = v;
  }
  return langs;
}

const loadEn = (dir = I18N) => JSON.parse(readFileSync(join(dir, "en.json"), "utf8"));

// The languages (from readLangs) that lack a non-empty tm.bio.<login>: a
// bio is shown only once all 35 have it.
export function missingBio(langs, login) {
  return Object.keys(langs).filter((tag) => {
    const v = langs[tag][`tm.bio.${login}`];
    return typeof v !== "string" || v.trim() === "";
  });
}

// The bio line of a person's card: team.json's own line, translated, or
// else the GitHub bio as the person wrote it.
export function bioLine(p, pr) {
  if (p.bio !== undefined) return `<p class="bio" data-i18n="tm.bio.${esc(p.login)}">${esc(p.bio)}</p>`;
  return pr.bio ? `<p class="bio" dir="auto">${esc(pr.bio)}</p>` : "";
}

const loadConfig = () => validateConfig(JSON.parse(readFileSync(CONFIG, "utf8")));

// The errors team.json's rules find in a parsed config, for the tests.
export const configErrors = (c, i18n = I18N) => collectErrors(() => validateConfig(c, i18n));

// The errors reported while fn runs, taken out of the list, for the tests.
export function collectErrors(fn) {
  const before = errors.length;
  fn();
  return errors.splice(before);
}

// AI assistants and bots listed under "AI and automation". Their English
// descriptions live in site/public/i18n/en.json under `key`, so the HTML
// fallback and translations cannot drift apart.
const HELPERS = {
  claude: { kind: "ai", name: "Claude", key: "tm.ai.d" },
  antigravity: { kind: "ai", name: "Antigravity (Gemini)", key: "tm.ai.antigravity.d" },
  "dependabot[bot]": {
    kind: "bot",
    name: "Dependabot",
    key: "tm.bot.d",
    github: ["https://github.com/apps/dependabot", "dependabot"],
  },
};

function validateConfig(c, i18n = I18N) {
  if (!/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(c.repo)) fail(`team.json: bad repo ${c.repo}`);
  if (c.org !== undefined && !ORG.test(c.org)) fail(`team.json: bad org ${JSON.stringify(c.org)}`);
  if (c.people !== undefined) fail("team.json: static people list is gone, use overrides and helpers");

  const overrides = c.overrides || {};
  if (typeof overrides !== "object" || Array.isArray(overrides)) fail("team.json: overrides must be an object");
  const helpers = Array.isArray(c.helpers) ? c.helpers : [];
  if (!Array.isArray(c.helpers)) fail("team.json: helpers must be an array");

  const overrideEntries = typeof overrides === "object" && !Array.isArray(overrides) ? Object.entries(overrides) : [];
  const hasBio = overrideEntries.some(([, o]) => o && o.bio !== undefined);
  const hasHelper = helpers.length > 0;
  const langs = hasBio ? readLangs(i18n) : {};
  const en = hasBio ? (langs.en ?? null) : hasHelper ? readLangFile(i18n, "en.json") : null;
  if (hasBio && hasHelper && en === null && !existsSync(join(i18n, "en.json"))) {
    fail(`${relative(root, join(i18n, "en.json"))}: cannot be read (ENOENT)`);
  }

  const helperLogins = new Set();
  for (const h of helpers) {
    if (typeof h.login !== "string" || !LOGIN.test(h.login)) fail(`team.json: bad login ${JSON.stringify(h.login)}`);
    else if (helperLogins.has(h.login)) fail(`team.json: ${h.login} listed twice`);
    if (typeof h.login === "string") helperLogins.add(h.login);
    if (!HELPER_KINDS.includes(h.kind)) {
      fail(`team.json: ${h.login}: kind must be one of ${HELPER_KINDS.join(", ")}`);
    } else if (typeof h.login !== "string" || !(h.login in HELPERS) || HELPERS[h.login].kind !== h.kind) {
      fail(`team.json: ${h.login}: unknown ${h.kind}`);
    } else if (en && (typeof en[HELPERS[h.login].key] !== "string" || en[HELPERS[h.login].key].trim() === "")) {
      fail(`team.json: ${h.login}: ${HELPERS[h.login].key} is missing from en.json`);
    }
    if (h.bio !== undefined) fail(`team.json: ${h.login}: only people have a bio`);
    if (h.coffee !== undefined) fail(`team.json: ${h.login}: only people have a coffee page`);
    if (h.role !== undefined) fail(`team.json: ${h.login}: roles are not used`);
  }

  const excludeLogins = new Set();
  const helperLoginsLower = new Set([...helperLogins].map((l) => l.toLowerCase()));
  const overrideLoginsLower = new Set(overrideEntries.map(([l]) => l.toLowerCase()));
  if (c.exclude !== undefined && !Array.isArray(c.exclude)) {
    fail("team.json: exclude must be an array");
  } else {
    for (const login of c.exclude || []) {
      const key = typeof login === "string" ? login.toLowerCase() : "";
      if (typeof login !== "string" || !LOGIN.test(login)) {
        fail(`team.json: exclude: bad login ${JSON.stringify(login)}`);
      } else if (excludeLogins.has(key)) {
        fail(`team.json: exclude: ${login} listed twice`);
      } else if (helperLoginsLower.has(key)) {
        fail(`team.json: ${login} cannot be both excluded and a helper`);
      } else if (overrideLoginsLower.has(key)) {
        fail(`team.json: ${login} cannot be both excluded and an override`);
      }
      if (typeof login === "string") excludeLogins.add(key);
    }
  }

  for (const [login, o] of overrideEntries) {
    if (!LOGIN.test(login)) fail(`team.json: bad login ${JSON.stringify(login)}`);
    if (helperLogins.has(login)) fail(`team.json: ${login} cannot be both an override and a helper`);
    if (!o || typeof o !== "object" || Array.isArray(o)) { fail(`team.json: ${login}: override must be an object`); continue; }
    // Titles are intentionally omitted from the contributor list.
    if (o.role !== undefined) fail(`team.json: ${login}: roles are not used`);
    for (const a of o.areas || []) if (!(a in AREAS)) fail(`team.json: ${login}: unknown area ${a}`);
    if (o.name !== undefined && (typeof o.name !== "string" || o.name !== clean(o.name, 80) || o.name === "")) fail(`team.json: ${login}: bad name`);
    if (badBio(o.bio)) fail(`team.json: ${login}: bad bio`);
    else if (o.bio !== undefined) for (const tag of missingBio(langs, login)) fail(`team.json: ${login}: tm.bio.${login} is not translated in ${tag}.json`);
    if (o.coffee !== undefined && (typeof o.coffee !== "string" || !COFFEE.test(o.coffee))) fail(`team.json: ${login}: bad coffee page`);
    if (o.donate !== undefined) fail(`team.json: ${login}: "donate" is gone, use "coffee": <page>`);
  }

  for (const d of c.disciplines) {
    if (!(d.key in AREAS)) fail(`team.json: unknown discipline ${d.key}`);
    if (!Array.isArray(d.paths) || d.paths.length === 0) fail(`team.json: ${d.key} has no paths`);
    for (const p of d.paths) if (!existsSync(join(root, p))) fail(`team.json: ${d.key}: ${p} does not exist`);
  }
  const keys = c.disciplines.map((d) => d.key);
  if (keys.join() !== Object.keys(AREAS).filter((k) => keys.includes(k)).join()) fail("team.json: disciplines out of page order");
  return c;
}

// --- Fetch --------------------------------------------------------------

async function get(url, accept = "application/vnd.github+json") {
  const headers = { Accept: accept, "User-Agent": "totaldrop-team-page", "X-GitHub-Api-Version": "2022-11-28" };
  if (process.env.GITHUB_TOKEN && url.startsWith(API)) headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  for (let attempt = 0; ; attempt++) {
    let res;
    try {
      res = await fetch(url, { headers, redirect: "follow", signal: AbortSignal.timeout(15000) });
    } catch (e) {
      if (attempt < 3) { await new Promise((r) => setTimeout(r, 1000 * 2 ** attempt)); continue; }
      throw new Error(`${url}: ${e.message}`);
    }
    if (res.status >= 500 && attempt < 3) { await new Promise((r) => setTimeout(r, 1000 * 2 ** attempt)); continue; }
    if ((res.status === 403 || res.status === 429) && res.headers.get("x-ratelimit-remaining") === "0") {
      throw new Error(`${url}: GitHub's rate limit is used up (60 requests an hour without a token); set GITHUB_TOKEN, for example GITHUB_TOKEN=$(gh auth token)`);
    }
    if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
    return res;
  }
}
const api = async (path) => (await get(API + path)).json();

async function listOrgRepos(org) {
  const repos = [];
  for (let page = 1; page <= PAGES_MAX; page++) {
    const list = await api(`orgs/${encodeURIComponent(org)}/repos?type=public&per_page=100&page=${page}`);
    if (!Array.isArray(list) || list.length === 0) break;
    for (const r of list) {
      if (r && !r.archived && !r.fork && typeof r.full_name === "string" && /^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(r.full_name) && r.size > 0) repos.push(r.full_name);
    }
    if (list.length < 100) break;
  }
  return repos.sort();
}

const ownCount = (obj, key) => (obj && Object.hasOwn(obj, key) ? obj[key] : 0);

// Accumulate GitHub contributor counts into a null-prototype object so valid
// GitHub logins such as "constructor" or "toString" never read Object.prototype.
export function addContributorCounts(totals, list) {
  const out = Object.getPrototypeOf(totals) === null ? totals : Object.assign(Object.create(null), totals);
  for (const x of list || []) {
    if (!x || !Number.isSafeInteger(x.contributions) || x.contributions < 1) continue;
    if (x.type === "Anonymous") out[""] = (out[""] || 0) + x.contributions;
    else if (typeof x.login === "string" && LOGIN.test(x.login)) out[x.login] = (out[x.login] || 0) + x.contributions;
  }
  return out;
}

// Count commit authors per discipline in a null-prototype object.
export function countLogins(logins) {
  const counts = Object.create(null);
  for (const login of logins) counts[login] = (counts[login] || 0) + 1;
  return counts;
}

async function fetchSnapshot(c) {
  const totals = Object.create(null);
  const profiles = Object.create(null);
  const areas = Object.create(null);
  const snap = { fetched: new Date().toISOString().slice(0, 10), profiles, totals, areas };
  const helperLogins = new Set((c.helpers || []).map((h) => h.login));
  const excludeLogins = new Set(Array.isArray(c.exclude) ? c.exclude.map((l) => l.toLowerCase()) : []);
  const repos = c.org ? await listOrgRepos(c.org) : [c.repo];
  if (!repos.includes(c.repo)) repos.unshift(c.repo);

  for (const repoFull of repos) {
    for (let page = 1; page <= PAGES_MAX; page++) {
      // anon=1 counts commits without a linked account too, under "" (their
      // names and e-mail addresses are not kept). Empty repos return HTTP 204.
      let res;
      try {
        res = await get(`${API}repos/${repoFull}/contributors?anon=1&per_page=100&page=${page}`);
      } catch (e) {
        if (String(e.message).includes("HTTP 404") || String(e.message).includes("HTTP 409")) break;
        throw e;
      }
      if (res.status === 204) break;
      const list = await res.json();
      if (!Array.isArray(list) || list.length === 0) break;
      addContributorCounts(totals, list);
      if (list.length < 100) break;
      if (page === PAGES_MAX) throw new Error(`${repoFull}: more than ${PAGES_MAX * 100} contributors, raise PAGES_MAX`);
    }
  }

  for (const login of Object.keys(totals)) {
    if (login !== "" && excludeLogins.has(login.toLowerCase())) {
      totals[""] = (totals[""] || 0) + totals[login];
      delete totals[login];
    }
  }

  // Discover active human contributors (commits > 0) and keep explicitly
  // listed governance members in team.json overrides, excluding bots/helpers
  // and anyone listed in team.json exclude.
  const activeLogins = Object.entries(totals)
    .filter(([login, n]) => login !== "" && n > 0 && !login.endsWith("[bot]") && !helperLogins.has(login) && !excludeLogins.has(login.toLowerCase()))
    .sort(([, a], [, b]) => b - a)
    .map(([login]) => login);
  const candidateSet = new Set(activeLogins);
  for (const login of Object.keys(c.overrides || {})) {
    if (!helperLogins.has(login) && !excludeLogins.has(login.toLowerCase()) && !login.endsWith("[bot]")) candidateSet.add(login);
  }

  for (const login of candidateSet) {
    const u = await api(`users/${encodeURIComponent(login)}`);
    if (u.login.toLowerCase() !== login.toLowerCase() || !Number.isSafeInteger(u.id)) throw new Error(`users/${login}: unexpected answer`);
    if (u.type !== "User") continue;
    const res = await get(`https://avatars.githubusercontent.com/u/${u.id}?s=192&v=4`, "image/png,image/jpeg");
    const type = (res.headers.get("content-type") || "").split(";")[0].trim();
    const ext = { "image/png": "png", "image/jpeg": "jpg" }[type];
    if (!ext) throw new Error(`avatar of ${login}: unexpected type ${type}`);
    const bytes = Buffer.from(await res.arrayBuffer());
    if (bytes.length === 0 || bytes.length > AVATAR_MAX) throw new Error(`avatar of ${login}: ${bytes.length} bytes`);
    if (!magicOk(bytes, ext)) throw new Error(`avatar of ${login}: not a ${ext} file`);
    mkdirSync(AVATARS, { recursive: true });
    const file = `${login}.${ext}`;
    writeFileSync(join(AVATARS, file), bytes);
    profiles[login] = {
      name: clean(u.name, 80) || login,
      bio: clean(u.bio, 240),
      website: website(u.blog),
      avatar: file,
      sha256: createHash("sha256").update(bytes).digest("hex"),
    };
  }
  // Avatars of people no longer listed are removed.
  if (existsSync(AVATARS)) {
    for (const f of readdirSync(AVATARS)) {
      if (!Object.values(profiles).some((p) => p.avatar === f)) unlinkSync(join(AVATARS, f));
    }
  }

  for (const d of c.disciplines) {
    const commits = new Map();
    for (const path of d.paths) {
      for (let page = 1; page <= PAGES_MAX; page++) {
        const list = await api(`repos/${c.repo}/commits?path=${encodeURIComponent(path)}&per_page=100&page=${page}`);
        if (!Array.isArray(list) || list.length === 0) break;
        for (const x of list) {
          const raw = x.author && LOGIN.test(x.author.login) ? x.author.login : "";
          commits.set(x.sha, excludeLogins.has(raw.toLowerCase()) ? "" : raw);
        }
        if (list.length < 100) break;
        if (page === PAGES_MAX) throw new Error(`${path}: more than ${PAGES_MAX * 100} commits, raise PAGES_MAX`);
      }
    }
    areas[d.key] = sortKeys(countLogins(commits.values()));
  }
  snap.profiles = sortKeys(profiles);
  snap.totals = sortKeys(totals);
  return snap;
}

function magicOk(b, ext) {
  if (ext === "png") return b.length > 8 && b.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
  return b.length > 3 && b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff;
}
const sortKeys = (o) => {
  const out = Object.create(null);
  for (const [k, v] of Object.entries(o).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) out[k] = v;
  return out;
};

// --- Ranking & Validation -----------------------------------------------

// Active human contributors sorted descending by public commits (with
// alphabetical login tie-break), followed by any explicitly listed governance
// members in team.json overrides who have 0 commits so far.
export function rankedPeople(c, s) {
  const helperLogins = new Set((c.helpers || []).map((h) => h.login));
  const excludeLogins = new Set(Array.isArray(c.exclude) ? c.exclude.map((l) => l.toLowerCase()) : []);
  const overrides = c.overrides || {};
  return Object.entries(s.profiles || {})
    .filter(([login]) => {
      if (helperLogins.has(login) || excludeLogins.has(login.toLowerCase()) || login.endsWith("[bot]")) return false;
      return ownCount(s.totals, login) > 0 || Object.hasOwn(overrides, login);
    })
    .map(([login, pr]) => ({
      login,
      contributions: ownCount(s.totals, login),
      profile: pr,
      ...(Object.hasOwn(overrides, login) ? overrides[login] : {}),
    }))
    .sort((a, b) => b.contributions - a.contributions || (a.login < b.login ? -1 : a.login > b.login ? 1 : 0));
}

// Helpers sorted dynamically by commits descending (0-count helpers follow
// in config order).
export function rankedHelpers(c, s) {
  return [...(c.helpers || [])].sort((a, b) => {
    const diff = ownCount(s.totals, b.login) - ownCount(s.totals, a.login);
    return diff !== 0 ? diff : 0;
  });
}

export function checkSnapshot(c, s) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(s.fetched)) fail("github.json: bad date");
  const helperLogins = new Set((c.helpers || []).map((h) => h.login));
  const excludeLogins = new Set(Array.isArray(c.exclude) ? c.exclude.filter((l) => typeof l === "string").map((l) => l.toLowerCase()) : []);
  const overrides = c.overrides || {};
  for (const [login, pr] of Object.entries(s.profiles || {})) {
    if (!LOGIN.test(login)) { fail(`github.json: bad profile login ${login}`); continue; }
    if (helperLogins.has(login) || login.endsWith("[bot]")) { fail(`github.json: non-person profile ${login}`); continue; }
    if (excludeLogins.has(login.toLowerCase())) { fail(`github.json: excluded profile ${login}, run --fetch`); continue; }
    if (!(ownCount(s.totals, login) > 0) && !Object.hasOwn(overrides, login)) {
      fail(`github.json: profile ${login} has 0 contributions and is not in overrides, run --fetch`);
      continue;
    }
    if (pr.name !== clean(pr.name, 80) || pr.bio !== clean(pr.bio, 240)) fail(`github.json: ${login}: text not cleaned`);
    if (pr.website !== null && pr.website !== website(pr.website)) fail(`github.json: ${login}: bad website`);
    if (pr.avatar !== `${login}.png` && pr.avatar !== `${login}.jpg`) { fail(`github.json: ${login}: bad avatar name`); continue; }
    const f = join(AVATARS, pr.avatar);
    if (!existsSync(f)) { fail(`avatar missing: ${pr.avatar}`); continue; }
    const bytes = readFileSync(f);
    if (createHash("sha256").update(bytes).digest("hex") !== pr.sha256) fail(`avatar ${pr.avatar} differs from the snapshot`);
    if (bytes.length > AVATAR_MAX || !magicOk(bytes, pr.avatar.slice(-3))) fail(`avatar ${pr.avatar}: wrong size or type`);
  }
  for (const login of Object.keys(overrides)) {
    if (!Object.hasOwn(s.profiles || {}, login)) fail(`github.json: missing profile for override ${login}, run --fetch`);
  }
  if (existsSync(AVATARS)) {
    for (const f of readdirSync(AVATARS)) {
      if (!Object.values(s.profiles || {}).some((p) => p.avatar === f)) fail(`avatar not in the snapshot: ${f}`);
    }
  }
  for (const d of c.disciplines) if (!Object.hasOwn(s.areas || {}, d.key)) fail(`github.json: no figures for ${d.key}, run --fetch`);
  for (const k of Object.keys(s.areas || {})) if (!c.disciplines.some((d) => d.key === k)) fail(`github.json: ${k} is not in team.json, run --fetch`);
  for (const [login, n] of Object.entries(s.totals || {})) if ((login !== "" && !LOGIN.test(login)) || !Number.isSafeInteger(n) || n < 1) fail(`github.json: totals: bad entry ${login}`);
  for (const [k, counts] of Object.entries(s.areas || {})) {
    if (!Object.hasOwn(AREAS, k)) fail(`github.json: unknown area ${k}`);
    for (const [login, n] of Object.entries(counts)) if ((login !== "" && !LOGIN.test(login)) || !Number.isSafeInteger(n) || n < 1) fail(`github.json: ${k}: bad entry ${login}`);
  }
}

// --- Render -------------------------------------------------------------

// Icons for the card's links. The GitHub mark is GitHub's octicon
// "mark-github" (MIT); the globe and the cup are drawn for this page. All
// three are decorative: the link's name is the visually hidden text beside
// them.
const ICON_GITHUB = `<svg class="icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false"><path fill="currentColor" d="M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.13.01-2.2 0-.75-.25-1.23-.54-1.48 1.78-.2 3.65-.88 3.65-3.95 0-.88-.31-1.59-.82-2.15.08-.2.36-1.02-.08-2.12 0 0-.67-.22-2.2.82-.64-.18-1.32-.27-2-.27-.68 0-1.36.09-2 .27-1.53-1.03-2.2-.82-2.2-.82-.44 1.1-.16 1.92-.08 2.12-.51.56-.82 1.28-.82 2.15 0 3.06 1.86 3.75 3.64 3.95-.23.2-.44.55-.51 1.07-.46.21-1.61.55-2.33-.66-.15-.24-.6-.83-1.23-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.13.16.45.68 1.31 2.69.94 0 .67.01 1.3.01 1.49 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.42 3.58-8 8-8Z"/></svg>`;
const ICON_WEB = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c2.5 2.6 3.75 5.6 3.75 9S14.5 18.4 12 21M12 3C9.5 5.6 8.25 8.6 8.25 12S9.5 18.4 12 21"/></svg>`;

// A cup with a handle and steam, drawn for this page in the globe's stroke.
const ICON_COFFEE = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3 9h14v4.5a6.5 6.5 0 0 1-6.5 6.5h-1A6.5 6.5 0 0 1 3 13.5V9Z"/><path d="M17 10.5h1.25a3 3 0 0 1 0 6H16.6"/><path d="M7.5 2.5c-1 1.1-1 2.4 0 3.5M12.5 2.5c-1 1.1-1 2.4 0 3.5"/></svg>`;

// The round links at the foot of a person's card: GitHub, then the
// profile's web site, then the coffee button when team.json names a page.
// Kept exported for backwards compatibility; personCard splits GitHub into a
// labeled button and renders secondaryCardLinks beside it so GitHub's URL is
// never duplicated inside the card footer.
export function cardLinks(p, pr) {
  const links = [githubLink(`https://github.com/${p.login}`, p.login)];
  if (pr.website) links.push(webLink(pr.website));
  if (p.coffee) links.push(coffeeLink(p.coffee));
  return links;
}

// Secondary round icon links beside the labeled GitHub button (website + coffee).
export function secondaryCardLinks(p, pr) {
  const links = [];
  if (pr.website) links.push(webLink(pr.website));
  if (p.coffee) links.push(coffeeLink(p.coffee));
  return links;
}

// Named like the GitHub link: the service, then the page, neither translated.
export const coffeeLink = (page) => `<li><a class="icon-link" href="https://buymeacoffee.com/${esc(page)}" rel="nofollow">${ICON_COFFEE}<span class="visually-hidden" lang="en">Buy Me a Coffee: <bdi>${esc(page)}</bdi></span></a></li>`;
const githubLink = (href, shownAs) => `<li><a class="icon-link" href="${esc(href)}">${ICON_GITHUB}<span class="visually-hidden">GitHub: <bdi>${esc(shownAs)}</bdi></span></a></li>`;
const githubCardBtn = (href, shownAs) => `<a class="btn-card-gh" href="${esc(href)}">${ICON_GITHUB}<span>GitHub</span><span class="visually-hidden">: <bdi>${esc(shownAs)}</bdi></span></a>`;
const webLink = (href) => `<li><a class="icon-link" href="${esc(href)}" rel="nofollow ugc">${ICON_WEB}<span class="visually-hidden"><span data-i18n="tm.web">Web site</span>: <bdi>${esc(shown(href))}</bdi></span></a></li>`;

// Display identity inside a contributor card header: real name (preferring
// team.json's casing override over GitHub's profile name) plus the @handle
// when the name differs case-insensitively from the login, otherwise @handle.
export function displayIdentity(p, pr = {}) {
  const name = clean(p.name || pr.name, 80);
  if (name && name.toLowerCase() !== p.login.toLowerCase()) {
    return [
      `<hgroup class="person-id">`,
      `                <h3><bdi>${esc(name)}</bdi></h3>`,
      `                <p class="person-handle"><bdi dir="ltr">@${esc(p.login)}</bdi></p>`,
      `              </hgroup>`,
    ].join("\n");
  }
  return `<div class="person-id"><h3><bdi dir="ltr">@${esc(p.login)}</bdi></h3></div>`;
}

// Curated discipline tags from team.json first, then auto-filled up to 3
// unique chips from the contributor's highest-commit disciplines in github.json.
export function cardAreas(c, s, p) {
  const chosen = [];
  const seen = new Set();
  for (const a of p.areas || []) {
    if (Object.hasOwn(AREAS, a) && !seen.has(a)) {
      chosen.push(a);
      seen.add(a);
      if (chosen.length === 3) return chosen;
    }
  }
  const order = Object.keys(AREAS);
  const auto = Object.entries(s.areas || {})
    .filter(([k, counts]) => Object.hasOwn(AREAS, k) && !seen.has(k) && ownCount(counts, p.login) > 0)
    .sort(([ka, ca], [kb, cb]) => ownCount(cb, p.login) - ownCount(ca, p.login) || order.indexOf(ka) - order.indexOf(kb));
  for (const [k] of auto) {
    chosen.push(k);
    if (chosen.length === 3) break;
  }
  return chosen;
}

// Number of tracked disciplines where the contributor has at least one commit.
export function activeAreaCount(s, login) {
  return Object.entries(s.areas || {}).filter(([k, counts]) => Object.hasOwn(AREAS, k) && ownCount(counts, login) > 0).length;
}

// The colour of a login in the share bars and their legends, by dynamic
// contribution rank rather than a static title: top human contributor in
// Cobalt accent (s-rank-1), other human contributors in soft Cobalt
// (s-contributor), AI in primary ink (s-ai), bots (s-bot), and anonymous
// or unlisted accounts (s-other).
export function series(c, s, login) {
  const h = (c.helpers || []).find((x) => x.login === login);
  if (h) return `s-${h.kind}`;
  if (login.endsWith("[bot]")) return "s-bot";
  const people = rankedPeople(c, s);
  const idx = people.findIndex((p) => p.login === login);
  if (idx === 0 && people[0].contributions > 0) return "s-rank-1";
  if (idx >= 0) return "s-contributor";
  return "s-other";
}

// How a GitHub login is named on the page.
function who(c, s, login) {
  const h = (c.helpers || []).find((x) => x.login === login);
  if (login === "") return `<span data-i18n="tm.others">Others not listed above</span>`;
  if (h) return esc(h.name || HELPERS[login].name);
  if (s.profiles && Object.hasOwn(s.profiles, login)) return `<bdi dir="ltr">@${esc(login)}</bdi>`;
  const bot = /^(.+)\[bot\]$/.exec(login);
  const href = bot ? `https://github.com/apps/${bot[1]}` : `https://github.com/${login}`;
  return `<a href="${esc(href)}"><bdi dir="ltr">${bot ? esc(login) : `@${esc(login)}`}</bdi></a>`;
}

const stat = (n) => (n ? `<dl class="stat"><dt data-i18n="tm.col.changes">Changes</dt><dd>${esc(String(n))}</dd></dl>` : "");

export function personCard(c, s, p, rank = 1, humanTotal = p.contributions) {
  const pr = p.profile || s.profiles[p.login];
  const n = p.contributions || 0;
  const active = n > 0;
  const pct = active && humanTotal > 0 ? Math.max(1, Math.round((n / humanTotal) * 100)) : 0;
  const width = active && humanTotal > 0 ? +((n / humanTotal) * 100).toFixed(2) : 0;
  const barClass = rank === 1 ? "s-rank-1" : "s-contributor";
  const areas = cardAreas(c, s, p).map((a) => `<li data-i18n="tm.a.${a}">${esc(AREAS[a][0])}</li>`).join("");
  const bio = bioLine(p, pr);
  const areaCount = active ? activeAreaCount(s, p.login) : 0;
  const secondary = secondaryCardLinks(p, pr);
  const lines = [
    `        <li class="person-slot" data-login="${esc(p.login)}" data-contributions="${esc(String(n))}">`,
    `          <article class="person${active && rank === 1 ? " is-top" : ""}">`,
    `            <header class="person-head">`,
    `              <img class="avatar" src="/team/avatars/${esc(pr.avatar)}" alt="" width="64" height="64" decoding="async">`,
    `              ${displayIdentity(p, pr)}`,
  ];
  if (active) lines.push(`              <span class="rank-badge">#${rank}</span>`);
  lines.push(`            </header>`);
  if (bio || areas) {
    lines.push(`            <div class="person-context">`);
    if (bio) lines.push(`              ${bio}`);
    if (areas) lines.push(`              <ul class="tags">${areas}</ul>`);
    lines.push(`            </div>`);
  }
  if (active) {
    lines.push(
      `            <div class="stats-band">`,
      `              <dl class="stats-cols">`,
      `                <div><dt data-i18n="tm.col.changes">Changes</dt><dd>${esc(String(n))}</dd></div>`,
      `                <div><dt data-i18n="tm.card.share">Share</dt><dd>${pct}%</dd></div>`,
      `                <div><dt data-i18n="tm.card.areas">Areas</dt><dd>${areaCount}</dd></div>`,
      `              </dl>`,
      `              <svg class="contrib-bar" viewBox="0 0 100 6" preserveAspectRatio="none" aria-hidden="true" focusable="false"><rect class="${barClass}" x="0" width="${width}" height="6"/></svg>`,
      `            </div>`,
    );
  }
  lines.push(
    `            <footer class="person-foot">`,
    `              ${githubCardBtn(`https://github.com/${p.login}`, p.login)}`,
  );
  if (secondary.length) lines.push(`              <ul class="links">${secondary.join("")}</ul>`);
  lines.push(
    `            </footer>`,
    `          </article>`,
    `        </li>`,
  );
  return lines.join("\n");
}

export function helperCard(c, s, p, en = loadEn()) {
  const h = HELPERS[p.login];
  const text = en[h.key];
  if (typeof text !== "string" || text.trim() === "") throw new Error(`${p.login}: ${h.key} is missing from en.json`);
  const st = stat(ownCount(s.totals, p.login));
  const ai = p.kind === "ai";
  const lines = [
    `        <li class="helper" data-login="${esc(p.login)}">`,
    `          <header class="person-head">`,
    `            <span class="avatar avatar-sign" aria-hidden="true">${ai ? "AI" : "BOT"}</span>`,
    `            <h3>${esc(p.name || h.name)}</h3>`,
    `          </header>`,
    `          <p data-i18n="${h.key}">${esc(text)}</p>`,
  ];
  if (st || h.github) {
    lines.push(`          <footer class="person-foot">`);
    if (st) lines.push(`            ${st}`);
    if (h.github) lines.push(`            ${githubCardBtn(h.github[0], h.github[1])}`);
    lines.push(`          </footer>`);
  }
  lines.push(`        </li>`);
  return lines.join("\n");
}

function areaCard(c, s, d) {
  const counts = Object.entries(s.areas[d.key] || {}).sort(
    ([a, x], [b, y]) => (a === "") - (b === "") || y - x || (a < b ? -1 : a > b ? 1 : 0),
  );
  const total = counts.reduce((t, [, n]) => t + n, 0);
  const lines = [
    `        <li class="area" id="${d.key}">`,
    `          <div class="area-head">`,
    `            <h3 id="${d.key}-title" data-i18n="tm.a.${d.key}">${esc(AREAS[d.key][0])}</h3>`,
  ];
  if (total) lines.push(`            ${stat(total)}`);
  lines.push(`          </div>`, `          <p data-i18n="tm.a.${d.key}.d">${esc(AREAS[d.key][1])}</p>`);
  if (total) {
    // The bar repeats the table below it for the eye; the table is what is
    // read out. Widths are SVG attributes, as the CSP allows no inline style.
    let x = 0;
    const rects = counts.map(([login, n]) => {
      const w = (n / total) * 100;
      const r = `<rect class="${series(c, s, login)}" x="${+x.toFixed(2)}" width="${+w.toFixed(2)}" height="8"/>`;
      x += w;
      return r;
    }).join("");
    lines.push(
      `          <svg class="share" viewBox="0 0 100 8" preserveAspectRatio="none" aria-hidden="true" focusable="false">${rects}</svg>`,
      `          <table class="area-table" aria-labelledby="${d.key}-title">`,
      `            <thead><tr><th scope="col"><span class="visually-hidden" data-i18n="tm.col.who">Who</span></th><th scope="col"><span class="visually-hidden" data-i18n="tm.col.changes">Changes</span></th></tr></thead>`,
      `            <tbody>`,
      ...counts.map(([login, n]) => `              <tr class="${series(c, s, login)}"><th scope="row">${who(c, s, login)}</th><td>${esc(String(n))}</td></tr>`),
      `            </tbody>`,
      `          </table>`,
    );
  }
  lines.push(`        </li>`);
  return lines.join("\n");
}

function stats(c, s) {
  const langs = langFiles(I18N).length;
  const changes = Object.values(s.totals).reduce((t, n) => t + n, 0);
  const people = rankedPeople(c, s);
  const item = (n, key, en, statAttr = "") => `        <div><dt data-i18n="${key}">${en}</dt><dd${statAttr}>${esc(String(n))}</dd></div>`;
  return [
    `      <dl class="tm-stats">`,
    item(changes, "tm.col.changes", "Changes", ' data-tm-stat="changes"'),
    item(people.length, "tm.s.people", "People", ' data-tm-stat="people"'),
    item(c.disciplines.length, "tm.s.areas", "Disciplines"),
    item(langs, "tm.s.langs", "Languages"),
    `      </dl>`,
  ].join("\n");
}

export function render(c, s, html, en = loadEn()) {
  const people = rankedPeople(c, s);
  const humanTotal = people.reduce((t, p) => t + p.contributions, 0);
  const helpers = rankedHelpers(c, s);
  const regions = {
    stats: stats(c, s),
    people: `      <ol class="people" role="list">\n${people.map((p, i) => personCard(c, s, p, i + 1, humanTotal)).join("\n")}\n      </ol>`,
    helpers: `      <ul class="helpers">\n${helpers.map((p) => helperCard(c, s, p, en)).join("\n")}\n      </ul>`,
    areas: `      <ul class="areas">\n${c.disciplines.map((d) => areaCard(c, s, d)).join("\n")}\n      </ul>`,
    date: `<time data-tm-updated datetime="${s.fetched}">${s.fetched}</time>`,
  };
  let out = html;
  for (const [name, body] of Object.entries(regions)) {
    const re = new RegExp(`(<!-- team:${name} -->)[\\s\\S]*?(<!-- /team:${name} -->)`);
    if (!re.test(out)) { fail(`team/index.html: markers for ${name} missing`); continue; }
    const inline = name === "date";
    out = out.replace(re, (_, a, b) => (inline ? `${a}${body}${b}` : `${a}\n${body}\n      ${b}`));
  }
  return out;
}

// --- Main ---------------------------------------------------------------

async function main() {
  const args = process.argv.slice(2);
  const config = loadConfig();
  let snapshot;
  if (args.includes("--fetch") && errors.length === 0) {
    snapshot = await fetchSnapshot(config);
    if (existsSync(SNAPSHOT)) {
      const prev = JSON.parse(readFileSync(SNAPSHOT, "utf8"));
      if (
        prev &&
        typeof prev.fetched === "string" &&
        JSON.stringify({ profiles: prev.profiles, totals: prev.totals, areas: prev.areas }) ===
          JSON.stringify({ profiles: snapshot.profiles, totals: snapshot.totals, areas: snapshot.areas })
      ) {
        snapshot.fetched = prev.fetched;
      }
    }
    writeFileSync(SNAPSHOT, JSON.stringify(snapshot, null, 2) + "\n");
  } else {
    snapshot = JSON.parse(readFileSync(SNAPSHOT, "utf8"));
  }
  checkSnapshot(config, snapshot);
  const html = readFileSync(PAGE, "utf8");
  const want = errors.length ? html : render(config, snapshot, html);
  if (errors.length === 0) {
    if (args.includes("--write") || args.includes("--fetch")) {
      if (want !== html) writeFileSync(PAGE, want);
    } else if (want !== html) {
      fail("team/index.html is not up to date with site/team/github.json: run node site/tools/team.mjs --write");
    }
  }
  if (errors.length) {
    for (const e of errors) console.error("error: " + e);
    process.exit(1);
  }
  const activeCount = rankedPeople(config, snapshot).length;
  console.log(`team page: ${activeCount} active contributors, ${config.disciplines.length} disciplines, data from ${snapshot.fetched}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main();

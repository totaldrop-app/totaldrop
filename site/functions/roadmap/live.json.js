// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Same-origin live roadmap snapshot endpoint: GET /roadmap/live.json (#884).
// Reads the strictly whitelisted JSON snapshot pushed by totaldrop-app/.github
// into Cloudflare KV (binding: ROADMAP_KV, key: live_v1). When ROADMAP_KV is
// unbound, empty, or malformed, falls back transparently to the static
// /roadmap/snapshot.json committed in the site bundle.
//
// Visitors talk exclusively to totaldrop.app (zero third-party requests,
// strict connect-src 'self', zero cookies).

const LIVE_KEY = "live_v1";
const ISO_UTC_RE = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})Z$/;
const SEMVER_RE = /^\d+\.\d+\.\d+(?:-[a-z0-9]+(?:\.[a-z0-9]+)*)?$/;

const BASE_HEADERS = {
  "Content-Type": "application/json; charset=utf-8",
  "Cache-Control": "public, max-age=60, stale-while-revalidate=300",
  "Content-Security-Policy": "default-src 'none'",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "Cross-Origin-Resource-Policy": "same-origin",
  "X-Robots-Tag": "noindex",
};

function isPlainObject(val) {
  return Boolean(val) && typeof val === "object" && !Array.isArray(val);
}

function isNonNegInt(val) {
  return typeof val === "number" && Number.isInteger(val) && val >= 0 && val <= 1_000_000;
}

function isValidIsoUtc(val) {
  if (typeof val !== "string") return false;
  const m = ISO_UTC_RE.exec(val);
  if (!m) return false;
  const [, yStr, moStr, dStr, hStr, miStr, sStr] = m;
  const y = Number(yStr);
  const mo = Number(moStr);
  const d = Number(dStr);
  const h = Number(hStr);
  const mi = Number(miStr);
  const s = Number(sStr);
  if (mo < 1 || mo > 12 || d < 1 || d > 31 || h > 23 || mi > 59 || s > 59) return false;
  const dt = new Date(Date.UTC(y, mo - 1, d, h, mi, s));
  return (
    dt.getUTCFullYear() === y
    && dt.getUTCMonth() === mo - 1
    && dt.getUTCDate() === d
    && dt.getUTCHours() === h
    && dt.getUTCMinutes() === mi
    && dt.getUTCSeconds() === s
  );
}

const ALLOWED_ITEM_STATES = new Set([
  "done",
  "in_review",
  "in_progress",
  "planned",
  "not_planned",
]);
const ALLOWED_PLATFORM_STATES = new Set([
  "prod",
  "beta",
  "closed_beta",
  "in_review",
  "in_progress",
  "split",
  "planned",
  "hold",
]);
const ALLOWED_ISSUE_STATES = new Set(["open", "closed"]);
const ALLOWED_PR_STATES = new Set(["ready", "draft", "merged"]);
const ALLOWED_PR_REVIEWS = new Set(["approved", "changes_requested", "review_required", "none"]);
const ITEM_ID_RE = /^[a-z0-9.]{1,32}$/;
const PLATFORM_ID_RE = /^[a-z0-9-]{1,32}$/;
const REPO_NAME_RE = /^(?:\.github|[a-z0-9][a-z0-9._-]{0,63})$/;

function isPosInt(val) {
  return typeof val === "number" && Number.isInteger(val) && val > 0 && val <= 1_000_000;
}

function sanitizeLivePayload(raw) {
  if (typeof raw !== "string" || raw.length === 0 || raw.length > 262144) return null;
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!isPlainObject(parsed) || parsed.schema !== 1 || !isValidIsoUtc(parsed.generated_at)) {
    return null;
  }
  if (!isPlainObject(parsed.versions)) return null;
  const versions = {};
  for (const k of ["core", "android", "linux", "server"]) {
    if (typeof parsed.versions[k] !== "string" || !SEMVER_RE.test(parsed.versions[k])) {
      return null;
    }
    versions[k] = parsed.versions[k];
  }
  if (parsed.versions.android_build !== undefined) {
    if (!isPosInt(parsed.versions.android_build)) return null;
    versions.android_build = parsed.versions.android_build;
  }

  if (!isPlainObject(parsed.kanban)) return null;
  const kanban = {};
  for (const k of ["total", "done", "in_review", "in_progress", "backlog"]) {
    if (!isNonNegInt(parsed.kanban[k])) return null;
    kanban[k] = parsed.kanban[k];
  }
  if (kanban.done + kanban.in_review + kanban.in_progress + kanban.backlog !== kanban.total) {
    return null;
  }

  if (
    !isPlainObject(parsed.org_prs)
    || !isNonNegInt(parsed.org_prs.ready)
    || !isNonNegInt(parsed.org_prs.draft)
  ) {
    return null;
  }
  const org_prs = {
    ready: parsed.org_prs.ready,
    draft: parsed.org_prs.draft,
  };

  if (!isPlainObject(parsed.milestones)) return null;
  const milestones = {};
  for (const [num, ms] of Object.entries(parsed.milestones)) {
    if (
      !/^\d{1,6}$/.test(num)
      || !isPlainObject(ms)
      || !isNonNegInt(ms.open)
      || !isNonNegInt(ms.closed)
      || !isNonNegInt(ms.pct)
      || ms.pct > 100
    ) {
      return null;
    }
    const msTotal = ms.open + ms.closed;
    const expectedPct = msTotal > 0 ? Math.round((ms.closed / msTotal) * 100) : 0;
    if (ms.pct !== expectedPct) return null;
    milestones[num] = { open: ms.open, closed: ms.closed, pct: ms.pct };
  }
  if (Object.keys(milestones).length === 0) return null;

  if (!isPlainObject(parsed.items) || !Array.isArray(parsed.platforms)) return null;
  if (Object.keys(parsed.items).length === 0 || parsed.platforms.length === 0) return null;
  const items = {};
  for (const [id, item] of Object.entries(parsed.items)) {
    if (!ITEM_ID_RE.test(id) || !isPlainObject(item) || !ALLOWED_ITEM_STATES.has(item.status)) {
      return null;
    }
    if (!Array.isArray(item.issues) || !Array.isArray(item.prs)) return null;
    const issues = [];
    for (const iss of item.issues) {
      if (
        !isPlainObject(iss)
        || typeof iss.repo !== "string"
        || !REPO_NAME_RE.test(iss.repo)
        || !isPosInt(iss.n)
        || !ALLOWED_ISSUE_STATES.has(iss.state)
      ) {
        return null;
      }
      issues.push({ repo: iss.repo, n: iss.n, state: iss.state });
    }
    const prs = [];
    for (const pr of item.prs) {
      if (
        !isPlainObject(pr)
        || typeof pr.repo !== "string"
        || !REPO_NAME_RE.test(pr.repo)
        || !isPosInt(pr.n)
        || !ALLOWED_PR_STATES.has(pr.state)
      ) {
        return null;
      }
      const cleanPr = { repo: pr.repo, n: pr.n, state: pr.state };
      if (pr.review !== undefined) {
        if (!ALLOWED_PR_REVIEWS.has(pr.review)) return null;
        cleanPr.review = pr.review;
      }
      prs.push(cleanPr);
    }
    items[id] = { status: item.status, issues, prs };
  }

  const platforms = [];
  const seenPlatforms = new Set();
  for (const p of parsed.platforms) {
    if (
      !isPlainObject(p)
      || typeof p.id !== "string"
      || !PLATFORM_ID_RE.test(p.id)
      || seenPlatforms.has(p.id)
      || typeof p.repo !== "string"
      || !REPO_NAME_RE.test(p.repo)
      || !ALLOWED_PLATFORM_STATES.has(p.status)
      || !(p.release === null || (typeof p.release === "string" && SEMVER_RE.test(p.release)))
      || !isNonNegInt(p.open_prs)
      || !isNonNegInt(p.open_issues)
    ) {
      return null;
    }
    seenPlatforms.add(p.id);
    platforms.push({
      id: p.id,
      repo: p.repo,
      status: p.status,
      release: p.release,
      open_prs: p.open_prs,
      open_issues: p.open_issues,
    });
  }

  return {
    schema: 1,
    generated_at: parsed.generated_at,
    versions,
    kanban,
    org_prs,
    milestones,
    items,
    platforms,
  };
}

function coversStaticRecords(kv, base) {
  for (const msKey of Object.keys(base.milestones)) {
    if (!Object.prototype.hasOwnProperty.call(kv.milestones, msKey)) return false;
  }
  for (const itemId of Object.keys(base.items)) {
    if (!Object.prototype.hasOwnProperty.call(kv.items, itemId)) return false;
  }
  const kvPlatIds = new Set(kv.platforms.map((p) => p.id));
  for (const plat of base.platforms) {
    if (!kvPlatIds.has(plat.id)) return false;
  }
  return true;
}

export async function onRequest({ request, env }) {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response(null, {
      status: 405,
      headers: {
        ...BASE_HEADERS,
        Allow: "GET, HEAD",
        "Cache-Control": "no-store",
      },
    });
  }

  let kvPayload = null;
  if (env && env.ROADMAP_KV && typeof env.ROADMAP_KV.get === "function") {
    try {
      const kvText = await env.ROADMAP_KV.get(LIVE_KEY, "text");
      kvPayload = sanitizeLivePayload(kvText);
    } catch {
      // Fall back silently to static snapshot.json below.
    }
  }

  let staticPayload = null;
  if (env && env.ASSETS && typeof env.ASSETS.fetch === "function") {
    try {
      const fallbackUrl = new URL("/roadmap/snapshot.json", request.url);
      const assetRes = await env.ASSETS.fetch(new Request(fallbackUrl, { method: "GET" }));
      if (assetRes.ok) {
        const assetText = await assetRes.text();
        staticPayload = sanitizeLivePayload(assetText);
      }
    } catch {
      // Handled by kvPayload or structured 503 below.
    }
  }

  let chosen = null;
  let source = "static";
  if (kvPayload && staticPayload) {
    if (
      Date.parse(kvPayload.generated_at) >= Date.parse(staticPayload.generated_at)
      && coversStaticRecords(kvPayload, staticPayload)
    ) {
      chosen = kvPayload;
      source = "kv";
    } else {
      chosen = staticPayload;
      source = "static";
    }
  } else if (kvPayload) {
    chosen = kvPayload;
    source = "kv";
  } else if (staticPayload) {
    chosen = staticPayload;
    source = "static";
  }

  if (chosen === null) {
    return new Response('{"error":"unavailable"}', {
      status: 503,
      headers: { ...BASE_HEADERS, "Cache-Control": "no-store" },
    });
  }

  const body = JSON.stringify(chosen);
  return new Response(request.method === "HEAD" ? null : body, {
    status: 200,
    headers: {
      ...BASE_HEADERS,
      "X-TotalDrop-Roadmap-Source": source,
    },
  });
}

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

function isValidLivePayload(raw) {
  if (typeof raw !== "string" || raw.length === 0 || raw.length > 262144) return false;
  try {
    const parsed = JSON.parse(raw);
    if (!isPlainObject(parsed) || parsed.schema !== 1 || !isValidIsoUtc(parsed.generated_at)) {
      return false;
    }
    if (!isPlainObject(parsed.versions)) return false;
    for (const k of ["core", "android", "linux", "server"]) {
      if (typeof parsed.versions[k] !== "string" || !SEMVER_RE.test(parsed.versions[k])) {
        return false;
      }
    }
    if (!isPlainObject(parsed.kanban)) return false;
    for (const k of ["total", "done", "in_review", "in_progress", "backlog"]) {
      if (!isNonNegInt(parsed.kanban[k])) return false;
    }
    if (parsed.kanban.done > parsed.kanban.total) return false;
    if (
      !isPlainObject(parsed.org_prs)
      || !isNonNegInt(parsed.org_prs.ready)
      || !isNonNegInt(parsed.org_prs.draft)
    ) {
      return false;
    }
    if (!isPlainObject(parsed.milestones)) return false;
    for (const [num, ms] of Object.entries(parsed.milestones)) {
      if (
        !/^\d+$/.test(num)
        || !isPlainObject(ms)
        || !isNonNegInt(ms.open)
        || !isNonNegInt(ms.closed)
        || !isNonNegInt(ms.pct)
        || ms.pct > 100
      ) {
        return false;
      }
    }
    if (!isPlainObject(parsed.items) || !Array.isArray(parsed.platforms)) return false;
    return true;
  } catch {
    return false;
  }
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

  let body = null;
  let source = "static";
  if (env && env.ROADMAP_KV && typeof env.ROADMAP_KV.get === "function") {
    try {
      const kvText = await env.ROADMAP_KV.get(LIVE_KEY, "text");
      if (isValidLivePayload(kvText)) {
        body = kvText;
        source = "kv";
      }
    } catch {
      // Fall back silently to static snapshot.json below.
    }
  }

  if (body === null && env && env.ASSETS && typeof env.ASSETS.fetch === "function") {
    const fallbackUrl = new URL("/roadmap/snapshot.json", request.url);
    const assetRes = await env.ASSETS.fetch(new Request(fallbackUrl, { method: "GET" }));
    if (assetRes.ok) {
      const assetText = await assetRes.text();
      if (isValidLivePayload(assetText)) body = assetText;
    }
  }

  if (body === null) {
    return new Response('{"error":"unavailable"}', {
      status: 503,
      headers: { ...BASE_HEADERS, "Cache-Control": "no-store" },
    });
  }

  return new Response(request.method === "HEAD" ? null : body, {
    status: 200,
    headers: {
      ...BASE_HEADERS,
      "X-TotalDrop-Roadmap-Source": source,
    },
  });
}

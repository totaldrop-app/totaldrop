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
const ISO_UTC_RE = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/;

const BASE_HEADERS = {
  "Content-Type": "application/json; charset=utf-8",
  "Cache-Control": "public, max-age=60, stale-while-revalidate=300",
  "Content-Security-Policy": "default-src 'none'",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "Cross-Origin-Resource-Policy": "same-origin",
  "X-Robots-Tag": "noindex",
};

function isValidLivePayload(raw) {
  if (typeof raw !== "string" || raw.length === 0 || raw.length > 262144) return false;
  try {
    const parsed = JSON.parse(raw);
    return Boolean(
      parsed
      && typeof parsed === "object"
      && !Array.isArray(parsed)
      && parsed.schema === 1
      && typeof parsed.generated_at === "string"
      && ISO_UTC_RE.test(parsed.generated_at)
      && parsed.kanban
      && typeof parsed.kanban === "object"
      && parsed.milestones
      && typeof parsed.milestones === "object",
    );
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

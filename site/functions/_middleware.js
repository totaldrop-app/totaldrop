// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// One Pages project serves three host names:
//   totaldrop.app           the site
//   www.totaldrop.app       redirects to totaldrop.app, path kept
//   download.totaldrop.app  its root is the download page; shared assets stay where they are
// The download page in another language is download.totaldrop.app/<tag>/
// (ADR 0021, #513). /en/... (including download.totaldrop.app/en/, #554),
// /privacy/en (#732), and non-canonical case, slash, or .html variants of
// supported language tags redirect with 301 to their canonical address.
export const TAGS = [
  "ar", "bn", "cs", "da", "de", "el", "en", "es", "fa", "fi", "fr", "he",
  "hi", "hu", "id", "it", "ja", "ko", "ms", "nb", "nl", "pl", "pt-BR",
  "pt-PT", "ro", "ru", "sv", "sw", "th", "tr", "uk", "ur", "vi",
  "zh-Hans", "zh-Hant",
];
export const SUBPAGES = new Set(["download", "security", "roadmap", "donate", "team", "brand"]);

const CANONICAL_TAG = new Map(TAGS.map((t) => [t.toLowerCase(), t]));
const DOWNLOAD_TAGGED = /^\/([^/]+)(?:\/(index\.html)?)?$/;
const SITE_TAGGED = /^\/([^/]+)(?:\/(?:(index\.html)|([^/]+)(?:\/(index\.html)?)?)?)?$/;

function canonicalSitePath(pathname) {
  const m = SITE_TAGGED.exec(pathname);
  if (!m) return null;
  const canonical = CANONICAL_TAG.get(m[1].toLowerCase());
  if (!canonical) return null;
  const sub = m[3];
  if (sub !== undefined && !SUBPAGES.has(sub)) return null;
  const target = canonical === "en"
    ? (sub ? `/${sub}/` : "/")
    : (sub ? `/${canonical}/${sub}/` : `/${canonical}/`);
  return pathname === target ? null : target;
}

function canonicalDocPath(pathname, base) {
  if (pathname === `${base}/` || pathname === `${base}.html`) return base;
  if (!pathname.startsWith(`${base}/`)) return null;
  const rest = pathname.slice(base.length + 1);
  if (rest.includes("/")) {
    if (!rest.endsWith("/") || rest === "/" || rest.slice(0, -1).includes("/")) return null;
    const canonical = CANONICAL_TAG.get(rest.slice(0, -1).toLowerCase());
    if (!canonical) return null;
    return canonical === "en" ? base : `${base}/${canonical}`;
  }
  const raw = rest.endsWith(".html") ? rest.slice(0, -".html".length) : rest;
  const canonical = CANONICAL_TAG.get(raw.toLowerCase());
  if (!canonical) return null;
  const target = canonical === "en" ? base : `${base}/${canonical}`;
  return pathname === target ? null : target;
}

export const SECURITY_HEADERS = Object.freeze({
  "Content-Security-Policy":
    "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; upgrade-insecure-requests",
  "Strict-Transport-Security": "max-age=63072000; includeSubDomains",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "Permissions-Policy": "camera=(), microphone=(), geolocation=(), browsing-topics=()",
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Resource-Policy": "same-origin",
});

// Cloudflare Pages `_headers` is not applied to responses constructed inside
// Functions, so every 301 carries the baseline security headers explicitly and
// upgrades http:// requests to https:// in a single hop.
function redirect(location) {
  const target = new URL(location);
  target.protocol = "https:";
  return new Response(null, {
    status: 301,
    headers: { ...SECURITY_HEADERS, Location: target.toString() },
  });
}

export async function onRequest({ request, next, env }) {
  const url = new URL(request.url);
  const wasWww = url.hostname === "www.totaldrop.app";
  if (wasWww) url.hostname = "totaldrop.app";

  if (url.hostname === "download.totaldrop.app") {
    if (url.pathname === "/" || url.pathname === "/index.html") {
      url.pathname = "/download/";
      return env.ASSETS.fetch(new Request(url, request));
    }
    const dm = DOWNLOAD_TAGGED.exec(url.pathname);
    if (dm) {
      const canonical = CANONICAL_TAG.get(dm[1].toLowerCase());
      if (canonical === "en") {
        url.pathname = "/";
        return redirect(url.toString());
      }
      if (canonical) {
        const canonicalRoot = `/${canonical}/`;
        if (url.pathname !== canonicalRoot && url.pathname !== `${canonicalRoot}index.html`) {
          url.pathname = canonicalRoot;
          return redirect(url.toString());
        }
        // Only a language has a download page under it; anything else that
        // looks like one (a two-letter folder) is answered as before. Every
        // other answer is the page's own, also "not modified" to a browser
        // that asks again: falling through then would send the home page.
        url.pathname = `/${canonical}/download/`;
        const page = await env.ASSETS.fetch(new Request(url, request));
        if (page.status !== 404) return page;
      }
    }
    return next();
  }

  const targetPath =
    canonicalSitePath(url.pathname) ??
    canonicalDocPath(url.pathname, "/privacy") ??
    canonicalDocPath(url.pathname, "/legal");
  if (targetPath !== null) {
    url.pathname = targetPath;
    return redirect(url.toString());
  }
  if (wasWww) return redirect(url.toString());
  return next();
}


// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  CONFIG_PATH,
  EN_I18N_PATH,
  SNAPSHOT_PATH,
  applyHomeSummary,
  deriveItemStatus,
  renderRoadmapPage,
  validateSnapshot,
} from "./roadmap.mjs";

const config = JSON.parse(readFileSync(CONFIG_PATH, "utf8"));
const enDict = JSON.parse(readFileSync(EN_I18N_PATH, "utf8"));

function validSnapshotFixture() {
  return {
    schema: 1,
    generated_at: "2026-12-18T12:30:00Z",
    versions: {
      core: "0.2.0-beta.6",
      android: "0.4.0-beta.1",
      android_build: 15,
      linux: "0.3.0-beta.7",
      server: "0.1.0-beta.1",
    },
    kanban: { total: 375, done: 246, in_review: 50, in_progress: 21, backlog: 58 },
    org_prs: { ready: 61, draft: 22 },
    milestones: {
      "1": { open: 3, closed: 11, pct: 79 },
      "2": { open: 3, closed: 1, pct: 25 },
      "3": { open: 6, closed: 1, pct: 14 },
      "4": { open: 2, closed: 2, pct: 50 },
    },
    items: {
      "rm.x4": {
        status: "in_review",
        issues: [{ repo: "totaldrop", n: 32, state: "open" }],
        prs: [{ repo: "totaldrop", n: 815, state: "ready" }],
      },
    },
    platforms: config.platforms.map((p) => ({
      id: p.id,
      repo: p.repo,
      status: p.default_status,
      release: p.version_component === "linux" ? "0.3.0-beta.7" : null,
      open_prs: 1,
      open_issues: 2,
    })),
  };
}

test("validateSnapshot accepts a clean snapshot and the committed snapshot.json", () => {
  const clean = validSnapshotFixture();
  clean.items["rm.x4"].prs.push({ repo: ".github", n: 28, state: "ready" });
  assert.deepEqual(validateSnapshot(clean, config), []);
  const committed = JSON.parse(readFileSync(SNAPSHOT_PATH, "utf8"));
  assert.deepEqual(validateSnapshot(committed, config), []);
});

test("validateSnapshot rejects untrusted repos, invalid enums, XSS payloads, and out-of-bounds numbers", () => {
  const badRepo = validSnapshotFixture();
  badRepo.items["rm.x4"].prs.push({ repo: "../evil", n: 1, state: "ready" });
  assert.ok(validateSnapshot(badRepo, config).some((e) => e.includes("disallowed repo")));

  const badStatus = validSnapshotFixture();
  badStatus.items["rm.x4"].status = "<script>alert(1)</script>";
  assert.ok(validateSnapshot(badStatus, config).some((e) => e.includes("status invalid")));

  const badPct = validSnapshotFixture();
  badPct.milestones["1"].pct = 105;
  assert.ok(validateSnapshot(badPct, config).some((e) => e.includes("pct must be 0..100")));

  const badKanban = validSnapshotFixture();
  badKanban.kanban.done = 999;
  assert.ok(validateSnapshot(badKanban, config).some((e) => e.includes("kanban.done cannot exceed")));

  const badSemver = validSnapshotFixture();
  badSemver.versions.linux = "0.3.0<img src=x>";
  assert.ok(validateSnapshot(badSemver, config).some((e) => e.includes("versions.linux")));

  const badDate = validSnapshotFixture();
  badDate.generated_at = "yesterday";
  assert.ok(validateSnapshot(badDate, config).some((e) => e.includes("generated_at")));

  const badCalendarDate = validSnapshotFixture();
  badCalendarDate.generated_at = "2026-02-30T12:00:00Z";
  assert.ok(validateSnapshot(badCalendarDate, config).some((e) => e.includes("generated_at")));

  const badRangeDate = validSnapshotFixture();
  badRangeDate.generated_at = "2026-99-99T99:99:99Z";
  assert.ok(validateSnapshot(badRangeDate, config).some((e) => e.includes("generated_at")));
});

test("deriveItemStatus prioritizes closed issues, then ready PRs, then draft PRs", () => {
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "closed" }], []), "done");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "open" }], [{ state: "ready" }]), "in_review");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "open" }], [{ state: "draft" }]), "in_progress");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "open" }], []), "planned");
});

test("renderRoadmapPage produces strict-CSP, zero-inline-style, valid timeline HTML", () => {
  const snap = validSnapshotFixture();
  const html = renderRoadmapPage(config, snap, enDict, {
    styles: "/styles.css?v=0123456789",
    lang: "/lang.js?v=0123456789",
    app: "/app.js?v=0123456789",
  });
  assert.doesNotMatch(html, /\sstyle="[^"]*"/i, "must emit zero inline style attributes");
  assert.doesNotMatch(html, /\son[a-z]+=/i, "must emit zero inline event handlers");
  assert.match(html, /<ol class="rm-timeline"/, "renders vertical timeline list");
  assert.match(html, /<progress class="rm-meter" data-rm-ms-meter="1" value="11" max="14"/, "uses native <progress> meter");
  assert.match(html, /<details class="rm-archive">/, "groups older shipped items in accessible disclosure");
  assert.match(html, /id="platforms"/, "includes platform status matrix");
  assert.match(html, /id="phase-no"/, "includes separate not-planned scope boundaries");
  assert.match(html, /data-i18n="rm\.state\.hold"/, "emits localized hold status label");
  assert.match(html, /data-i18n="rm\.state\.not_planned"/, "emits localized not_planned status label");
  assert.match(html, /ADR 0018/, "links canonical ADRs");
  assert.match(html, /PR #815/, "links active PRs");
});

test("applyHomeSummary injects synced roadmap summary with active milestone meter", () => {
  const sample = `    <section class="block" id="roadmap">\n      <ol class="roadmap" role="list">\n        <li>old</li>\n      </ol>\n    </section>`;
  const out = applyHomeSummary(sample, config, validSnapshotFixture(), enDict);
  assert.match(out, /<!-- roadmap-summary:start -->/);
  assert.match(out, /data-rm-ms-meter="1" value="11" max="14"/);
  assert.match(out, /11 \/ 14 · 79%/);
});

test("Pages Function /roadmap/live.json serves KV when valid, falls back to static snapshot, and enforces GET/HEAD", async () => {
  const { onRequest } = await import("../functions/roadmap/live.json.js");
  const validJson = JSON.stringify(validSnapshotFixture());

  // 1. Valid KV hit
  const kvRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "GET" }),
    env: { ROADMAP_KV: { get: async () => validJson } },
  });
  assert.equal(kvRes.status, 200);
  assert.equal(kvRes.headers.get("X-TotalDrop-Roadmap-Source"), "kv");
  assert.equal(kvRes.headers.get("X-Content-Type-Options"), "nosniff");
  assert.equal(kvRes.headers.get("Cross-Origin-Resource-Policy"), "same-origin");
  assert.equal(kvRes.headers.get("X-Robots-Tag"), "noindex");
  assert.equal(await kvRes.text(), validJson);

  // 2. Corrupted or partial/malformed KV payloads fall back cleanly to static ASSETS snapshot
  for (const badKv of [
    "{corrupted",
    '{"schema":1,"generated_at":"2026-12-18T14:00:00Z","kanban":{},"milestones":{}}',
    '{"schema":1,"generated_at":"2026-12-18T14:00:00Z","kanban":[],"milestones":[]}',
    JSON.stringify({ ...validSnapshotFixture(), generated_at: "2026-02-30T12:00:00Z" }),
  ]) {
    const fbRes = await onRequest({
      request: new Request("https://totaldrop.app/roadmap/live.json", { method: "GET" }),
      env: {
        ROADMAP_KV: { get: async () => badKv },
        ASSETS: { fetch: async () => new Response(validJson, { status: 200 }) },
      },
    });
    assert.equal(fbRes.status, 200);
    assert.equal(fbRes.headers.get("X-TotalDrop-Roadmap-Source"), "static");
    assert.equal(await fbRes.text(), validJson);
  }

  // 3. HEAD returns 200 with empty body
  const headRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "HEAD" }),
    env: { ROADMAP_KV: { get: async () => validJson } },
  });
  assert.equal(headRes.status, 200);
  assert.equal(await headRes.text(), "");

  // 4. POST is rejected with 405
  const postRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "POST" }),
    env: {},
  });
  assert.equal(postRes.status, 405);
  assert.equal(postRes.headers.get("Allow"), "GET, HEAD");
});

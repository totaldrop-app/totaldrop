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
  extractReferencedIssues,
  fetchSnapshot,
  ghPaginatedJson,
  isTrustedPrAuthor,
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

test("validateSnapshot rejects untrusted repos, null PRs, invalid enums, XSS payloads, and out-of-bounds numbers", () => {
  const badRepo = validSnapshotFixture();
  badRepo.items["rm.x4"].prs.push({ repo: "../evil", n: 1, state: "ready" });
  assert.ok(validateSnapshot(badRepo, config).some((e) => e.includes("disallowed repo")));

  const nullPr = validSnapshotFixture();
  nullPr.items["rm.x4"].prs.push(null);
  assert.ok(validateSnapshot(nullPr, config).some((e) => e.includes("must be an object")));

  const badStatus = validSnapshotFixture();
  badStatus.items["rm.x4"].status = "<script>alert(1)</script>";
  assert.ok(validateSnapshot(badStatus, config).some((e) => e.includes("status invalid")));

  const badPct = validSnapshotFixture();
  badPct.milestones["1"].pct = 105;
  assert.ok(validateSnapshot(badPct, config).some((e) => e.includes("pct must be 0..100")));

  const mismatchedPct = validSnapshotFixture();
  mismatchedPct.milestones["1"].pct = 0;
  assert.ok(validateSnapshot(mismatchedPct, config).some((e) => e.includes("does not match rounded ratio")));

  const missingMs = validSnapshotFixture();
  delete missingMs.milestones["1"];
  assert.ok(validateSnapshot(missingMs, config).some((e) => e.includes("milestones.1 is required")));

  const badKanban = validSnapshotFixture();
  badKanban.kanban.done = 999;
  assert.ok(validateSnapshot(badKanban, config).some((e) => e.includes("kanban.done cannot exceed")));

  const badKanbanSum = validSnapshotFixture();
  badKanbanSum.kanban.backlog += 1;
  assert.ok(validateSnapshot(badKanbanSum, config).some((e) => e.includes("must sum to kanban.total")));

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

test("deriveItemStatus checks open PRs before closed issues and honors done_when_issues_closed", () => {
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "closed" }], []), "done");
  assert.equal(deriveItemStatus({ default_status: "in_progress", done_when_issues_closed: false }, [{ state: "closed" }], []), "in_progress");
  assert.equal(deriveItemStatus({ default_status: "planned", done_when_issues_closed: false }, [{ state: "closed" }], []), "planned");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "closed" }], [{ state: "ready" }]), "in_review");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "closed" }], [{ state: "draft" }]), "in_progress");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "open" }], [{ state: "ready" }]), "in_review");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "open" }], [{ state: "draft" }]), "in_progress");
  assert.equal(deriveItemStatus({ default_status: "planned" }, [{ state: "open" }], []), "planned");
});

test("extractReferencedIssues handles multi-issue parentheticals and isTrustedPrAuthor fails closed", () => {
  const refs = extractReferencedIssues("totaldrop", { title: "fix(ui): polish (#12, #34, totaldrop-core#56)", body: "" });
  assert.deepEqual(refs, ["totaldrop#12", "totaldrop#34", "totaldrop-core#56"]);
  assert.deepEqual(
    extractReferencedIssues("totaldrop", {
      title: "feat(core): fix transfer (#541)",
      body: "Closes #29\nRefs #541\nPart of #99",
    }),
    ["totaldrop#29"]
  );
  assert.deepEqual(
    extractReferencedIssues("totaldrop", {
      title: 'Revert "fix #29"',
      body: "Refs #32",
    }),
    ["totaldrop#32"]
  );

  assert.equal(isTrustedPrAuthor({ user: { type: "Bot", login: "dependabot[bot]" }, author_association: "MEMBER" }), false);
  assert.equal(isTrustedPrAuthor({ user: { type: "bot", login: "ci-helper" }, author_association: "MEMBER" }), false);
  assert.equal(isTrustedPrAuthor({ user: { type: "User", login: "dependabot[bot]" }, author_association: "MEMBER" }), false);
  assert.equal(isTrustedPrAuthor({ user: { type: "User", login: "app/dependabot" }, author_association: "MEMBER" }), false);
  assert.equal(isTrustedPrAuthor({ user: null, author_association: "MEMBER" }), false);
  assert.equal(isTrustedPrAuthor({ user: "bot", author_association: "MEMBER" }), false);
  assert.equal(isTrustedPrAuthor({ user: { type: "User", login: "alice" }, author_association: "" }), false);
  assert.equal(isTrustedPrAuthor({ user: { type: "User", login: "alice" } }), false);
  assert.equal(isTrustedPrAuthor({ user: { type: "User", login: "alice" }, author_association: "CONTRIBUTOR" }), false);
  assert.equal(isTrustedPrAuthor({ user: { type: "User", login: "ozdil" }, author_association: "MEMBER" }), true);
  assert.equal(
    isTrustedPrAuthor(
      {
        user: { type: "User", login: "ozdil" },
        author_association: "NONE",
        head: { repo: { full_name: "totaldrop-app/totaldrop" } },
        base: { repo: { full_name: "totaldrop-app/totaldrop" } },
      },
      "totaldrop-app/totaldrop"
    ),
    true
  );
  assert.equal(
    isTrustedPrAuthor(
      {
        user: { type: "User", login: "evil" },
        author_association: "NONE",
        head: { repo: { full_name: "evil/totaldrop" } },
        base: { repo: { full_name: "evil/totaldrop" } },
      },
      "totaldrop-app/totaldrop"
    ),
    false
  );
});

test("ghPaginatedJson paginates and fails closed at maxPages", async () => {
  const pages = [[1, 2], [3]];
  const got = await ghPaginatedJson("https://api.github.com/repos/a/b/pulls?state=open", "", {
    perPage: 2,
    maxPages: 5,
    fetcher: async (url) => {
      const m = /[?&]page=(\d+)/.exec(url);
      return pages[Number(m[1]) - 1];
    },
  });
  assert.deepEqual(got, [1, 2, 3]);

  await assert.rejects(
    () =>
      ghPaginatedJson("https://api.github.com/repos/a/b/pulls?state=open", "", {
        perPage: 2,
        maxPages: 2,
        fetcher: async () => [1, 2],
      }),
    /exceeded 2 pages/
  );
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
  assert.match(html, /data-i18n="rm\.plat\.formal\.name"/, "localizes platform matrix name");
  assert.match(html, /data-i18n="rm\.plat\.core\.stack"/, "localizes platform matrix stack");
  assert.match(html, /data-i18n="rm\.state\.hold"/, "emits localized hold status label");
  assert.match(html, /data-i18n="rm\.state\.not_planned"/, "emits localized not_planned status label");
  assert.match(html, /data-rm-item="rm\.d2" data-rm-tags="cli linux"/, "tags Linux CLI card for both filters");
  assert.match(html, /ADR 0018/, "links canonical ADRs");
  assert.match(html, /PR #815/, "links active PRs");
});

test("applyHomeSummary injects synced roadmap summary with active milestone meter and timestamp safely", () => {
  const sample = `    <section class="block" id="roadmap">\n      <ol class="roadmap" role="list">\n        <li>old</li>\n      </ol>\n    </section>`;
  const dollarDict = { ...enDict, [config.home_summary[0].text_key]: "Cost $& test" };
  const out = applyHomeSummary(sample, config, validSnapshotFixture(), dollarDict);
  assert.match(out, /<!-- roadmap-summary:start -->/);
  assert.match(out, /data-rm-snapshot-at="2026-12-18T12:30:00Z"/);
  assert.match(out, /data-rm-ms-meter="1" value="11" max="14"/);
  assert.match(out, /11 \/ 14 · 79%/);
  assert.match(out, /Cost \$&amp; test/);
});

test("Pages Function /roadmap/live.json re-serializes whitelisted fields, prefers newer static snapshot, and handles ASSETS errors", async () => {
  const { onRequest } = await import("../functions/roadmap/live.json.js");
  const validObj = validSnapshotFixture();
  const validJson = JSON.stringify(validObj);

  // 1. Valid KV hit strips unexpected extra fields by re-serializing
  const pollutedKv = JSON.stringify({ ...validObj, injected_extra: "drop-me" });
  const kvRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "GET" }),
    env: { ROADMAP_KV: { get: async () => pollutedKv } },
  });
  assert.equal(kvRes.status, 200);
  assert.equal(kvRes.headers.get("X-TotalDrop-Roadmap-Source"), "kv");
  assert.equal(kvRes.headers.get("X-Content-Type-Options"), "nosniff");
  assert.equal(kvRes.headers.get("Cross-Origin-Resource-Policy"), "same-origin");
  assert.equal(kvRes.headers.get("X-Robots-Tag"), "noindex");
  assert.ok(kvRes.headers.get("Strict-Transport-Security"));
  assert.ok(kvRes.headers.get("Permissions-Policy"));
  const kvBody = await kvRes.text();
  assert.deepEqual(JSON.parse(kvBody), validObj);
  assert.doesNotMatch(kvBody, /injected_extra/);

  // 1b. Rounded-differently pct from producer is recomputed from open/closed instead of discarding payload
  const roundedKv = validSnapshotFixture();
  roundedKv.milestones["1"] = { open: 7, closed: 1, pct: 12 };
  roundedKv.milestones["2"] = { open: 3, closed: 5, pct: 62 };
  const roundedRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "GET" }),
    env: { ROADMAP_KV: { get: async () => JSON.stringify(roundedKv) } },
  });
  assert.equal(roundedRes.status, 200);
  assert.equal(roundedRes.headers.get("X-TotalDrop-Roadmap-Source"), "kv");
  const roundedBody = JSON.parse(await roundedRes.text());
  assert.equal(roundedBody.milestones["1"].pct, 13);
  assert.equal(roundedBody.milestones["2"].pct, 63);

  // 2. Older KV value does not override a newer static snapshot
  const olderKv = JSON.stringify({ ...validObj, generated_at: "2026-12-17T00:00:00Z" });
  const newerStaticObj = { ...validObj, generated_at: "2026-12-19T12:00:00Z" };
  const newerStatic = JSON.stringify(newerStaticObj);
  const freshRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "GET" }),
    env: {
      ROADMAP_KV: { get: async () => olderKv },
      ASSETS: { fetch: async () => new Response(newerStatic, { status: 200 }) },
    },
  });
  assert.equal(freshRes.status, 200);
  assert.equal(freshRes.headers.get("X-TotalDrop-Roadmap-Source"), "static");
  assert.deepEqual(JSON.parse(await freshRes.text()), newerStaticObj);

  // 3. Corrupted, inconsistent, or incomplete KV payloads fall back cleanly
  const badItem = validSnapshotFixture();
  badItem.items["rm.x4"].prs.push({ repo: "../evil", n: 1, state: "ready" });
  const badKanbanSumKv = validSnapshotFixture();
  badKanbanSumKv.kanban.in_review = badKanbanSumKv.kanban.total;
  const emptyPlatsKv = { ...validSnapshotFixture(), generated_at: "2026-12-19T14:00:00Z", platforms: [] };
  const partialMsKv = validSnapshotFixture();
  partialMsKv.generated_at = "2026-12-19T14:00:00Z";
  delete partialMsKv.milestones["4"];
  for (const badKv of [
    "{corrupted",
    '{"schema":1,"generated_at":"2026-12-18T14:00:00Z","kanban":{},"milestones":{}}',
    '{"schema":1,"generated_at":"2026-12-18T14:00:00Z","kanban":[],"milestones":[]}',
    JSON.stringify({ ...validSnapshotFixture(), generated_at: "2026-02-30T12:00:00Z" }),
    JSON.stringify(badItem),
    JSON.stringify(badKanbanSumKv),
    JSON.stringify(emptyPlatsKv),
    JSON.stringify(partialMsKv),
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
    assert.deepEqual(JSON.parse(await fbRes.text()), validObj);
  }

  // 4. ASSETS.fetch throwing returns structured 503 JSON instead of unhandled 500
  const errRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "GET" }),
    env: {
      ROADMAP_KV: { get: async () => null },
      ASSETS: { fetch: async () => { throw new Error("boom"); } },
    },
  });
  assert.equal(errRes.status, 503);
  assert.equal(await errRes.text(), '{"error":"unavailable"}');

  // 5. HEAD returns 200 with empty body
  const headRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "HEAD" }),
    env: { ROADMAP_KV: { get: async () => validJson } },
  });
  assert.equal(headRes.status, 200);
  assert.equal(await headRes.text(), "");

  // 6. POST is rejected with 405
  const postRes = await onRequest({
    request: new Request("https://totaldrop.app/roadmap/live.json", { method: "POST" }),
    env: {},
  });
  assert.equal(postRes.status, 405);
  assert.equal(postRes.headers.get("Allow"), "GET, HEAD");
});

test("fetchSnapshot excludes bot and untrusted PRs from org_prs and platform counts (#1013)", async () => {
  const origFetch = globalThis.fetch;
  const savedEnv = {
    GITHUB_TOKEN: process.env.GITHUB_TOKEN,
    GH_TOKEN: process.env.GH_TOKEN,
    PROJECT_BOARD_DISPATCH_TOKEN: process.env.PROJECT_BOARD_DISPATCH_TOKEN,
    ORG_PROJECT_READ_TOKEN: process.env.ORG_PROJECT_READ_TOKEN,
  };
  process.env.GITHUB_TOKEN = "test-token";
  process.env.PROJECT_BOARD_DISPATCH_TOKEN = "test-project-token";
  const mainRepo = config.main_repo;
  const coreRepo = "totaldrop-core";
  const org = config.org;

  globalThis.fetch = async (url, init) => {
    const u = String(url);
    const jsonResp = (body) => new Response(JSON.stringify(body), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
    if (u.includes("/graphql")) {
      return jsonResp({
        data: {
          organization: {
            projectV2: {
              items: {
                pageInfo: { hasNextPage: false, endCursor: null },
                nodes: [
                  { isArchived: false, statusField: { name: "Done" } },
                  { isArchived: false, statusField: { name: "In review" } },
                ],
              },
            },
          },
        },
      });
    }
    if (u.includes(`/repos/${org}/${mainRepo}/milestones`)) {
      return jsonResp([
        { number: 1, open_issues: 1, closed_issues: 1 },
        { number: 2, open_issues: 1, closed_issues: 1 },
        { number: 3, open_issues: 1, closed_issues: 1 },
        { number: 4, open_issues: 1, closed_issues: 1 },
      ]);
    }
    if (u.includes(`/orgs/${org}/repos`)) {
      return jsonResp([
        { name: mainRepo, archived: false, open_issues_count: 1 },
        { name: coreRepo, archived: false, open_issues_count: 6 },
      ]);
    }
    if (u.includes(`/repos/${org}/${mainRepo}/pulls`)) {
      return jsonResp([
        { number: 1, draft: false, user: { type: "User", login: "ozdil" }, author_association: "MEMBER", title: "main ready", body: "" },
      ]);
    }
    if (u.includes(`/repos/${org}/${coreRepo}/pulls`)) {
      return jsonResp([
        { number: 10, draft: false, user: { type: "User", login: "ozdil" }, author_association: "MEMBER", title: "trusted ready", body: "" },
        {
          number: 11,
          draft: true,
          user: { type: "User", login: "sadikkuzu" },
          author_association: "NONE",
          head: { repo: { full_name: `${org}/${coreRepo}` } },
          base: { repo: { full_name: `${org}/${coreRepo}` } },
          title: "same-repo human draft",
          body: "",
        },
        { number: 12, draft: false, user: { type: "Bot", login: "dependabot[bot]" }, author_association: "MEMBER", title: "dependabot bump", body: "" },
        { number: 13, draft: true, user: { type: "User", login: "dependabot[bot]" }, author_association: "NONE", title: "bot login draft", body: "" },
        {
          number: 14,
          draft: false,
          user: { type: "User", login: "external" },
          author_association: "CONTRIBUTOR",
          head: { repo: { full_name: "external/totaldrop-core" } },
          base: { repo: { full_name: `${org}/${coreRepo}` } },
          title: "untrusted fork ready",
          body: "",
        },
      ]);
    }
    if (u.includes(`/repos/${org}/`) && u.includes("/issues/")) {
      return jsonResp({ state: "open" });
    }
    throw new Error(`Unexpected mocked fetch URL: ${u} (${init?.method || "GET"})`);
  };

  try {
    const snap = await fetchSnapshot(config);
    assert.deepEqual(snap.org_prs, { ready: 2, draft: 1 });
    const corePlat = snap.platforms.find((p) => p.repo === coreRepo);
    assert.ok(corePlat, `expected ${coreRepo} in config.platforms`);
    assert.equal(corePlat.open_prs, 2);
    // open_issues_count=6 minus all 5 open PRs (incl. bot/untrusted) = 1 open issue.
    assert.equal(corePlat.open_issues, 1);
  } finally {
    globalThis.fetch = origFetch;
    for (const [k, v] of Object.entries(savedEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
});

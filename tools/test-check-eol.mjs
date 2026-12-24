// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test tools/test-check-eol.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  DEFAULT_WARN_DAYS,
  EolCheckError,
  MAX_RESPONSE_BYTES,
  evaluateTargets,
  extractNixTarget,
  extractTargets,
  fetchProductReleases,
  parseContainerImage,
  parseNixpkgsUrl,
  parseUtcDate,
  runCheck,
  runCli,
  sanitizeForLog,
} from "./check-eol.mjs";

const DIGEST_A = "a".repeat(64);
const DIGEST_B = "b".repeat(64);
const DIGEST_C = "c".repeat(64);
const DIGEST_D = "d".repeat(64);

async function withTempRepo(files, fn) {
  const root = mkdtempSync(join(tmpdir(), "td-eol-test-"));
  try {
    for (const [rel, content] of Object.entries(files)) {
      const full = join(root, rel);
      mkdirSync(dirname(full), { recursive: true });
      writeFileSync(full, content, "utf8");
    }
    return await fn(root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

function mockJsonFetch(routes) {
  return async (url, init = {}) => {
    assert.equal(init.redirect, "error");
    assert.ok(init.signal instanceof AbortSignal);
    const handler = routes[url];
    if (!handler) {
      return new Response("not found", { status: 404 });
    }
    return typeof handler === "function" ? handler(url, init) : handler;
  };
}

function jsonResponse(payload, status = 200, headers = {}) {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { "content-type": "application/json", ...headers },
  });
}

test("extracts Debian codename/numeric/slim/digest, Fedora, Arch rolling, Flatpak KDE, and Node major", async () => {
  await withTempRepo(
    {
      "packaging/containers/arch.Dockerfile": `# Arch build container\nFROM archlinux:latest@sha256:${DIGEST_A}\nRUN pacman -Syu --noconfirm\n`,
      "packaging/containers/debian.Dockerfile": `FROM debian:trixie-slim@sha256:${DIGEST_B}\n`,
      "packaging/containers/debian-num.Dockerfile": `FROM --platform=linux/amd64 docker.io/library/debian:12.15-slim@sha256:${DIGEST_C} AS build\nFROM build AS final\n`,
      "packaging/containers/fedora.Dockerfile": `FROM fedora:44@sha256:${DIGEST_D}\n`,
      "packaging/containers/opensuse.Dockerfile": `FROM opensuse/tumbleweed:latest@sha256:${DIGEST_A}\n`,
      "packaging/containers/opensuse-cross.Dockerfile": `FROM registry.opensuse.org/opensuse/tumbleweed:latest@sha256:${DIGEST_B}\n`,
      "packaging/containers/flatpak.Dockerfile": `FROM ghcr.io/flathub-infra/flatpak-github-actions:kde-6.11@sha256:${DIGEST_A}\n`,
      ".github/workflows/ci.yml": `jobs:\n  changelog:\n    steps:\n      - uses: actions/setup-node@0\n        with:\n          node-version: "24"\n`,
      ".github/workflows/site.yml": `jobs:\n  site:\n    steps:\n      - uses: actions/setup-node@0\n        with:\n          node-version: "24.11.1"\n`,
    },
    (root) => {
      const targets = extractTargets(root);
      assert.deepEqual(
        targets.map((t) => ({
          kind: t.kind,
          source: t.source,
          product: t.product ?? null,
          matchBy: t.matchBy ?? null,
          cycle: t.cycle ?? null,
          codename: t.codename ?? null,
        })),
        [
          {
            kind: "exempt",
            source: "packaging/containers/arch.Dockerfile",
            product: null,
            matchBy: null,
            cycle: null,
            codename: null,
          },
          {
            kind: "eol",
            source: "packaging/containers/debian-num.Dockerfile",
            product: "debian",
            matchBy: "cycle",
            cycle: "12",
            codename: null,
          },
          {
            kind: "eol",
            source: "packaging/containers/debian.Dockerfile",
            product: "debian",
            matchBy: "codename",
            cycle: null,
            codename: "trixie",
          },
          {
            kind: "eol",
            source: "packaging/containers/fedora.Dockerfile",
            product: "fedora",
            matchBy: "cycle",
            cycle: "44",
            codename: null,
          },
          {
            kind: "exempt",
            source: "packaging/containers/flatpak.Dockerfile",
            product: null,
            matchBy: null,
            cycle: null,
            codename: null,
          },
          {
            kind: "exempt",
            source: "packaging/containers/opensuse-cross.Dockerfile",
            product: null,
            matchBy: null,
            cycle: null,
            codename: null,
          },
          {
            kind: "exempt",
            source: "packaging/containers/opensuse.Dockerfile",
            product: null,
            matchBy: null,
            cycle: null,
            codename: null,
          },
          {
            kind: "eol",
            source: ".github/workflows/",
            product: "nodejs",
            matchBy: "cycle",
            cycle: "24",
            codename: null,
          },
        ],
      );
    },
  );
});

test("extracts real repository targets cleanly without network calls", () => {
  const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
  const targets = extractTargets(repoRoot);
  const products = [
    ...new Set(targets.filter((t) => t.kind === "eol").map((t) => t.product)),
  ].sort();
  assert.deepEqual(products, ["alpine-linux", "debian", "fedora", "nixos", "nodejs"]);
  const nixTargets = targets.filter((t) => t.product === "nixos");
  assert.equal(nixTargets.length, 1);
  assert.equal(nixTargets[0].source, "flake.nix");
  assert.equal(nixTargets[0].matchBy, "cycle");
  assert.equal(nixTargets[0].cycle, "26.11");
  assert.ok(
    targets.some(
      (t) =>
        t.kind === "eol" &&
        t.source === "packaging/containers/appimage.Dockerfile",
    ),
  );
  assert.ok(
    targets.some(
      (t) =>
        t.kind === "eol" &&
        t.source === "packaging/containers/debian-cross.Dockerfile",
    ),
  );
  assert.ok(
    targets.some(
      (t) =>
        t.kind === "eol" &&
        t.source === "packaging/containers/cli-linux.Dockerfile",
    ),
  );
  assert.ok(
    targets.some(
      (t) =>
        t.kind === "eol" &&
        t.source === "packaging/containers/fedora-cross.Dockerfile",
    ),
  );
  const exempt = targets.filter((t) => t.kind === "exempt");
  assert.ok(exempt.some((t) => t.source === "packaging/containers/arch.Dockerfile"));
  assert.ok(
    exempt.some((t) => t.source === "packaging/containers/arch-cross.Dockerfile"),
  );
  assert.ok(
    exempt.some((t) => t.source === "packaging/containers/opensuse.Dockerfile"),
  );
  assert.ok(
    exempt.some(
      (t) => t.source === "packaging/containers/opensuse-cross.Dockerfile",
    ),
  );
  const alpineTargets = targets.filter((t) => t.product === "alpine-linux");
  assert.equal(alpineTargets.length, 2);
  assert.deepEqual(
    alpineTargets.map((t) => t.source).sort(),
    [
      "packaging/containers/alpine-cross.Dockerfile",
      "packaging/containers/alpine.Dockerfile",
    ],
  );
  assert.ok(alpineTargets.every((t) => t.cycle === "3.23" && t.matchBy === "cycle"));
});

test("parses Alpine minor/patch tags and rejects moving or malformed Alpine tags", () => {
  const minor = parseContainerImage(
    `FROM alpine:3.23@sha256:${DIGEST_A}`,
    "packaging/containers/alpine.Dockerfile",
    1,
  );
  assert.deepEqual(
    { kind: minor.kind, product: minor.product, matchBy: minor.matchBy, cycle: minor.cycle },
    { kind: "eol", product: "alpine-linux", matchBy: "cycle", cycle: "3.23" },
  );

  const patch = parseContainerImage(
    `FROM docker.io/library/alpine:3.23.8@sha256:${DIGEST_B}`,
    "packaging/containers/alpine.Dockerfile",
    1,
  );
  assert.equal(patch.product, "alpine-linux");
  assert.equal(patch.cycle, "3.23");

  for (const moving of ["alpine:latest", "alpine:edge", "alpine:3"]) {
    assert.throws(
      () => parseContainerImage(`FROM ${moving}@sha256:${DIGEST_A}`),
      (err) => err instanceof EolCheckError && err.code === "MOVING_IMAGE_TAG",
    );
  }
  assert.throws(
    () => parseContainerImage(`FROM alpine:3.23-slim@sha256:${DIGEST_A}`),
    (err) => err instanceof EolCheckError && err.code === "INVALID_IMAGE_TAG",
  );
});

test("passes when all EOL dates are strictly more than 60 days ahead", async () => {
  await withTempRepo(
    {
      "packaging/containers/arch.Dockerfile": `FROM archlinux:latest@sha256:${DIGEST_A}\n`,
      "packaging/containers/debian.Dockerfile": `FROM debian:trixie@sha256:${DIGEST_B}\n`,
      "packaging/containers/fedora.Dockerfile": `FROM fedora:44@sha256:${DIGEST_C}\n`,
      "packaging/containers/flatpak.Dockerfile": `FROM ghcr.io/flathub-infra/flatpak-github-actions:kde-6.11@sha256:${DIGEST_D}\n`,
      ".github/workflows/ci.yml": `jobs:\n  a:\n    steps:\n      - uses: actions/setup-node@0\n        with:\n          node-version: "24"\n`,
    },
    async (root) => {
      const fetchImpl = mockJsonFetch({
        "https://endoflife.date/api/debian.json": () =>
          jsonResponse([
            {
              cycle: "13",
              codename: "Trixie",
              support: "2028-08-09",
              eol: "2030-06-30",
              extendedSupport: "2035-06-30",
            },
          ]),
        "https://endoflife.date/api/fedora.json": () =>
          jsonResponse([{ cycle: "44", eol: "2027-06-02" }]),
        "https://endoflife.date/api/nodejs.json": () =>
          jsonResponse([{ cycle: "24", support: "2026-10-20", eol: "2028-04-30" }]),
      });

      const report = await runCheck({
        root,
        now: "2026-11-19",
        warnDays: DEFAULT_WARN_DAYS,
        fetchImpl,
      });
      assert.equal(report.ok, true);
      assert.equal(report.failures.length, 0);
      assert.equal(report.results.length, 5);
      const debian = report.results.find((r) => r.target.product === "debian");
      assert.equal(debian.eol, "2028-08-09");
      assert.ok(debian.message.includes("support 2028-08-09"));
      const fedora = report.results.find((r) => r.target.product === "fedora");
      assert.equal(fedora.daysRemaining, 195);
      assert.equal(fedora.status, "ok");
      // Node 24 stays ok after its Active LTS `support` date (2026-10-20) has
      // passed because Maintenance LTS security support runs until `eol`.
      const nodejs = report.results.find((r) => r.target.product === "nodejs");
      assert.equal(nodejs.status, "ok");
      assert.equal(nodejs.eol, "2028-04-30");
    },
  );
});

test("fails at 60-day boundary, 13-day Fedora #392 case, and already-expired -5 days", () => {
  const targets = [
    parseContainerImage("FROM debian:bookworm-slim", "packaging/containers/debian.Dockerfile", 1),
    parseContainerImage("FROM fedora:43", "packaging/containers/fedora.Dockerfile", 1),
    {
      kind: "eol",
      source: ".github/workflows/",
      label: "Node 20",
      product: "nodejs",
      matchBy: "cycle",
      cycle: "20",
    },
  ];
  const releasesByProduct = new Map([
    // Exactly 60 days ahead of 2026-11-18 -> 2027-01-17: boundary must warn/fail.
    ["debian", [{ cycle: "12", codename: "Bookworm", support: "2027-01-17", eol: "2028-06-30" }]],
    // 13 days ahead of 2026-11-18 -> 2026-12-01 (Fedora 43 in #392).
    ["fedora", [{ cycle: "43", eol: "2026-12-01" }]],
    // Expired 5 days ago -> 2026-11-13.
    ["nodejs", [{ cycle: "20", support: "2024-10-22", eol: "2026-11-13" }]],
  ]);

  const report = evaluateTargets(targets, releasesByProduct, {
    now: "2026-11-18",
    warnDays: 60,
  });

  assert.equal(report.ok, false);
  assert.equal(report.failures.length, 3);

  assert.equal(report.failures[0].status, "warning");
  assert.equal(report.failures[0].daysRemaining, 60);
  assert.ok(report.failures[0].message.includes("60 days"));
  assert.ok(report.failures[0].message.includes("2027-01-17"));

  assert.equal(report.failures[1].status, "warning");
  assert.equal(report.failures[1].daysRemaining, 13);
  assert.ok(report.failures[1].message.includes("13 days"));
  assert.ok(report.failures[1].message.includes("2026-12-01"));

  assert.equal(report.failures[2].status, "expired");
  assert.equal(report.failures[2].daysRemaining, -5);
  assert.ok(report.failures[2].message.includes("5 days ago"));
  assert.ok(report.failures[2].message.includes("2026-11-13"));

  // Verify 61 days ahead passes.
  const passReport = evaluateTargets(
    [parseContainerImage("FROM debian:bookworm", "packaging/containers/debian.Dockerfile", 1)],
    new Map([
      ["debian", [{ cycle: "12", codename: "Bookworm", support: "2027-01-18", eol: "2028-06-30" }]],
    ]),
    { now: "2026-11-18", warnDays: 60 },
  );
  assert.equal(passReport.ok, true);
  assert.equal(passReport.results[0].daysRemaining, 61);

  // Regular Debian `support` governs the warning even when LTS `eol` and ELTS
  // `extendedSupport` are years away (matches live endoflife.date Debian 13).
  const debianSupportReport = evaluateTargets(
    [parseContainerImage("FROM debian:trixie", "packaging/containers/debian.Dockerfile", 1)],
    new Map([
      [
        "debian",
        [
          {
            cycle: "13",
            codename: "Trixie",
            support: "2028-08-09",
            eol: "2030-06-30",
            extendedSupport: "2035-06-30",
          },
        ],
      ],
    ]),
    { now: "2028-07-01", warnDays: 60 },
  );
  assert.equal(debianSupportReport.ok, false);
  assert.equal(debianSupportReport.failures.length, 1);
  assert.equal(debianSupportReport.failures[0].status, "warning");
  assert.equal(debianSupportReport.failures[0].eol, "2028-08-09");
  assert.equal(debianSupportReport.failures[0].daysRemaining, 39);
});

test("handles boolean eol: true (expired) and eol: false (supported without scheduled date)", () => {
  const targets = [
    parseContainerImage("FROM fedora:41", "packaging/containers/fedora.Dockerfile", 1),
    parseContainerImage("FROM debian:forky", "packaging/containers/debian.Dockerfile", 1),
  ];
  const releasesByProduct = new Map([
    ["fedora", [{ cycle: "41", eol: true }]],
    ["debian", [{ cycle: "14", codename: "Forky", support: false, eol: false }]],
  ]);

  const report = evaluateTargets(targets, releasesByProduct, {
    now: "2026-11-19",
    warnDays: 60,
  });

  assert.equal(report.ok, false);
  assert.equal(report.failures.length, 1);
  assert.equal(report.failures[0].status, "expired");
  assert.match(report.failures[0].message, /already end of life/i);

  const debianResult = report.results.find((r) => r.target.product === "debian");
  assert.equal(debianResult.status, "ok");
  assert.equal(debianResult.daysRemaining, null);
});

test("rejects unrecognized, moving, untagged, and malformed-digest base images", () => {
  assert.throws(
    () => parseContainerImage("FROM rockylinux:9", "packaging/containers/rocky.Dockerfile", 2),
    (err) =>
      err instanceof EolCheckError &&
      err.code === "UNRECOGNIZED_IMAGE" &&
      err.message.includes("rocky.Dockerfile:2") &&
      err.message.includes("rockylinux:9"),
  );

  for (const moving of ["FROM debian:stable", "FROM debian:sid-slim", "FROM fedora:rawhide", "FROM fedora:latest"]) {
    assert.throws(
      () => parseContainerImage(moving, "packaging/containers/test.Dockerfile", 1),
      (err) => err instanceof EolCheckError && err.code === "MOVING_IMAGE_TAG",
    );
  }

  assert.throws(
    () => parseContainerImage("FROM debian", "packaging/containers/debian.Dockerfile", 1),
    (err) => err instanceof EolCheckError && err.code === "MISSING_IMAGE_TAG",
  );

  assert.throws(
    () => parseContainerImage("FROM fedora:44@sha256:nothex", "packaging/containers/fedora.Dockerfile", 1),
    (err) => err instanceof EolCheckError && err.code === "INVALID_IMAGE_DIGEST",
  );
});

test("rejects missing FROM, missing containers dir, and mismatched or moving workflow node-version", async () => {
  await withTempRepo(
    {
      "packaging/containers/empty.Dockerfile": "# comment only\nRUN true\n",
      ".github/workflows/ci.yml": 'node-version: "24"\n',
    },
    (root) => {
      assert.throws(
        () => extractTargets(root),
        (err) => err instanceof EolCheckError && err.code === "MISSING_DOCKERFILE_FROM",
      );
    },
  );

  await withTempRepo(
    {
      ".github/workflows/ci.yml": 'node-version: "24"\n',
    },
    (root) => {
      assert.throws(
        () => extractTargets(root),
        (err) => err instanceof EolCheckError && err.code === "MISSING_CONTAINERS_DIR",
      );
    },
  );

  await withTempRepo(
    {
      "packaging/containers/arch.Dockerfile": "FROM archlinux:latest\n",
      ".github/workflows/ci.yml": 'node-version: "24"\n',
      ".github/workflows/site.yml": 'node-version: "22"\n',
    },
    (root) => {
      assert.throws(
        () => extractTargets(root),
        (err) => err instanceof EolCheckError && err.code === "NODE_MAJOR_MISMATCH",
      );
    },
  );

  await withTempRepo(
    {
      "packaging/containers/arch.Dockerfile": "FROM archlinux:latest\n",
      ".github/workflows/ci.yml": 'node-version: "lts/*"\n',
    },
    (root) => {
      assert.throws(
        () => extractTargets(root),
        (err) => err instanceof EolCheckError && err.code === "INVALID_NODE_VERSION",
      );
    },
  );

  // BuildKit skips `#` comment lines inside `\`-continued FROM instructions.
  await withTempRepo(
    {
      "packaging/containers/debian.Dockerfile": [
        "FROM \\",
        "  # comment inside backslash continuation",
        `  --platform=linux/amd64 \\`,
        `  debian:trixie-backports-slim@sha256:${DIGEST_B} \\`,
        "  AS builder",
        "",
      ].join("\n"),
      ".github/workflows/ci.yml": 'node-version: "24" # LTS\n',
    },
    (root) => {
      const targets = extractTargets(root);
      assert.equal(targets[0].product, "debian");
      assert.equal(targets[0].codename, "trixie");
    },
  );

  // Fail-closed: a malformed FROM line must fail even when another valid FROM exists.
  for (const badFrom of [
    "FROM debian:trixie\nFROM\n",
    "FROM debian:trixie\nFROM fedora:44 extra-token\n",
    "FROM debian:trixie\nFROM --platform fedora:44\n",
    "FROM debian:trixie\nFROM fedora:44 AS\n",
  ]) {
    await withTempRepo(
      {
        "packaging/containers/bad.Dockerfile": badFrom,
        ".github/workflows/ci.yml": 'node-version: "24"\n',
      },
      (root) => {
        assert.throws(
          () => extractTargets(root),
          (err) => err instanceof EolCheckError && err.code === "INVALID_DOCKERFILE_FROM",
        );
      },
    );
  }
});

test("handles HTTP errors, oversized bodies, non-array JSON, malformed eol fields, and missing cycles", async () => {
  await assert.rejects(
    () =>
      fetchProductReleases("fedora", {
        fetchImpl: mockJsonFetch({
          "https://endoflife.date/api/fedora.json": () => new Response("server down", { status: 503 }),
        }),
      }),
    (err) => err instanceof EolCheckError && err.code === "HTTP_ERROR" && /HTTP 503/.test(err.message),
  );

  await assert.rejects(
    () =>
      fetchProductReleases("fedora", {
        maxBytes: 64,
        fetchImpl: mockJsonFetch({
          "https://endoflife.date/api/fedora.json": () =>
            new Response("[" + " ".repeat(200) + "]", { status: 200 }),
        }),
      }),
    (err) => err instanceof EolCheckError && err.code === "RESPONSE_TOO_LARGE" && MAX_RESPONSE_BYTES > 64,
  );

  for (const badPayload of [{ cycle: "44" }, [], "not-an-array", [null], [{ noCycle: true }]]) {
    await assert.rejects(
      () =>
        fetchProductReleases("fedora", {
          fetchImpl: mockJsonFetch({
            "https://endoflife.date/api/fedora.json": () => jsonResponse(badPayload),
          }),
        }),
      (err) => err instanceof EolCheckError && err.code === "INVALID_API_PAYLOAD",
    );
  }

  assert.throws(
    () =>
      evaluateTargets(
        [parseContainerImage("FROM fedora:99", "packaging/containers/fedora.Dockerfile", 1)],
        new Map([["fedora", [{ cycle: "44", eol: "2027-06-02" }]]]),
        { now: "2026-11-19", warnDays: 60 },
      ),
    (err) => err instanceof EolCheckError && err.code === "UNKNOWN_RELEASE_CYCLE" && /44|99/.test(err.message),
  );

  assert.throws(
    () =>
      evaluateTargets(
        [parseContainerImage("FROM fedora:44", "packaging/containers/fedora.Dockerfile", 1)],
        new Map([["fedora", [{ cycle: "44", eol: "2027-02-30" }]]]),
        { now: "2026-11-19", warnDays: 60 },
      ),
    (err) => err instanceof EolCheckError && err.code === "INVALID_EOL_FIELD",
  );

  assert.throws(
    () => parseUtcDate("2026-02-29"),
    (err) => err instanceof EolCheckError && err.code === "INVALID_DATE",
  );
});

test("sanitizes backslash, control, ANSI escape, newline, and Bidi characters in log output", () => {
  assert.equal(sanitizeForLog("a\\b\x1b"), "a\\\\b\\u001b");
  assert.notEqual(sanitizeForLog("\\u001b"), sanitizeForLog("\x1b"));

  const dirty = "trixie\x1b[31m\n::error::spoof\u202eevil\u0000";
  const cleaned = sanitizeForLog(dirty);
  assert.ok(!cleaned.includes("\x1b"));
  assert.ok(!cleaned.includes("\n"));
  assert.ok(!cleaned.includes("\u202e"));
  assert.ok(!cleaned.includes("\u0000"));
  assert.ok(cleaned.includes("\\u001b"));
  assert.ok(cleaned.includes("\\u000a"));
  assert.ok(cleaned.includes("\\u202e"));
});

test("CLI --extract runs offline and CLI live mode sets non-zero exit code on warning", async () => {
  await withTempRepo(
    {
      "packaging/containers/arch.Dockerfile": `FROM archlinux:latest@sha256:${DIGEST_A}\n`,
      "packaging/containers/debian.Dockerfile": `FROM debian:trixie@sha256:${DIGEST_B}\n`,
      "packaging/containers/fedora.Dockerfile": `FROM fedora:43@sha256:${DIGEST_C}\n`,
      "packaging/containers/flatpak.Dockerfile": `FROM ghcr.io/flathub-infra/flatpak-github-actions:kde-6.11@sha256:${DIGEST_D}\n`,
      ".github/workflows/ci.yml": `jobs:\n  a:\n    steps:\n      - uses: actions/setup-node@0\n        with:\n          node-version: "24"\n`,
    },
    async (root) => {
      const out = [];
      const err = [];
      const extractCode = await runCli(["--extract", "--root", root], {
        stdout: (s) => out.push(s),
        stderr: (s) => err.push(s),
        fetchImpl: async () => {
          throw new Error("network must not be called in --extract mode");
        },
      });
      assert.equal(extractCode, 0);
      assert.equal(err.length, 0);
      const outText = out.join("\n").toLowerCase();
      assert.ok(outText.includes("debian") && outText.includes("trixie"));
      assert.ok(out.join("\n").includes("flatpak.Dockerfile"));

      const warnOut = [];
      const warnErr = [];
      const liveCode = await runCli(["--root", root, "--now", "2026-11-18"], {
        stdout: (s) => warnOut.push(s),
        stderr: (s) => warnErr.push(s),
        fetchImpl: mockJsonFetch({
          "https://endoflife.date/api/debian.json": () =>
            jsonResponse([
              { cycle: "13", codename: "Trixie", eol: "2028-08-09", extendedSupport: "2030-06-30" },
            ]),
          "https://endoflife.date/api/fedora.json": () =>
            jsonResponse([{ cycle: "43", eol: "2026-12-01" }]),
          "https://endoflife.date/api/nodejs.json": () =>
            jsonResponse([{ cycle: "24", eol: "2028-04-30" }]),
        }),
      });
      assert.equal(liveCode, 1);
      const errText = warnErr.join("\n").toLowerCase();
      assert.ok(errText.includes("fedora 43") && errText.includes("13 days"));

      const aliasCode = await runCli(["--offline-parse-only", "--root", root], {
        stdout: () => {},
        stderr: (s) => err.push(s),
        fetchImpl: async () => {
          throw new Error("network must not be called in --offline-parse-only mode");
        },
      });
      assert.equal(aliasCode, 0);

      const badFlagErr = [];
      const usageCode = await runCli(["--unknown-flag"], {
        stdout: () => {},
        stderr: (s) => badFlagErr.push(s),
      });
      assert.equal(usageCode, 2);
      assert.match(badFlagErr.join("\n"), /usage:/i);
    },
  );
});

test("recovers from transient HTTP 503 on retry and rejects oversized Content-Length immediately", async () => {
  let attempts = 0;
  const recovered = await fetchProductReleases("fedora", {
    retries: 1,
    retryDelayMs: 0,
    fetchImpl: mockJsonFetch({
      "https://endoflife.date/api/fedora.json": () => {
        attempts += 1;
        if (attempts === 1) return new Response("bad gateway", { status: 503 });
        return jsonResponse([{ cycle: "44", eol: "2027-06-02" }]);
      },
    }),
  });
  assert.equal(attempts, 2);
  assert.equal(recovered[0].cycle, "44");

  await assert.rejects(
    () =>
      fetchProductReleases("fedora", {
        maxBytes: 128,
        fetchImpl: mockJsonFetch({
          "https://endoflife.date/api/fedora.json": () =>
            new Response("[]", { status: 200, headers: { "content-length": "999999" } }),
        }),
      }),
    (err) => err instanceof EolCheckError && err.code === "RESPONSE_TOO_LARGE",
  );
});

test("parses pathological repeated inputs in linear time without backtracking", async () => {
  const start = performance.now();
  assert.throws(
    () => parseContainerImage("debian:trixie" + "-slim".repeat(5000) + "!"),
    (err) => err instanceof EolCheckError && err.code === "INVALID_IMAGE_TAG",
  );
  assert.throws(
    () => parseContainerImage("FROM " + "--platform=linux/amd64 ".repeat(5000) + "extra bad"),
    (err) => err instanceof EolCheckError && err.code === "INVALID_DOCKERFILE_FROM",
  );
  await withTempRepo(
    {
      "packaging/containers/arch.Dockerfile": "FROM archlinux:latest\n",
      ".github/workflows/ci.yml": "node-version: " + "24 ".repeat(5000) + "!\n",
    },
    (root) => {
      assert.throws(
        () => extractTargets(root),
        (err) => err instanceof EolCheckError && err.code === "INVALID_NODE_VERSION",
      );
    },
  );
  assert.ok(performance.now() - start < 1000);
});

test("extracts flake.nix nixpkgs across Nix attrset forms while ignoring comments, indented strings, and follows", async () => {
  const validCases = [
    {
      label: "flat inside inputs",
      nix: `{
  # inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  /* inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11"; */
  inputs = {
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  };
  outputs = { self, nixpkgs }: {
    script = ''
      inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
      echo ''\${args[@]}
    '';
  };
}
`,
      wantCycle: "26.11",
    },
    {
      label: "nested nixpkgs block with -small",
      nix: `{
  inputs = {
    nixpkgs = {
      url = "github:NixOS/nixpkgs/nixos-26.05-small";
    };
  };
}
`,
      wantCycle: "26.05",
    },
    {
      label: "top-level dotted attribute",
      nix: `{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-27.05";
}
`,
      wantCycle: "27.05",
    },
  ];

  for (const tc of validCases) {
    await withTempRepo({ "flake.nix": tc.nix }, (root) => {
      const target = extractNixTarget(root);
      assert.equal(target.kind, "eol", tc.label);
      assert.equal(target.product, "nixos", tc.label);
      assert.equal(target.matchBy, "cycle", tc.label);
      assert.equal(target.cycle, tc.wantCycle, tc.label);
      assert.equal(target.source, "flake.nix", tc.label);
    });
  }

  // Absent flake.nix returns null without breaking container-only fixtures.
  await withTempRepo({}, (root) => {
    assert.equal(extractNixTarget(root), null);
  });

  // NixOS 60-day boundary warning and passing check using live API schema shape.
  const nixTarget = parseNixpkgsUrl("github:NixOS/nixpkgs/nixos-26.11");
  const releases = new Map([
    ["nixos", [{ cycle: "26.11", codename: "Zokor", releaseDate: "2026-12-03", eol: "2027-06-30", lts: false }]],
  ]);
  const warnReport = evaluateTargets([nixTarget], releases, { now: "2027-05-01", warnDays: 60 });
  assert.equal(warnReport.ok, false);
  assert.equal(warnReport.failures[0].status, "warning");
  assert.equal(warnReport.failures[0].daysRemaining, 60);
  assert.ok(warnReport.failures[0].message.includes("nixos 26.11 (Zokor) [flake.nix]"));

  const okReport = evaluateTargets([nixTarget], releases, { now: "2027-04-30", warnDays: 60 });
  assert.equal(okReport.ok, true);
  assert.equal(okReport.results[0].daysRemaining, 61);
});

test("rejects moving, pinned-by-query, malformed, missing, duplicate, and unterminated flake.nix nixpkgs entries", async () => {
  for (const moving of [
    "github:NixOS/nixpkgs/nixos-unstable",
    "github:NixOS/nixpkgs/nixos-unstable-small",
    "github:NixOS/nixpkgs/nixpkgs-unstable",
    "github:NixOS/nixpkgs/master",
  ]) {
    assert.throws(
      () => parseNixpkgsUrl(moving),
      (err) => err instanceof EolCheckError && err.code === "MOVING_NIXPKGS_REF",
    );
  }

  for (const invalid of [
    "",
    "github:NixOS/nixpkgs/nixos-26.11?rev=0123456789abcdef",
    "github:NixOS/nixpkgs/0123456789abcdef",
    "github:NixOS/nixpkgs/nixos-26.13",
    "github:other/nixpkgs/nixos-26.11",
    "https://github.com/NixOS/nixpkgs/archive/nixos-26.11.tar.gz",
  ]) {
    assert.throws(
      () => parseNixpkgsUrl(invalid),
      (err) => err instanceof EolCheckError && err.code === "INVALID_NIXPKGS_REF",
    );
  }

  const badFlakes = [
    {
      label: "missing nixpkgs.url",
      nix: `{ inputs = { rust-overlay.url = "github:oxalica/rust-overlay"; }; }\n`,
      code: "MISSING_NIXPKGS_URL",
    },
    {
      label: "duplicate nixpkgs.url",
      nix: `{ inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11"; inputs = { nixpkgs = { url = "github:NixOS/nixpkgs/nixos-26.05"; }; }; }\n`,
      code: "DUPLICATE_NIXPKGS_URL",
    },
    {
      label: "interpolated nixpkgs.url",
      nix: `{ inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-\${ver}"; }\n`,
      code: "INVALID_NIXPKGS_REF",
    },
    {
      label: "indented string nixpkgs.url",
      nix: `{ inputs.nixpkgs.url = ''github:NixOS/nixpkgs/nixos-26.11''; }\n`,
      code: "INVALID_NIXPKGS_REF",
    },
    {
      label: "unterminated block comment",
      nix: `{ /* unclosed\n  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11"; }\n`,
      code: "INVALID_NIXPKGS_REF",
    },
    {
      label: "unterminated string",
      nix: `{ inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11 }\n`,
      code: "INVALID_NIXPKGS_REF",
    },
    {
      label: "unterminated indented string",
      nix: `{ outputs = { ... }: { s = ''oops; }; inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11"; }\n`,
      code: "INVALID_NIXPKGS_REF",
    },
  ];

  for (const tc of badFlakes) {
    await withTempRepo({ "flake.nix": tc.nix }, (root) => {
      assert.throws(
        () => extractNixTarget(root),
        (err) => err instanceof EolCheckError && err.code === tc.code,
        tc.label,
      );
    });
  }
});

test("handles nested Nix string interpolations, indented backslash escapes, let..in scopes, and quoted attr segments", async () => {
  const validCases = [
    {
      label: "indented string containing interpolation with double-quoted ''",
      nix: `{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  outputs = _: { text = ''\${"''"}''; };
}
`,
      wantCycle: "26.11",
    },
    {
      label: "double-quoted string containing nested quoted interpolation and }",
      nix: `{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  outputs = _: { text = "a\${"b}c"}d"; };
}
`,
      wantCycle: "26.11",
    },
    {
      label: "indented string with backslash-escaped single quote before closing delimiter",
      nix: `{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  outputs = _: { text = ''a''\\'''; };
}
`,
      wantCycle: "26.11",
    },
    {
      label: "let..in local inputs binding inside outputs does not collide with flake inputs",
      nix: `{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  outputs = _: let
    unused = null;
    inputs = {
      nixpkgs.url = "github:NixOS/nixpkgs/nixos-27.05";
    };
  in {};
}
`,
      wantCycle: "26.11",
    },
    {
      label: "quoted nixpkgs attribute segment takes precedence over local let binding",
      nix: `{
  inputs."nixpkgs".url = "github:NixOS/nixpkgs/nixos-26.11";
  outputs = _: let
    unused = null;
    inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.05";
  in {};
}
`,
      wantCycle: "26.11",
    },
  ];

  for (const tc of validCases) {
    await withTempRepo({ "flake.nix": tc.nix }, (root) => {
      const target = extractNixTarget(root);
      assert.equal(target.cycle, tc.wantCycle, tc.label);
      assert.equal(target.product, "nixos", tc.label);
    });
  }

  // Dynamic/interpolated attribute segment under inputs must fail closed.
  await withTempRepo(
    {
      "flake.nix": `{
  inputs."\${name}".url = "github:NixOS/nixpkgs/nixos-26.11";
}
`,
    },
    (root) => {
      assert.throws(
        () => extractNixTarget(root),
        (err) => err instanceof EolCheckError && err.code === "INVALID_NIXPKGS_REF",
      );
    },
  );
  // Unterminated interpolation inside an indented string must fail closed.
  await withTempRepo(
    {
      "flake.nix": `{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  outputs = _: { text = ''\${"unclosed''"; };
}
`,
    },
    (root) => {
      assert.throws(
        () => extractNixTarget(root),
        (err) => err instanceof EolCheckError && err.code === "INVALID_NIXPKGS_REF",
      );
    },
  );
});

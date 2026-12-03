// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// node --test server/tools/test-deploy-triggers.mjs
//
// Verifies that .github/workflows/deploy.yml only triggers Cloudflare Worker
// deploys on deployable Worker inputs (src/**, wrangler.jsonc, tsconfig.json),
// skips devDependency/test/doc-only updates that would otherwise block the
// cloudflare environment queue, and fails loudly if any Worker adds runtime
// dependencies without re-evaluating lockfile triggers (#706).

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import test from "node:test";

const root = new URL("../../", import.meta.url);
const read = (rel) => readFileSync(new URL(rel, root), "utf8");

const WORKERS = [
  { dir: "rendezvous-worker", target: "rendezvous" },
  { dir: "relay-worker", target: "relay" },
  { dir: "mail-worker", target: "mail" },
];

function extractPushPaths(workflow) {
  const match = workflow.match(/\n\s+paths:\n((?:\s+-\s+.+\n)+)/);
  assert.ok(match, "deploy.yml must define on.push.paths");
  return match[1]
    .trim()
    .split("\n")
    .map((line) => line.replace(/^\s*-\s*/, "").trim());
}

function extractAwkScript(workflow) {
  const match = workflow.match(/list=\$\(printf '%s\\n' "\$files" \| awk '([\s\S]*?)'\)/);
  assert.ok(match, "deploy.yml must define the targets awk script");
  return match[1];
}

function runDeployAwk(awkScript, paths) {
  const stdout = execFileSync("awk", [awkScript], {
    input: `${paths.join("\n")}\n`,
    encoding: "utf8",
  });
  return JSON.parse(stdout.trim()).sort();
}

test("Cloudflare Workers declare zero runtime dependencies (#706)", () => {
  for (const { dir } of WORKERS) {
    const pkg = JSON.parse(read(`server/${dir}/package.json`));
    const runtimeDeps = Object.keys(pkg.dependencies || {});
    assert.deepEqual(
      runtimeDeps,
      [],
      `server/${dir}/package.json gained runtime dependencies (${runtimeDeps.join(", ")}); ` +
        "update .github/workflows/deploy.yml to deploy on package-lock.json changes",
    );
  }
});

test("deploy.yml push paths exclude devDependencies, tests, and docs for every Worker (#706)", () => {
  const paths = extractPushPaths(read(".github/workflows/deploy.yml"));
  for (const { dir } of WORKERS) {
    assert.ok(
      !paths.includes(`server/${dir}/**`),
      `on.push.paths must not use broad server/${dir}/**`,
    );
    assert.ok(paths.includes(`server/${dir}/src/**`), `missing server/${dir}/src/**`);
    assert.ok(
      paths.includes(`server/${dir}/wrangler.jsonc`),
      `missing server/${dir}/wrangler.jsonc`,
    );
    assert.ok(
      paths.includes(`server/${dir}/tsconfig.json`),
      `missing server/${dir}/tsconfig.json`,
    );
  }
  assert.ok(paths.includes("site/public/**"));
  assert.ok(paths.includes("site/functions/**"));
  assert.ok(paths.includes("site/tools/build.mjs"));
  assert.ok(paths.includes("site/wrangler.toml"));
  assert.ok(paths.includes("server/tools/probe.mjs"));
  assert.ok(paths.includes("server/tools/tls-audit.mjs"));
});

test("deploy.yml targets awk selects exact targets for deployable files and skips non-runtime edits (#706)", () => {
  const workflow = read(".github/workflows/deploy.yml");
  const awkScript = extractAwkScript(workflow);

  for (const { dir, target } of WORKERS) {
    // Deployable Worker inputs must trigger that exact Worker.
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/src/index.ts`]), [target]);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/src/nested/helper.ts`]), [target]);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/wrangler.jsonc`]), [target]);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/tsconfig.json`]), [target]);

    // Non-deployable files (Dependabot devDeps, tests, READMEs) must produce [].
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/package.json`]), []);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/package-lock.json`]), []);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/README.md`]), []);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/test/unit.test.ts`]), []);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/tsconfig.test.json`]), []);
    assert.deepEqual(runDeployAwk(awkScript, [`server/${dir}/.gitignore`]), []);
  }

  // Site and probe/TLS-audit triggers stay intact.
  assert.deepEqual(runDeployAwk(awkScript, ["site/public/index.html"]), ["site"]);
  assert.deepEqual(runDeployAwk(awkScript, ["site/functions/_middleware.js"]), ["site"]);
  assert.deepEqual(runDeployAwk(awkScript, ["site/tools/build.mjs"]), ["site"]);
  assert.deepEqual(runDeployAwk(awkScript, ["site/wrangler.toml"]), ["site"]);
  assert.deepEqual(runDeployAwk(awkScript, ["server/tools/probe.mjs"]), [
    "relay",
    "rendezvous",
    "site",
  ]);
  assert.deepEqual(runDeployAwk(awkScript, ["server/tools/tls-audit.mjs"]), [
    "relay",
    "rendezvous",
    "site",
  ]);

  // workflow_dispatch target mapping and unknown-base fallback must match the awk rules.
  const dispatchCases = {
    site: "site/public/",
    rendezvous: "server/rendezvous-worker/src/",
    relay: "server/relay-worker/src/",
    mail: "server/mail-worker/src/",
  };
  for (const [target, sentinel] of Object.entries(dispatchCases)) {
    assert.ok(
      workflow.includes(`${target}) echo ${sentinel} ;;`),
      `workflow_dispatch case for ${target} must emit ${sentinel}`,
    );
    assert.deepEqual(runDeployAwk(awkScript, [sentinel]), [target]);
  }
  assert.deepEqual(runDeployAwk(awkScript, Object.values(dispatchCases)), [
    "mail",
    "relay",
    "rendezvous",
    "site",
  ]);
});

test("ci.yml server and site area filters match deploy.yml-only edits (#706)", () => {
  const ci = read(".github/workflows/ci.yml");
  const sharedMatch = ci.match(/shared='([^']+)'/);
  assert.ok(sharedMatch, "ci.yml must define $shared");
  const shared = sharedMatch[1];

  for (const areaName of ["server", "site"]) {
    const areaMatch = ci.match(new RegExp(`\\[${areaName}\\]="([^"]+)"`));
    assert.ok(areaMatch, `ci.yml must define area[${areaName}]`);
    const pattern = areaMatch[1].replaceAll("$shared", shared);
    // Run the exact grep -qE check used by ci.yml so bash/ERE behavior matches CI.
    execFileSync("grep", ["-qE", pattern], {
      input: ".github/workflows/deploy.yml\n",
      encoding: "utf8",
    });
    // Ensure the pattern is anchored and does not match sibling filenames.
    assert.throws(
      () =>
        execFileSync("grep", ["-qE", pattern], {
          input: ".github/workflows/deploy.yml.bak\n",
          encoding: "utf8",
        }),
      (err) => err && err.status === 1,
    );
  }

  const extraHooks = read(".pre-commit-config-extra.yaml");
  assert.ok(
    extraHooks.includes("node --test server/tools/test-deploy-triggers.mjs"),
    ".pre-commit-config-extra.yaml must mirror test-deploy-triggers.mjs",
  );
});

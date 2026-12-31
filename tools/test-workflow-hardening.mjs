// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "..");
const read = (rel) => fs.readFileSync(path.join(ROOT, rel), "utf8");

function parseJobs(yamlText) {
  const jobsIdx = yamlText.search(/^jobs:\s*$/m);
  assert.ok(jobsIdx >= 0, "workflow must define jobs:");
  const afterJobs = yamlText.slice(jobsIdx).split("\n").slice(1);
  const jobs = new Map();
  let current = null;
  let buf = [];
  for (const line of afterJobs) {
    const m = /^  ([A-Za-z0-9_-]+):\s*$/.exec(line);
    if (m) {
      if (current) jobs.set(current, buf.join("\n"));
      current = m[1];
      buf = [];
    } else if (current) {
      buf.push(line);
    }
  }
  if (current) jobs.set(current, buf.join("\n"));
  return jobs;
}

function stripComments(yamlText) {
  return yamlText
    .split("\n")
    .filter((line) => !/^\s*#/.test(line))
    .join("\n");
}

test("android-release.yml isolates upload keystore in a dedicated sign job with zero checkout/build steps", () => {
  const wf = read(".github/workflows/android-release.yml");
  const jobs = parseJobs(wf);

  const buildJob = jobs.get("build");
  const signJob = jobs.get("sign");
  const uploadJob = jobs.get("upload");
  assert.ok(buildJob, "android-release.yml must define a secret-free build job");
  assert.ok(signJob, "android-release.yml must define an isolated sign job");
  assert.ok(uploadJob, "android-release.yml must define a separate upload job");

  const buildCode = stripComments(buildJob);
  const signCode = stripComments(signJob);
  const uploadCode = stripComments(uploadJob);

  // `build` job: no environment, zero secrets, unsigned release + main ancestry + digest.
  assert.doesNotMatch(buildCode, /^\s*environment:/m);
  assert.doesNotMatch(buildCode, /secrets\.|ANDROID_UPLOAD_|GOOGLE_PLAY_/);
  assert.match(buildCode, /git merge-base --is-ancestor "\$GITHUB_SHA" origin\/main/);
  assert.match(buildCode, /TOTALDROP_UNSIGNED_RELEASE:\s*"1"/);
  assert.match(buildCode, /sha256sum app-release\.aab > SHA256SUMS\.unsigned/);
  assert.match(buildCode, /name:\s*unsigned-play-bundle/);

  // `sign` job: needs build, play-release environment, zero checkout/Flutter/Cargo/Gradle/Play secrets.
  assert.match(signCode, /^\s*needs:\s*build\b/m);
  assert.match(signCode, /^\s*environment:\s*play-release\b/m);
  assert.doesNotMatch(
    signCode,
    /actions\/checkout|flutter-action|\bflutter\b|\brustup\b|\bcargo\b|\bgradle\b|GOOGLE_PLAY_SERVICE_ACCOUNT_JSON/i,
  );
  assert.match(signCode, /actions\/download-artifact@/);
  assert.match(signCode, /name:\s*unsigned-play-bundle/);
  assert.match(signCode, /sha256sum -c SHA256SUMS\.unsigned/);
  assert.match(signCode, /umask 077/);
  assert.match(signCode, /trap 'rm -f "\$RUNNER_TEMP\/upload\.jks"' EXIT/);
  assert.match(signCode, /unset KEYSTORE/);
  assert.match(signCode, /jarsigner -digestalg SHA-256[\s\S]*-storepass:env ANDROID_UPLOAD_PASSWORD/);
  assert.match(
    signCode,
    /jarsigner -verify -strict[\s\S]*-keystore "\$RUNNER_TEMP\/upload\.jks"[\s\S]*-storepass:env ANDROID_UPLOAD_PASSWORD/,
  );
  assert.match(signCode, /keytool -printcert -jarfile unsigned\/app-release\.aab/);
  assert.match(signCode, /actions\/attest-build-provenance@/);
  assert.match(signCode, /name:\s*play-bundle/);

  // `upload` job: needs sign, play-release environment, zero upload keystore secrets or build tools.
  assert.match(uploadCode, /^\s*needs:\s*sign\b/m);
  assert.match(uploadCode, /^\s*environment:\s*play-release\b/m);
  assert.doesNotMatch(
    uploadCode,
    /ANDROID_UPLOAD_|flutter-action|\bflutter\b|\brustup\b|\bcargo\b|\bgradle\b/i,
  );
  assert.match(uploadCode, /name:\s*play-bundle/);
  assert.match(uploadCode, /sha256sum -c SHA256SUMS/);
  assert.match(uploadCode, /--bundle "dist\/TotalDrop-\$\{TAG#android-v\}\.aab"/);

  // Across every job in the workflow, ANDROID_UPLOAD_* may appear only in `sign`.
  for (const [name, body] of jobs.entries()) {
    if (name !== "sign") {
      assert.doesNotMatch(
        stripComments(body),
        /ANDROID_UPLOAD_/,
        `job '${name}' must never reference ANDROID_UPLOAD_*`,
      );
    }
  }

  const gradle = read("app/android/app/build.gradle.kts");
  assert.match(gradle, /System\.getenv\("TOTALDROP_UNSIGNED_RELEASE"\)\s*==\s*"1"/);
});

test("project-board-sync.yml never runs on pull_request or pull_request_target", () => {
  const wf = read(".github/workflows/project-board-sync.yml");
  assert.doesNotMatch(wf, /^\s*pull_request(_target)?:/m);
  assert.match(wf, /^\s*issues:/m);
  assert.match(wf, /^\s*push:/m);
});

test("scorecard.yml restricts both analysis and reconcile jobs to refs/heads/main", () => {
  const wf = read(".github/workflows/scorecard.yml");
  const matches = wf.match(/if:\s*github\.ref == 'refs\/heads\/main'/g) || [];
  assert.equal(matches.length, 2, "both analysis and reconcile jobs must guard refs/heads/main");
});

test("linux-release.yml handles stable package names without tilde under bash -euo pipefail", () => {
  const wf = read(".github/workflows/linux-release.yml");
  assert.match(wf, /shopt -s nullglob/);

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "td-linux-rel-"));
  try {
    fs.writeFileSync(path.join(tmp, "totaldrop_1.0.0-1_amd64.deb"), "deb");
    execFileSync(
      "bash",
      [
        "-euo",
        "pipefail",
        "-c",
        'shopt -s nullglob; for f in *~*; do mv -- "$f" "${f//\\~/.}"; done; sha256sum -- * > SHA256SUMS',
      ],
      { cwd: tmp },
    );
    const sums = fs.readFileSync(path.join(tmp, "SHA256SUMS"), "utf8");
    assert.match(sums, /totaldrop_1\.0\.0-1_amd64\.deb/);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test("core.yml audits fuzz/Cargo.toml with cargo-deny and fuzz.yml pins cargo-fuzz version", () => {
  const core = read(".github/workflows/core.yml");
  assert.match(core, /manifest-path:\s*\.\/fuzz\/Cargo\.toml/);
  assert.match(core, /arguments:\s*--all-features --config \.\/deny\.toml/);

  const fuzz = read(".github/workflows/fuzz.yml");
  assert.match(fuzz, /cargo install cargo-fuzz --version \d+\.\d+\.\d+ --locked/);
});

test("ci.yml secrets job uses pipefail and scans merge commits", () => {
  const ci = read(".github/workflows/ci.yml");
  assert.match(ci, /git -c core\.quotePath=false log -m --format= --name-only -z/);
  assert.match(ci, /--log-opts="--diff-merges=first-parent --text \$RANGE"/);
});

test("zizmor and Trivy scanners are digest-pinned and least-privilege (#940)", () => {
  const ci = read(".github/workflows/ci.yml");
  const agentJob = parseJobs(ci).get("agent-instructions");
  assert.ok(agentJob, "ci.yml must define agent-instructions job");
  assert.match(
    stripComments(agentJob),
    /ghcr\.io\/zizmorcore\/zizmor:\d+\.\d+\.\d+@sha256:[0-9a-f]{64}/,
  );
  assert.match(stripComments(agentJob), /--offline --min-severity medium \.github\/workflows/);

  const scans = read(".github/workflows/security-scans.yml");
  assert.match(stripComments(scans), /^permissions:\s*\{\}/m);
  assert.match(stripComments(scans), /^\s*workflow_call:\s*$/m);
  assert.doesNotMatch(stripComments(scans), /pull_request_target:/);
  assert.match(
    stripComments(scans),
    /ghcr\.io\/aquasecurity\/trivy:\d+\.\d+\.\d+@sha256:[0-9a-f]{64}/,
  );
  assert.match(stripComments(scans), /--ignorefile \.trivyignore\.yaml/);
  assert.match(stripComments(scans), /--include-dev-deps/);
  assert.match(stripComments(scans), /--exit-code 1/);

  const ciJobs = parseJobs(ci);
  const securityJob = ciJobs.get("security");
  assert.ok(securityJob, "ci.yml must define security job");
  assert.match(stripComments(securityJob), /uses:\s*\.\/\.github\/workflows\/security-scans\.yml/);
  assert.match(stripComments(ci), /\[security\]=.*\\\.github\/workflows\//);
  const gateJob = ciJobs.get("gate");
  assert.ok(gateJob, "ci.yml must define gate job");
  assert.match(stripComments(gateJob), /needs:\s*\[[^\]]*\bsecurity\b[^\]]*\]/);
});

test("Android workflows use local SHA-256-pinned setup-flutter action instead of subosito/flutter-action (#978)", () => {
  const action = stripComments(read(".github/actions/setup-flutter/action.yml"));
  assert.doesNotMatch(action, /^\s*uses:/m);
  assert.match(action, /sha256sum -c -/);
  const runIdx = action.indexOf("run: |");
  assert.ok(runIdx >= 0, "setup-flutter action must define run: | block");
  assert.doesNotMatch(action.slice(runIdx), /\$\{\{\s*inputs\./);

  for (const rel of [
    ".github/workflows/android.yml",
    ".github/workflows/android-release.yml",
    ".github/workflows/android-gradle-lockfile.yml",
  ]) {
    const wf = stripComments(read(rel));
    assert.doesNotMatch(wf, /subosito\/flutter-action/);
    assert.match(wf, /uses:\s*\.\/\.github\/actions\/setup-flutter/);
    assert.match(wf, /flutter-version:\s*3\.47\.8/);
    assert.match(wf, /flutter-sha256:\s*[0-9a-f]{64}/);
  }
});

test("linux.yml gates deferred packaging jobs behind full_matrix defaulting to true (#976)", () => {
  const linux = read(".github/workflows/linux.yml");
  const linuxJobs = parseJobs(linux);

  // Fail-safe defaults on both workflow_call and workflow_dispatch.
  const onBlock = linux.slice(linux.search(/^on:\s*$/m), linux.search(/^permissions:\s*$/m));
  for (const trigger of ["workflow_call", "workflow_dispatch"]) {
    const m = new RegExp(`^  ${trigger}:\\n([\\s\\S]*?)(?=^  [a-z_]+:|(?![\\s\\S]))`, "m").exec(onBlock);
    assert.ok(m, `linux.yml must declare ${trigger}`);
    assert.match(m[1], /full_matrix:[\s\S]*?default:\s*true/);
  }

  // Matrix selection uses env (no direct ${{ }} inside run:) and fails safe on unset.
  const scriptsJob = linuxJobs.get("scripts");
  assert.ok(scriptsJob, "linux.yml must define scripts job");
  assert.match(scriptsJob, /outputs:\s*\n\s+package:\s*\$\{\{\s*steps\.matrices\.outputs\.package\s*\}\}/);
  assert.match(scriptsJob, /FULL_MATRIX:\s*\$\{\{\s*inputs\.full_matrix\s*\}\}/);
  assert.match(scriptsJob, /process\.env\.FULL_MATRIX\s*!==\s*"false"/);

  // Full matrix counts remain intact (30 active package builds — arch/riscv64
  // deferred in #999 — plus 8 CLI targets and 2 Flatpak arches).
  const pkgEntries = scriptsJob.match(/\{\s*format:\s*"(arch|deb|rpm|alpine|opensuse|appimage)"/g) || [];
  assert.equal(pkgEntries.length, 30, "full Linux package matrix must retain all 30 active targets (arch/riscv64 deferred in #999)");
  const allCliMatch = /const allCli = \[([\s\S]*?)\];/.exec(scriptsJob);
  assert.ok(allCliMatch, "linux.yml must declare allCli array");
  const cliTargets = allCliMatch[1].match(/"[a-z0-9_]+-unknown-linux-(musl[a-z]*|gnu)"/g) || [];
  assert.equal(cliTargets.length, 8, "allCli must retain all 8 Linux CLI targets");
  assert.equal(new Set(cliTargets).size, 8, "allCli targets must be unique");
  assert.match(allCliMatch[1], /x86_64-unknown-linux-musl/);
  assert.match(allCliMatch[1], /loongarch64-unknown-linux-musl/);

  for (const name of ["package", "cli", "flatpak"]) {
    const body = stripComments(linuxJobs.get(name) || "");
    assert.ok(body, `linux.yml must define ${name} job`);
    assert.match(body, /^\s*needs:\s*\[check,\s*scripts\]/m);
    assert.match(body, /fail-fast:\s*false/);
    assert.match(body, /fromJSON\(needs\.scripts\.outputs\./);
  }
  for (const name of ["nix", "snap"]) {
    const body = stripComments(linuxJobs.get(name) || "");
    assert.ok(body, `linux.yml must define ${name} job`);
    assert.match(body, /^\s*needs:\s*\[check,\s*scripts\]/m);
    assert.match(body, /^\s*if:\s*\$\{\{\s*format\('\{0\}',\s*inputs\.full_matrix\)\s*!=\s*'false'\s*\}\}/m);
  }

  // Release tags explicitly opt into full_matrix: true.
  const release = stripComments(read(".github/workflows/linux-release.yml"));
  const verifyJob = parseJobs(release).get("verify");
  assert.ok(verifyJob, "linux-release.yml must define verify job");
  assert.match(verifyJob, /full_matrix:\s*true/);

  // ci.yml enables full_matrix outside PRs or when deferred recipes / shared scripts change.
  const ci = stripComments(read(".github/workflows/ci.yml"));
  assert.match(ci, /linux_full:\s*\$\{\{\s*steps\.areas\.outputs\.linux_full\s*\}\}/);
  const fullMatch = /\[linux_full\]="([^"]+)"/.exec(ci);
  assert.ok(fullMatch, "ci.yml must define linux_full pattern");
  const fullRe = new RegExp(fullMatch[1]);
  for (const p of [
    "packaging/linux/install.sh",
    "packaging/debian/rules",
    "packaging/debian/control",
    "packaging/rpm/totaldrop.spec",
    "packaging/rpm/totaldrop-opensuse.spec",
    "packaging/arch/PKGBUILD",
    "packaging/alpine/APKBUILD",
    "packaging/appimage/build.sh",
    "packaging/cli/build.sh",
    "packaging/containers/debian.Dockerfile",
    "packaging/flatpak/app.totaldrop.TotalDrop.yml",
    "packaging/snap/snapcraft.yaml",
    "packaging/smoke-package.sh",
    "flake.nix",
    ".github/workflows/linux.yml",
  ]) {
    assert.match(p, fullRe, `linux_full must match ${p}`);
  }
  for (const p of [
    "crates/totaldrop-core/src/lib.rs",
    "linux/src/main.rs",
    "l10n/en.arb",
  ]) {
    assert.doesNotMatch(p, fullRe, `linux_full should stay smoke-only for ${p}`);
  }
  const ciLinux = parseJobs(ci).get("linux");
  assert.ok(ciLinux, "ci.yml must define linux job");
  assert.match(
    ciLinux,
    /full_matrix:\s*\$\{\{\s*github\.event_name\s*!=\s*'pull_request'\s*\|\|\s*needs\.changes\.outputs\.linux_full\s*==\s*'true'\s*\}\}/,
  );
});

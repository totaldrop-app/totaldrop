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

test("android-release.yml isolates upload keystore from Flutter/Gradle build and checks main ancestry", () => {
  const wf = read(".github/workflows/android-release.yml");
  assert.match(wf, /git merge-base --is-ancestor "\$GITHUB_SHA" origin\/main/);

  const buildIdx = wf.indexOf("name: Build the unsigned bundle");
  const signIdx = wf.indexOf("name: Sign the release bundle");
  assert.ok(buildIdx > 0 && signIdx > buildIdx, "unsigned build must precede isolated signing");

  const buildBlock = wf.slice(buildIdx, signIdx);
  assert.match(buildBlock, /TOTALDROP_UNSIGNED_RELEASE:\s*"1"/);
  assert.doesNotMatch(buildBlock, /ANDROID_UPLOAD_KEYSTORE|ANDROID_UPLOAD_PASSWORD/);

  const signBlock = wf.slice(signIdx);
  assert.match(signBlock, /umask 077/);
  assert.match(signBlock, /trap 'rm -f "\$RUNNER_TEMP\/upload\.jks"' EXIT/);
  assert.match(signBlock, /unset KEYSTORE/);
  assert.match(signBlock, /jarsigner -digestalg SHA-256[\s\S]*-storepass:env ANDROID_UPLOAD_PASSWORD/);
  assert.match(
    signBlock,
    /jarsigner -verify -strict[\s\S]*-keystore "\$RUNNER_TEMP\/upload\.jks"[\s\S]*-storepass:env ANDROID_UPLOAD_PASSWORD/,
  );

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

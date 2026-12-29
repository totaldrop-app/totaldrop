// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Roadmap timeline generator, live snapshot fetcher, and offline CI check (#884):
//   node site/tools/roadmap.mjs          check config, snapshot, and generated HTML match (CI, offline)
//   node site/tools/roadmap.mjs --write  regenerate site/public/roadmap/index.html and homepage #roadmap summary
//   node site/tools/roadmap.mjs --fetch  fetch fresh counts/states from GitHub API, write snapshot.json and HTML
//
// Security model:
//   - Human prose (titles, descriptions, labels) comes strictly from reviewed 35-language
//     site/public/i18n/<tag>.json files — never from raw untrusted GitHub titles/bodies.
//   - Live snapshot data contains only whitelisted status enums, non-negative integers,
//     validated semver tags, ISO UTC timestamps, and integer issue/PR numbers across
//     known totaldrop-app repositories.
//   - Visitors' browsers talk only to totaldrop.app (/roadmap/live.json, same-origin),
//     never to api.github.com.
//   - --fetch optionally reads GITHUB_TOKEN / PROJECT_BOARD_DISPATCH_TOKEN (higher rate
//     limit & Project #1 counts) and never prints token values.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { assetRef } from "./asset-versions.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
export const CONFIG_PATH = join(root, "site", "roadmap", "config.json");
export const SNAPSHOT_PATH = join(root, "site", "public", "roadmap", "snapshot.json");
export const ROADMAP_PAGE = join(root, "site", "public", "roadmap", "index.html");
export const HOME_PAGE = join(root, "site", "public", "index.html");
export const VERSIONS_PATH = join(root, "versions.json");
export const EN_I18N_PATH = join(root, "site", "public", "i18n", "en.json");

const API = "https://api.github.com";
const GRAPHQL = "https://api.github.com/graphql";
const ISO_UTC_RE = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/;
const REPO_RE = /^(?:\.github|[a-z0-9][a-z0-9._-]{0,63})$/;
const SEMVER_RE = /^\d+\.\d+\.\d+(?:-[a-z0-9]+(?:\.[a-z0-9]+)*)?$/;
const PRIMARY_LINK_ISSUE_RE = /\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?):?\s+(?:(?:totaldrop-app\/)?([a-z0-9._-]+)#(\d{1,9})|#(\d{1,9}))\b/gi;
const FALLBACK_LINK_ISSUE_RE = /\b(?:refs?|part\s+of):?\s+(?:(?:totaldrop-app\/)?([a-z0-9._-]+)#(\d{1,9})|#(\d{1,9}))\b/gi;
const TITLE_PAREN_RE = /\(([^()]*#\d+[^()]*)\)/g;
const PAREN_ISSUE_RE = /(?:(?:totaldrop-app\/)?([a-z0-9._-]+))?#(\d{1,9})\b/gi;

export const ALLOWED_ITEM_STATUSES = new Set([
  "done",
  "in_review",
  "in_progress",
  "planned",
  "not_planned",
]);

export const ALLOWED_PLATFORM_STATUSES = new Set([
  "prod",
  "beta",
  "closed_beta",
  "in_review",
  "in_progress",
  "split",
  "planned",
  "hold",
]);

export const ALLOWED_ISSUE_STATES = new Set(["open", "closed"]);
export const ALLOWED_PR_STATES = new Set(["ready", "draft", "merged"]);
export const ALLOWED_PR_REVIEWS = new Set(["approved", "changes_requested", "review_required", "none"]);

export const esc = (s) =>
  String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function isNonNegInt(v) {
  return typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= 1_000_000;
}

function isPosInt(v) {
  return typeof v === "number" && Number.isInteger(v) && v > 0 && v <= 1_000_000;
}

export function allowedReposFromConfig(config) {
  const repos = new Set([config.main_repo, ".github", "totaldrop-ios-tvos", "totaldrop-cli-bsd", "totaldrop-formal-fuzz", "totaldrop-web-wasm"]);
  for (const p of config.platforms || []) repos.add(p.repo);
  for (const ph of config.phases || []) {
    for (const it of ph.items || []) {
      if (it.tracking_repo) repos.add(it.tracking_repo);
      for (const iss of it.issues || []) repos.add(iss.repo);
    }
  }
  for (const np of config.not_planned || []) {
    for (const iss of np.issues || []) repos.add(iss.repo);
  }
  return repos;
}

function isValidIsoUtc(val) {
  if (typeof val !== "string" || !ISO_UTC_RE.test(val)) return false;
  const y = Number(val.slice(0, 4));
  const mo = Number(val.slice(5, 7));
  const d = Number(val.slice(8, 10));
  const h = Number(val.slice(11, 13));
  const mi = Number(val.slice(14, 16));
  const s = Number(val.slice(17, 19));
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

export function validateSnapshot(snap, config) {
  const errors = [];
  if (!snap || typeof snap !== "object" || Array.isArray(snap)) {
    return ["snapshot must be a JSON object"];
  }
  if (snap.schema !== 1) errors.push(`schema must be 1, got ${JSON.stringify(snap.schema)}`);
  if (!isValidIsoUtc(snap.generated_at)) {
    errors.push(`generated_at must be a valid UTC ISO-8601 timestamp (YYYY-MM-DDTHH:MM:SSZ), got ${JSON.stringify(snap.generated_at)}`);
  }

  const allowedRepos = allowedReposFromConfig(config);
  const allowedItemIds = new Set();
  for (const ph of config.phases || []) {
    for (const it of ph.items || []) allowedItemIds.add(it.id);
  }
  const allowedPlatformIds = new Set((config.platforms || []).map((p) => p.id));

  // versions
  if (!snap.versions || typeof snap.versions !== "object" || Array.isArray(snap.versions)) {
    errors.push("versions must be an object");
  } else {
    for (const k of ["core", "android", "linux", "server"]) {
      if (typeof snap.versions[k] !== "string" || !SEMVER_RE.test(snap.versions[k])) {
        errors.push(`versions.${k} must be a valid semver string`);
      }
    }
    if (snap.versions.android_build !== undefined && !isPosInt(snap.versions.android_build)) {
      errors.push("versions.android_build must be a positive integer");
    }
  }

  // kanban
  if (!snap.kanban || typeof snap.kanban !== "object" || Array.isArray(snap.kanban)) {
    errors.push("kanban must be an object");
  } else {
    for (const k of ["total", "done", "in_review", "in_progress", "backlog"]) {
      if (!isNonNegInt(snap.kanban[k])) errors.push(`kanban.${k} must be a non-negative integer`);
    }
    if (
      isNonNegInt(snap.kanban.total)
      && isNonNegInt(snap.kanban.done)
      && isNonNegInt(snap.kanban.in_review)
      && isNonNegInt(snap.kanban.in_progress)
      && isNonNegInt(snap.kanban.backlog)
    ) {
      if (snap.kanban.done > snap.kanban.total) {
        errors.push("kanban.done cannot exceed kanban.total");
      } else if (
        snap.kanban.done + snap.kanban.in_review + snap.kanban.in_progress + snap.kanban.backlog
        !== snap.kanban.total
      ) {
        errors.push("kanban status counts must sum to kanban.total");
      }
    }
  }

  // org_prs
  if (!snap.org_prs || typeof snap.org_prs !== "object" || Array.isArray(snap.org_prs)) {
    errors.push("org_prs must be an object");
  } else {
    for (const k of ["ready", "draft"]) {
      if (!isNonNegInt(snap.org_prs[k])) errors.push(`org_prs.${k} must be a non-negative integer`);
    }
  }

  // milestones
  if (!snap.milestones || typeof snap.milestones !== "object" || Array.isArray(snap.milestones)) {
    errors.push("milestones must be an object");
  } else {
    for (const [k, m] of Object.entries(snap.milestones)) {
      if (!/^\d+$/.test(k)) errors.push(`milestones key ${JSON.stringify(k)} must be numeric`);
      if (!m || typeof m !== "object") {
        errors.push(`milestones.${k} must be an object`);
        continue;
      }
      if (!isNonNegInt(m.open)) errors.push(`milestones.${k}.open must be a non-negative integer`);
      if (!isNonNegInt(m.closed)) errors.push(`milestones.${k}.closed must be a non-negative integer`);
      if (!isNonNegInt(m.pct) || m.pct > 100) {
        errors.push(`milestones.${k}.pct must be 0..100`);
      } else if (isNonNegInt(m.open) && isNonNegInt(m.closed)) {
        const total = m.open + m.closed;
        const expected = total > 0 ? Math.round((m.closed / total) * 100) : 0;
        if (m.pct !== expected) {
          errors.push(`milestones.${k}.pct (${m.pct}) does not match rounded ratio (${expected})`);
        }
      }
    }
    const requiredMs = new Set();
    for (const ph of config.phases || []) {
      if (ph.milestone !== null && ph.milestone !== undefined) requiredMs.add(String(ph.milestone));
    }
    for (const row of config.home_summary || []) {
      if (row.milestone !== null && row.milestone !== undefined) requiredMs.add(String(row.milestone));
    }
    for (const msKey of requiredMs) {
      if (!Object.prototype.hasOwnProperty.call(snap.milestones, msKey)) {
        errors.push(`milestones.${msKey} is required by config.json`);
      }
    }
  }

  // items
  if (!snap.items || typeof snap.items !== "object" || Array.isArray(snap.items)) {
    errors.push("items must be an object");
  } else {
    for (const [id, item] of Object.entries(snap.items)) {
      if (!allowedItemIds.has(id)) errors.push(`items.${id} is not defined in config.json`);
      if (!item || typeof item !== "object") {
        errors.push(`items.${id} must be an object`);
        continue;
      }
      if (!ALLOWED_ITEM_STATUSES.has(item.status)) {
        errors.push(`items.${id}.status invalid: ${JSON.stringify(item.status)}`);
      }
      if (!Array.isArray(item.issues)) {
        errors.push(`items.${id}.issues must be an array`);
      } else {
        for (const iss of item.issues) {
          if (!iss || typeof iss !== "object" || !REPO_RE.test(iss.repo || "") || !allowedRepos.has(iss.repo)) {
            errors.push(`items.${id}.issues has disallowed repo: ${JSON.stringify(iss && iss.repo)}`);
          }
          if (!isPosInt(iss && iss.n)) errors.push(`items.${id}.issues has invalid issue number`);
          if (!ALLOWED_ISSUE_STATES.has(iss && iss.state)) errors.push(`items.${id}.issues has invalid state`);
        }
      }
      if (!Array.isArray(item.prs)) {
        errors.push(`items.${id}.prs must be an array`);
      } else {
        for (const pr of item.prs) {
          if (!pr || typeof pr !== "object" || Array.isArray(pr)) {
            errors.push(`items.${id}.prs entry must be an object`);
            continue;
          }
          if (typeof pr.repo !== "string" || !REPO_RE.test(pr.repo) || !allowedRepos.has(pr.repo)) {
            errors.push(`items.${id}.prs has disallowed repo: ${JSON.stringify(pr.repo)}`);
          }
          if (!isPosInt(pr.n)) errors.push(`items.${id}.prs has invalid PR number`);
          if (!ALLOWED_PR_STATES.has(pr.state)) errors.push(`items.${id}.prs has invalid state`);
          if (pr.review !== undefined && !ALLOWED_PR_REVIEWS.has(pr.review)) {
            errors.push(`items.${id}.prs has invalid review state`);
          }
        }
      }
    }
  }

  // platforms
  if (!Array.isArray(snap.platforms)) {
    errors.push("platforms must be an array");
  } else {
    const seen = new Set();
    for (const p of snap.platforms) {
      if (!p || typeof p !== "object") {
        errors.push("platform entry must be an object");
        continue;
      }
      if (!allowedPlatformIds.has(p.id)) errors.push(`platform id not in config: ${JSON.stringify(p.id)}`);
      if (seen.has(p.id)) errors.push(`duplicate platform id: ${p.id}`);
      seen.add(p.id);
      if (!REPO_RE.test(p.repo || "") || !allowedRepos.has(p.repo)) {
        errors.push(`platform ${p.id} has disallowed repo: ${JSON.stringify(p.repo)}`);
      }
      if (!ALLOWED_PLATFORM_STATUSES.has(p.status)) {
        errors.push(`platform ${p.id} has invalid status: ${JSON.stringify(p.status)}`);
      }
      if (p.release !== null && (typeof p.release !== "string" || !SEMVER_RE.test(p.release))) {
        errors.push(`platform ${p.id} has invalid release: ${JSON.stringify(p.release)}`);
      }
      if (!isNonNegInt(p.open_prs)) errors.push(`platform ${p.id}.open_prs must be a non-negative integer`);
      if (!isNonNegInt(p.open_issues)) errors.push(`platform ${p.id}.open_issues must be a non-negative integer`);
    }
  }

  return errors;
}

const PLATFORM_LABELS = {
  linux: "Linux",
  android: "Android",
  windows: "Windows",
  macos: "macOS",
  ios: "iOS",
  steam_deck: "Steam Deck",
};

function txt(enDict, key) {
  if (typeof enDict[key] !== "string" || enDict[key] === "") {
    throw new Error(`en.json missing required key: ${key}`);
  }
  return enDict[key];
}

function formatUtcDate(iso) {
  return `${iso.slice(0, 10)} UTC`;
}

function renderPlatformLabel(platforms, enDict) {
  if (platforms.length === 1 && platforms[0] === "all") {
    return `<span class="rm-plat" data-i18n="rm.all">${esc(txt(enDict, "rm.all"))}</span>`;
  }
  const label = platforms.map((p) => PLATFORM_LABELS[p] || p).join(" · ");
  return `<span class="rm-plat">${esc(label)}</span>`;
}

function renderItemCard(itemCfg, snapItem, config, enDict, indent) {
  const status = (snapItem && snapItem.status) || itemCfg.default_status || "planned";
  const statusI18nKey = `rm.state.${status}`;
  const issues = (snapItem && snapItem.issues) || itemCfg.issues.map((i) => ({ ...i, state: status === "done" ? "closed" : "open" }));
  const prs = (snapItem && snapItem.prs) || [];
  const adrs = itemCfg.adrs || [];
  const tags = (itemCfg.filter_tags || []).join(" ");
  const org = config.org;

  const lines = [];
  lines.push(`${indent}<li class="rm-card" data-rm-item="${esc(itemCfg.id)}" data-rm-tags="${esc(tags)}" data-rm-state="${esc(status)}">`);
  lines.push(`${indent}  <div class="rm-card-head">`);
  lines.push(`${indent}    <h3 data-i18n="${esc(itemCfg.id)}.t">${esc(txt(enDict, `${itemCfg.id}.t`))}</h3>`);
  lines.push(`${indent}    <span class="rm-badge" data-rm-badge="${esc(itemCfg.id)}" data-state="${esc(status)}" data-i18n="${esc(statusI18nKey)}">${esc(txt(enDict, statusI18nKey))}</span>`);
  lines.push(`${indent}  </div>`);
  lines.push(`${indent}  <p data-i18n="${esc(itemCfg.id)}.d">${esc(txt(enDict, `${itemCfg.id}.d`))}</p>`);
  if (itemCfg.status_key) {
    lines.push(`${indent}  <p class="rm-status" data-i18n="${esc(itemCfg.status_key)}">${esc(txt(enDict, itemCfg.status_key))}</p>`);
  }
  lines.push(`${indent}  <div class="rm-meta">`);
  lines.push(`${indent}    ${renderPlatformLabel(itemCfg.platforms, enDict)}`);
  const hasRefs = issues.length || prs.length || adrs.length;
  lines.push(`${indent}    <span class="rm-refs"${hasRefs ? "" : " hidden"}>`);
  for (const iss of issues) {
    const label = iss.repo === config.main_repo ? `#${iss.n}` : `${iss.repo.replace(/^totaldrop-/, "")}#${iss.n}`;
    const mark = iss.state === "closed" ? " ✓" : "";
    lines.push(
      `${indent}      <a class="rm-ref rm-issue-ref" data-rm-issue="${esc(iss.repo)}#${iss.n}" data-state="${esc(iss.state)}" href="https://github.com/${esc(org)}/${esc(iss.repo)}/issues/${iss.n}"><span class="visually-hidden" data-i18n="rm.issue">${esc(txt(enDict, "rm.issue"))}</span><bdi dir="ltr">${esc(label)}${mark}</bdi></a>`
    );
  }
  if (prs.length) {
    const shownPrs = prs.slice(0, 3);
    for (const pr of shownPrs) {
      const prLabel = pr.repo === config.main_repo ? `PR #${pr.n}` : `${pr.repo.replace(/^totaldrop-/, "")} PR #${pr.n}`;
      lines.push(
        `${indent}      <a class="rm-ref rm-pr-ref" data-rm-pr="${esc(pr.repo)}#${pr.n}" data-state="${esc(pr.state)}" href="https://github.com/${esc(org)}/${esc(pr.repo)}/pull/${pr.n}"><bdi dir="ltr">${esc(prLabel)}</bdi></a>`
      );
    }
    if (prs.length > 3) {
      const extraRepo = prs[0].repo;
      lines.push(
        `${indent}      <a class="rm-ref rm-pr-ref" data-state="ready" href="https://github.com/${esc(org)}/${esc(extraRepo)}/pulls"><bdi dir="ltr">+${prs.length - 3} PR</bdi></a>`
      );
    }
  }
  for (const adr of adrs) {
    lines.push(
      `${indent}      <a class="rm-ref rm-adr-ref" href="https://github.com/${esc(org)}/totaldrop-core/blob/main/docs/decisions/${esc(adr.path)}"><bdi dir="ltr">ADR ${esc(adr.id)}</bdi></a>`
    );
  }
  lines.push(`${indent}    </span>`);
  lines.push(`${indent}  </div>`);
  lines.push(`${indent}</li>`);
  return lines.join("\n");
}

function renderPhase(phase, config, snapshot, enDict) {
  const mNum = phase.milestone;
  const mData = mNum !== null ? snapshot.milestones[String(mNum)] : null;
  const lines = [];
  lines.push(`        <li class="rm-phase is-${esc(phase.tone)}" id="phase-${esc(phase.id)}" data-rm-phase="${esc(phase.id)}">`);
  lines.push(`          <span class="rm-node" aria-hidden="true"></span>`);
  lines.push(`          <div class="rm-phase-body">`);
  lines.push(`            <header class="rm-phase-head">`);
  lines.push(`              <div class="rm-phase-titles">`);
  lines.push(`                <div class="rm-phase-kicker">`);
  lines.push(`                  <span class="road-state" data-i18n="${esc(phase.state_key)}">${esc(txt(enDict, phase.state_key))}</span>`);
  if (phase.id === "now") {
    lines.push(`                  <span class="rm-here" data-i18n="rm.now.here">${esc(txt(enDict, "rm.now.here"))}</span>`);
  }
  lines.push(`                </div>`);
  lines.push(`                <h2 id="rm-${esc(phase.id)}" data-i18n="${esc(phase.when_key)}">${esc(txt(enDict, phase.when_key))}</h2>`);
  lines.push(`              </div>`);
  if (mData) {
    const total = mData.closed + mData.open;
    lines.push(`              <div class="rm-phase-progress">`);
    lines.push(`                <div class="rm-phase-progress-meta">`);
    lines.push(`                  <a class="rm-ms-link" href="https://github.com/${esc(config.org)}/${esc(config.main_repo)}/milestone/${mNum}"><span data-i18n="rm.milestone">${esc(txt(enDict, "rm.milestone"))}</span> <bdi dir="ltr" data-rm-ms-ratio="${mNum}">${mData.closed} / ${total} · ${mData.pct}%</bdi></a>`);
    lines.push(`                </div>`);
    lines.push(`                <progress class="rm-meter" data-rm-ms-meter="${mNum}" value="${mData.closed}" max="${Math.max(total, 1)}" aria-label="${esc(txt(enDict, phase.when_key))}" data-i18n-label="${esc(phase.when_key)}"></progress>`);
    lines.push(`              </div>`);
  } else if (phase.id === "done") {
    lines.push(`              <div class="rm-phase-tally">`);
    lines.push(`                <bdi dir="ltr" class="rm-num">${phase.items.length}</bdi> <span data-i18n="rm.done.shipped">${esc(txt(enDict, "rm.done.shipped"))}</span>`);
    lines.push(`              </div>`);
  }
  lines.push(`            </header>`);

  const splitAt = phase.collapsible_after || phase.items.length;
  const visible = phase.items.slice(0, splitAt);
  const archived = phase.items.slice(splitAt);

  lines.push(`            <ul class="rm-items" role="list">`);
  for (const itemCfg of visible) {
    lines.push(renderItemCard(itemCfg, snapshot.items[itemCfg.id], config, enDict, "              "));
  }
  lines.push(`            </ul>`);

  if (archived.length) {
    lines.push(`            <details class="rm-archive">`);
    lines.push(`              <summary><span data-i18n="rm.done.showAll">${esc(txt(enDict, "rm.done.showAll"))}</span> <bdi dir="ltr" class="rm-num">(${archived.length})</bdi></summary>`);
    lines.push(`              <ul class="rm-items" role="list">`);
    for (const itemCfg of archived) {
      lines.push(renderItemCard(itemCfg, snapshot.items[itemCfg.id], config, enDict, "                "));
    }
    lines.push(`              </ul>`);
    lines.push(`            </details>`);
  }

  lines.push(`          </div>`);
  lines.push(`        </li>`);
  return lines.join("\n");
}

function renderPlatformMatrix(config, snapshot, enDict) {
  const byId = new Map(snapshot.platforms.map((p) => [p.id, p]));
  const lines = [];
  lines.push(`    <section class="block rm-matrix-block" id="platforms" aria-labelledby="rm-matrix-title">`);
  lines.push(`      <div class="rm-section-head">`);
  lines.push(`        <h2 id="rm-matrix-title" data-i18n="rm.matrix.title">${esc(txt(enDict, "rm.matrix.title"))}</h2>`);
  lines.push(`        <p class="lede" data-i18n="rm.matrix.lede">${esc(txt(enDict, "rm.matrix.lede"))}</p>`);
  lines.push(`      </div>`);
  lines.push(`      <div class="rm-matrix-groups">`);

  for (const grp of config.platform_groups) {
    const members = config.platforms.filter((p) => p.group === grp.id);
    lines.push(`        <div class="rm-matrix-group" data-rm-group="${esc(grp.id)}">`);
    lines.push(`          <h3 data-i18n="${esc(grp.label_key)}">${esc(txt(enDict, grp.label_key))}</h3>`);
    lines.push(`          <table class="req stack rm-matrix">`);
    lines.push(`            <thead>`);
    lines.push(`              <tr>`);
    lines.push(`                <th scope="col" data-i18n="rm.matrix.col.platform">${esc(txt(enDict, "rm.matrix.col.platform"))}</th>`);
    lines.push(`                <th scope="col" data-i18n="rm.matrix.col.status">${esc(txt(enDict, "rm.matrix.col.status"))}</th>`);
    lines.push(`                <th scope="col" data-i18n="rm.matrix.col.release">${esc(txt(enDict, "rm.matrix.col.release"))}</th>`);
    lines.push(`                <th scope="col" data-i18n="rm.matrix.col.prs">${esc(txt(enDict, "rm.matrix.col.prs"))}</th>`);
    lines.push(`                <th scope="col" data-i18n="rm.matrix.col.repo">${esc(txt(enDict, "rm.matrix.col.repo"))}</th>`);
    lines.push(`              </tr>`);
    lines.push(`            </thead>`);
    lines.push(`            <tbody>`);
    for (const p of members) {
      const live = byId.get(p.id) || { status: p.default_status, release: null, open_prs: 0, open_issues: 0 };
      const stKey = `rm.state.${live.status}`;
      const rel = live.release ? live.release : "—";
      lines.push(`              <tr data-rm-plat="${esc(p.id)}" data-rm-tags="${esc(p.filter_tag)}">`);
      lines.push(`                <th scope="row"><span class="rm-plat-name" data-i18n="rm.plat.${esc(p.id)}.name">${esc(txt(enDict, `rm.plat.${p.id}.name`))}</span><span class="rm-plat-stack" data-i18n="rm.plat.${esc(p.id)}.stack">${esc(txt(enDict, `rm.plat.${p.id}.stack`))}</span></th>`);
      lines.push(`                <td><span class="rm-badge" data-rm-plat-status="${esc(p.id)}" data-state="${esc(live.status)}" data-i18n="${esc(stKey)}">${esc(txt(enDict, stKey))}</span></td>`);
      lines.push(`                <td class="rm-cell-num"><bdi dir="ltr" data-rm-plat-release="${esc(p.id)}">${esc(rel)}</bdi></td>`);
      lines.push(`                <td class="rm-cell-num"><a href="https://github.com/${esc(config.org)}/${esc(p.repo)}/pulls"><bdi dir="ltr" data-rm-plat-prs="${esc(p.id)}">${live.open_prs}</bdi></a></td>`);
      lines.push(`                <td class="rm-cell-repo"><a href="https://github.com/${esc(config.org)}/${esc(p.repo)}"><bdi dir="ltr">${esc(p.repo)}</bdi></a></td>`);
      lines.push(`              </tr>`);
    }
    lines.push(`            </tbody>`);
    lines.push(`          </table>`);
    lines.push(`        </div>`);
  }

  lines.push(`      </div>`);
  lines.push(`    </section>`);
  return lines.join("\n");
}

function renderNotPlanned(config, enDict) {
  const lines = [];
  lines.push(`    <section class="block rm-phase is-no rm-scope" id="phase-no" aria-labelledby="rm-no">`);
  lines.push(`      <header class="rm-head">`);
  lines.push(`        <span class="road-state" data-i18n="rm.no.state">${esc(txt(enDict, "rm.no.state"))}</span>`);
  lines.push(`        <h2 id="rm-no" data-i18n="rm.no.when">${esc(txt(enDict, "rm.no.when"))}</h2>`);
  lines.push(`      </header>`);
  lines.push(`      <ul class="rm-items" role="list">`);
  for (const item of config.not_planned) {
    lines.push(`        <li class="rm-card">`);
    lines.push(`          <h3 data-i18n="${esc(item.id)}.t">${esc(txt(enDict, `${item.id}.t`))}</h3>`);
    lines.push(`          <p data-i18n="${esc(item.id)}.d">${esc(txt(enDict, `${item.id}.d`))}</p>`);
    lines.push(`          <div class="rm-meta">`);
    lines.push(`            <span class="rm-refs">`);
    for (const iss of item.issues) {
      lines.push(`              <a class="rm-ref rm-issue-ref" data-state="closed" href="https://github.com/${esc(config.org)}/${esc(iss.repo)}/issues/${iss.n}"><span class="visually-hidden" data-i18n="rm.issue">${esc(txt(enDict, "rm.issue"))}</span><bdi dir="ltr">#${iss.n}</bdi></a>`);
    }
    lines.push(`            </span>`);
    lines.push(`          </div>`);
    lines.push(`        </li>`);
  }
  lines.push(`      </ul>`);
  lines.push(`    </section>`);
  return lines.join("\n");
}

export function renderRoadmapPage(config, snapshot, enDict, refs = null) {
  const stylesHref = refs ? refs.styles : assetRef("styles.css");
  const langHref = refs ? refs.lang : assetRef("lang.js");
  const appHref = refs ? refs.app : assetRef("app.js");

  const k = snapshot.kanban;
  const kanbanPct = k.total > 0 ? Math.round((k.done / k.total) * 100) : 0;
  const v = snapshot.versions;
  const org = config.org;

  const filterButtons = [
    ["all", "rm.filter.all"],
    ["core", "rm.filter.core"],
    ["linux", "rm.filter.linux"],
    ["android", "rm.filter.android"],
    ["windows", "rm.filter.windows"],
    ["apple", "rm.filter.apple"],
    ["edge", "rm.filter.edge"],
    ["cli", "rm.filter.cli"],
  ];

  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${esc(txt(enDict, "meta.roadmap.title"))}</title>
  <meta name="description" content="${esc(txt(enDict, "meta.roadmap.desc"))}">
  <meta name="color-scheme" content="light dark">
  <meta name="text-scale" content="scale">
  <meta name="theme-color" content="#F7F7F5" media="(prefers-color-scheme: light)">
  <meta name="theme-color" content="#0F1116" media="(prefers-color-scheme: dark)">
  <link rel="canonical" href="https://totaldrop.app/roadmap/">
  <meta property="og:title" content="${esc(txt(enDict, "meta.roadmap.title"))}">
  <meta property="og:description" content="${esc(txt(enDict, "meta.roadmap.desc"))}">
  <meta property="og:url" content="https://totaldrop.app/roadmap/">
  <meta property="og:type" content="website">
  <meta property="og:image" content="https://totaldrop.app/social-preview.png">
  <meta property="og:image:type" content="image/png">
  <meta property="og:image:width" content="1280">
  <meta property="og:image:height" content="640">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">
  <link rel="icon" href="/favicon.svg" type="image/svg+xml">
  <link rel="apple-touch-icon" href="/apple-touch-icon.png">
  <link rel="preload" href="/fonts/bricolage-grotesque-latin-800-normal.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="preload" href="/fonts/atkinson-hyperlegible-latin-400-normal.woff2" as="font" type="font/woff2" fetchpriority="low" crossorigin>
  <link rel="stylesheet" href="${esc(stylesHref)}">
  <script src="${esc(langHref)}" data-redirect></script>
</head>
<body data-page="roadmap">
  <a class="skip" href="#main" data-i18n="skip">${esc(txt(enDict, "skip"))}</a>

  <header class="top">
    <a class="brand" href="https://totaldrop.app/" aria-label="${esc(txt(enDict, "nav.home"))}" data-i18n-label="nav.home">
      <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z"/></svg>
      <span>TotalDrop</span>
    </a>
    <nav class="top-nav" aria-label="${esc(txt(enDict, "nav.label"))}" data-i18n-label="nav.label">
      <div class="top-links">
        <a href="https://totaldrop.app/#security" data-i18n="nav.security">${esc(txt(enDict, "nav.security"))}</a>
        <a href="https://totaldrop.app/roadmap/" aria-current="page" data-i18n="foot.roadmap">${esc(txt(enDict, "foot.roadmap"))}</a>
        <a href="https://totaldrop.app/team/" data-i18n="foot.team">${esc(txt(enDict, "foot.team"))}</a>
        <a href="https://totaldrop.app/donate/" data-i18n="foot.donate">${esc(txt(enDict, "foot.donate"))}</a>
        <a href="https://totaldrop.app/brand/" data-i18n="foot.brand">${esc(txt(enDict, "foot.brand"))}</a>
      </div>
      <a class="nav-dl" href="https://download.totaldrop.app/"><svg class="nav-dl-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg><span data-i18n="nav.download">${esc(txt(enDict, "nav.download"))}</span></a>
      <button type="button" class="theme-toggle"><span class="theme-to-dark"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/></svg><span class="visually-hidden" data-i18n="theme.toDark">${esc(txt(enDict, "theme.toDark"))}</span></span><span class="theme-to-light"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg><span class="visually-hidden" data-i18n="theme.toLight">${esc(txt(enDict, "theme.toLight"))}</span></span></button>
      <a class="lang-jump" href="#languages" data-i18n="lang.label">${esc(txt(enDict, "lang.label"))}</a>
      <select class="lang" id="lang-select" aria-label="${esc(txt(enDict, "lang.label"))}" data-i18n-label="lang.label" hidden></select>
      <details class="nav-menu">
        <summary class="nav-menu-btn" aria-label="${esc(txt(enDict, "nav.label"))}" data-i18n-label="nav.label"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16"/></svg></summary>
        <div class="nav-menu-panel">
          <a href="https://totaldrop.app/#security" data-i18n="nav.security">${esc(txt(enDict, "nav.security"))}</a>
          <a href="https://totaldrop.app/roadmap/" aria-current="page" data-i18n="foot.roadmap">${esc(txt(enDict, "foot.roadmap"))}</a>
          <a href="https://totaldrop.app/team/" data-i18n="foot.team">${esc(txt(enDict, "foot.team"))}</a>
          <a href="https://totaldrop.app/donate/" data-i18n="foot.donate">${esc(txt(enDict, "foot.donate"))}</a>
          <a href="https://totaldrop.app/brand/" data-i18n="foot.brand">${esc(txt(enDict, "foot.brand"))}</a>
          <a class="nav-menu-dl" href="https://download.totaldrop.app/" data-i18n="nav.download">${esc(txt(enDict, "nav.download"))}</a>
        </div>
      </details>
    </nav>
  </header>

  <main id="main">
    <section class="dl-hero rm-hero" aria-labelledby="rm-title">
      <p class="eyebrow rm-eyebrow">
        <span data-i18n="rm.eyebrow">${esc(txt(enDict, "rm.eyebrow"))}</span>
        <span class="rm-sep" aria-hidden="true">·</span>
        <span data-i18n="rm.live.label">${esc(txt(enDict, "rm.live.label"))}</span>
        <span class="rm-sep" aria-hidden="true">·</span>
        <time data-rm-live="updated" datetime="${esc(snapshot.generated_at)}" dir="ltr">${esc(formatUtcDate(snapshot.generated_at))}</time>
      </p>
      <h1 id="rm-title" data-i18n="rm.title">${esc(txt(enDict, "rm.title"))}</h1>
      <p class="lede" data-i18n="rm.lede">${esc(txt(enDict, "rm.lede"))}</p>
      <div class="rm-hero-links">
        <a class="rm-link-pill" href="https://github.com/orgs/${esc(org)}/projects/${config.project_number}" data-i18n="rm.open.kanban">${esc(txt(enDict, "rm.open.kanban"))}</a>
        <a class="rm-link-pill" href="https://github.com/${esc(org)}/${esc(config.main_repo)}/milestones" data-i18n="rm.open.milestones">${esc(txt(enDict, "rm.open.milestones"))}</a>
        <a class="rm-link-pill" href="https://github.com/${esc(org)}/${esc(config.main_repo)}/releases.atom" data-i18n="rm.open.rss">${esc(txt(enDict, "rm.open.rss"))}</a>
      </div>
    </section>

    <section class="block rm-overview" aria-labelledby="rm-overview-title">
      <h2 id="rm-overview-title" class="visually-hidden" data-i18n="rm.stat.heading">${esc(txt(enDict, "rm.stat.heading"))}</h2>
      <dl class="rm-stats">
        <div class="rm-stat">
          <dt data-i18n="rm.stat.shipped">${esc(txt(enDict, "rm.stat.shipped"))}</dt>
          <dd class="rm-stat-main"><bdi dir="ltr">Linux <span data-rm-live="ver-linux">${esc(v.linux)}</span></bdi></dd>
          <dd class="rm-stat-sub"><bdi dir="ltr">Android <span data-rm-live="ver-android">${esc(v.android)}</span></bdi></dd>
        </div>
        <div class="rm-stat">
          <dt data-i18n="rm.stat.kanban">${esc(txt(enDict, "rm.stat.kanban"))}</dt>
          <dd class="rm-stat-main"><bdi dir="ltr" data-rm-live="kanban-ratio">${k.done} / ${k.total}</bdi> <span class="rm-stat-pct" data-rm-live="kanban-pct"><bdi dir="ltr">${kanbanPct}%</bdi></span></dd>
          <dd class="rm-stat-meter"><progress class="rm-meter" data-rm-live="kanban-meter" value="${k.done}" max="${Math.max(k.total, 1)}" aria-label="${esc(txt(enDict, "rm.stat.kanban"))}" data-i18n-label="rm.stat.kanban"></progress></dd>
          <dd class="rm-stat-sub"><bdi dir="ltr" data-rm-live="kanban-review">${k.in_review}</bdi> <span data-i18n="rm.state.in_review">${esc(txt(enDict, "rm.state.in_review"))}</span> · <bdi dir="ltr" data-rm-live="kanban-progress">${k.in_progress}</bdi> <span data-i18n="rm.state.in_progress">${esc(txt(enDict, "rm.state.in_progress"))}</span></dd>
        </div>
        <div class="rm-stat">
          <dt data-i18n="rm.stat.prs">${esc(txt(enDict, "rm.stat.prs"))}</dt>
          <dd class="rm-stat-main"><bdi dir="ltr" data-rm-live="prs-ready">${snapshot.org_prs.ready}</bdi> <span class="rm-stat-unit" data-i18n="rm.stat.ready">${esc(txt(enDict, "rm.stat.ready"))}</span></dd>
          <dd class="rm-stat-sub"><bdi dir="ltr" data-rm-live="prs-draft">${snapshot.org_prs.draft}</bdi> <span data-i18n="rm.stat.draft">${esc(txt(enDict, "rm.stat.draft"))}</span></dd>
        </div>
        <div class="rm-stat">
          <dt data-i18n="rm.stat.core">${esc(txt(enDict, "rm.stat.core"))}</dt>
          <dd class="rm-stat-main"><bdi dir="ltr" data-rm-live="ver-core">${esc(v.core)}</bdi></dd>
          <dd class="rm-stat-sub" data-i18n="rm.stat.stage">${esc(txt(enDict, "rm.stat.stage"))}</dd>
        </div>
      </dl>
    </section>

    <section class="block" aria-labelledby="rm-order">
      <h2 id="rm-order" data-i18n="rm.o.title">${esc(txt(enDict, "rm.o.title"))}</h2>
      <ol class="rm-order" role="list">
        <li>
          <h3 data-i18n="rm.o1.t">${esc(txt(enDict, "rm.o1.t"))}</h3>
          <p data-i18n="rm.o1.d">${esc(txt(enDict, "rm.o1.d"))}</p>
        </li>
        <li>
          <h3 data-i18n="rm.o2.t">${esc(txt(enDict, "rm.o2.t"))}</h3>
          <p data-i18n="rm.o2.d">${esc(txt(enDict, "rm.o2.d"))}</p>
        </li>
        <li>
          <h3 data-i18n="rm.o3.t">${esc(txt(enDict, "rm.o3.t"))}</h3>
          <p data-i18n="rm.o3.d">${esc(txt(enDict, "rm.o3.d"))}</p>
        </li>
      </ol>
      <p class="note" data-i18n="rm.o.note">${esc(txt(enDict, "rm.o.note"))}</p>
    </section>

    <section class="block rm-controls" aria-labelledby="rm-controls-title">
      <h2 id="rm-controls-title" class="visually-hidden" data-i18n="rm.nav.label">${esc(txt(enDict, "rm.nav.label"))}</h2>
      <nav class="rm-jump" aria-label="${esc(txt(enDict, "rm.nav.label"))}" data-i18n-label="rm.nav.label">
        <a href="#phase-done" data-i18n="rm.done.state">${esc(txt(enDict, "rm.done.state"))}</a>
        <a class="is-now" href="#phase-now" data-i18n="rm.now.state">${esc(txt(enDict, "rm.now.state"))}</a>
        <a href="#phase-next" data-i18n="rm.next.state">${esc(txt(enDict, "rm.next.state"))}</a>
        <a href="#phase-later" data-i18n="rm.later.state">${esc(txt(enDict, "rm.later.state"))}</a>
        <a href="#phase-v1" data-i18n="rm.v1.state">${esc(txt(enDict, "rm.v1.state"))}</a>
        <a href="#platforms" data-i18n="rm.matrix.nav">${esc(txt(enDict, "rm.matrix.nav"))}</a>
        <a href="#phase-no" data-i18n="rm.no.state">${esc(txt(enDict, "rm.no.state"))}</a>
      </nav>
      <div class="rm-filters" role="group" aria-label="${esc(txt(enDict, "rm.filter.label"))}" data-i18n-label="rm.filter.label" hidden>
${filterButtons.map(([id, key], idx) => `        <button type="button" class="rm-filter-btn" data-rm-filter="${id}" aria-pressed="${idx === 0 ? "true" : "false"}" data-i18n="${key}">${esc(txt(enDict, key))}</button>`).join("\n")}
      </div>
      <p class="visually-hidden" id="rm-filter-live" aria-live="polite"></p>
    </section>

    <section class="block rm-timeline-block" aria-labelledby="rm-timeline-title">
      <h2 id="rm-timeline-title" class="visually-hidden" data-i18n="rm.timeline.heading">${esc(txt(enDict, "rm.timeline.heading"))}</h2>
      <ol class="rm-timeline" role="list">
${config.phases.map((phase) => renderPhase(phase, config, snapshot, enDict)).join("\n")}
      </ol>
    </section>

${renderPlatformMatrix(config, snapshot, enDict)}

${renderNotPlanned(config, enDict)}

    <section class="block" aria-labelledby="rm-help">
      <h2 id="rm-help" class="visually-hidden" data-i18n="rm.issues">${esc(txt(enDict, "rm.issues"))}</h2>
      <div class="actions">
        <a class="btn btn-primary" href="https://totaldrop.app/donate/" data-i18n="rm.cta">${esc(txt(enDict, "rm.cta"))}</a>
        <a class="btn btn-quiet" href="https://github.com/${esc(org)}/${esc(config.main_repo)}/issues/new/choose" data-i18n="rm.issues">${esc(txt(enDict, "rm.issues"))}</a>
        <a class="btn btn-quiet" href="https://github.com/orgs/${esc(org)}/projects/${config.project_number}" data-i18n="rm.open.kanban">${esc(txt(enDict, "rm.open.kanban"))}</a>
      </div>
    </section>
    <div class="rm-state-labels" hidden aria-hidden="true">
${[...new Set([...ALLOWED_ITEM_STATUSES, ...ALLOWED_PLATFORM_STATUSES])].map((st) => `      <span data-i18n="rm.state.${st}">${esc(txt(enDict, `rm.state.${st}`))}</span>`).join("\n")}
    </div>
  </main>

  <footer class="foot">
    <div class="foot-grid">
      <div class="foot-brand">
        <a class="brand" href="https://totaldrop.app/" aria-label="${esc(txt(enDict, "nav.home"))}" data-i18n-label="nav.home">
          <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z"/></svg>
          <span>TotalDrop</span>
        </a>
        <p data-i18n="foot.line">${esc(txt(enDict, "foot.line"))}</p>
      </div>
      <ul class="foot-col" role="list">
        <li><a href="https://download.totaldrop.app/" data-i18n="nav.download">${esc(txt(enDict, "nav.download"))}</a></li>
        <li><a href="https://totaldrop.app/#security" data-i18n="nav.security">${esc(txt(enDict, "nav.security"))}</a></li>
        <li><a href="https://totaldrop.app/roadmap/" data-i18n="foot.roadmap" aria-current="page">${esc(txt(enDict, "foot.roadmap"))}</a></li>
        <li><a href="https://github.com/totaldrop-app/totaldrop/releases.atom" data-i18n="foot.rss">${esc(txt(enDict, "foot.rss"))}</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="https://totaldrop.app/team/" data-i18n="foot.team">${esc(txt(enDict, "foot.team"))}</a></li>
        <li><a href="https://totaldrop.app/brand/" data-i18n="foot.brand">${esc(txt(enDict, "foot.brand"))}</a></li>
        <li><a href="https://totaldrop.app/donate/" data-i18n="foot.donate">${esc(txt(enDict, "foot.donate"))}</a></li>
        <li><a href="https://www.bestpractices.dev/projects/16332">OpenSSF Best Practices</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="https://totaldrop.app/privacy" data-i18n="foot.privacy">${esc(txt(enDict, "foot.privacy"))}</a></li>
        <li><a href="https://github.com/totaldrop-app">GitHub</a></li>
        <li><a href="https://x.com/totaldropapp" rel="me" aria-label="X: @totaldropapp">X</a></li>
        <li><a href="https://www.instagram.com/totaldropapp/" rel="me" aria-label="Instagram: @totaldropapp">Instagram</a></li>
        <li><a href="https://www.threads.com/@totaldropapp" rel="me" aria-label="Threads: @totaldropapp">Threads</a></li>
        <li><a href="mailto:hello@totaldrop.app">hello@totaldrop.app</a></li>
      </ul>
    </div>
  </footer>

  <script src="${esc(appHref)}" defer></script>
</body>
</html>
`;
}

export function renderHomeSummary(config, snapshot, enDict) {
  const lines = [`      <ol class="roadmap" role="list" data-rm-snapshot-at="${esc(snapshot.generated_at)}">`];
  for (const row of config.home_summary) {
    const cls = row.tone === "done" ? ' class="is-done"' : row.tone === "now" ? ' class="is-now"' : "";
    const mData = row.milestone !== null ? snapshot.milestones[String(row.milestone)] : null;
    lines.push(`        <li${cls}>`);
    lines.push(`          <span class="road-state" data-i18n="${esc(row.state_key)}">${esc(txt(enDict, row.state_key))}</span>`);
    lines.push(`          <div class="road-item">`);
    lines.push(`            <h3 data-i18n="${esc(row.text_key)}">${esc(txt(enDict, row.text_key))}</h3>`);
    if (mData && row.tone === "now") {
      const total = mData.closed + mData.open;
      lines.push(`            <div class="road-prog">`);
      lines.push(`              <progress class="rm-meter" data-rm-ms-meter="${row.milestone}" value="${mData.closed}" max="${Math.max(total, 1)}" aria-label="${esc(txt(enDict, row.state_key))}" data-i18n-label="${esc(row.state_key)}"></progress>`);
      lines.push(`              <bdi dir="ltr" class="rm-num" data-rm-ms-ratio="${row.milestone}">${mData.closed} / ${total} · ${mData.pct}%</bdi>`);
      lines.push(`            </div>`);
    }
    lines.push(`          </div>`);
    lines.push(`        </li>`);
  }
  lines.push(`      </ol>`);
  return lines.join("\n");
}

const HOME_START = "<!-- roadmap-summary:start -->";
const HOME_END = "<!-- roadmap-summary:end -->";

export function applyHomeSummary(indexHtml, config, snapshot, enDict) {
  const summary = renderHomeSummary(config, snapshot, enDict);
  const markerRe = /<!-- roadmap-summary:start -->[\s\S]*?<!-- roadmap-summary:end -->/;
  if (markerRe.test(indexHtml)) {
    return indexHtml.replace(markerRe, () => `${HOME_START}\n${summary}\n      ${HOME_END}`);
  }
  const olRe = /      <ol class="roadmap" role="list">[\s\S]*?      <\/ol>/;
  if (!olRe.test(indexHtml)) {
    throw new Error("site/public/index.html: could not locate <ol class=\"roadmap\" role=\"list\">");
  }
  return indexHtml.replace(olRe, () => `      ${HOME_START}\n${summary}\n      ${HOME_END}`);
}

// --- Live GitHub API fetching (--fetch) ----------------------------------

async function ghJson(url, token) {
  const headers = {
    Accept: "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
    "User-Agent": "totaldrop-roadmap-sync/1.0",
  };
  if (token) headers.Authorization = `Bearer ${token}`;
  const res = await fetch(url, { headers });
  if (!res.ok) {
    throw new Error(`GitHub API ${url} returned HTTP ${res.status}`);
  }
  return res.json();
}

export async function ghPaginatedJson(baseUrl, token, { perPage = 100, maxPages = 50, fetcher = ghJson } = {}) {
  const results = [];
  const sep = baseUrl.includes("?") ? "&" : "?";
  for (let page = 1; page <= maxPages; page++) {
    const batch = await fetcher(`${baseUrl}${sep}per_page=${perPage}&page=${page}`, token);
    if (!Array.isArray(batch)) {
      throw new Error(`GitHub API ${baseUrl} expected JSON array on page ${page}`);
    }
    results.push(...batch);
    if (batch.length < perPage) return results;
  }
  throw new Error(`GitHub API ${baseUrl} exceeded ${maxPages} pages; list may be incomplete`);
}

async function ghGraphql(query, variables, token) {
  if (!token) return null;
  const res = await fetch(GRAPHQL, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: "application/vnd.github+json",
      "Content-Type": "application/json",
      "User-Agent": "totaldrop-roadmap-sync/1.0",
    },
    body: JSON.stringify({ query, variables }),
  });
  if (!res.ok) return null;
  const data = await res.json();
  if (data.errors) return null;
  return data.data;
}

export function extractReferencedIssues(repoName, pr) {
  const title = pr.title || "";
  const body = pr.body || "";
  const collect = (pattern, source) => {
    const out = [];
    const seen = new Set();
    pattern.lastIndex = 0;
    let m;
    while ((m = pattern.exec(source)) !== null) {
      const repo = (m[1] || repoName).toLowerCase();
      const n = Number(m[2] || m[3]);
      if (Number.isInteger(n) && n > 0) {
        const ref = `${repo}#${n}`;
        if (!seen.has(ref)) {
          seen.add(ref);
          out.push(ref);
        }
      }
    }
    return out;
  };

  const primary = collect(PRIMARY_LINK_ISSUE_RE, body);
  if (primary.length > 0) return primary;

  const fallback = collect(FALLBACK_LINK_ISSUE_RE, body);
  const seen = new Set(fallback);
  TITLE_PAREN_RE.lastIndex = 0;
  let m;
  while ((m = TITLE_PAREN_RE.exec(title)) !== null) {
    PAREN_ISSUE_RE.lastIndex = 0;
    let im;
    while ((im = PAREN_ISSUE_RE.exec(m[1])) !== null) {
      const repo = (im[1] || repoName).toLowerCase();
      const n = Number(im[2]);
      if (Number.isInteger(n) && n > 0) {
        const ref = `${repo}#${n}`;
        if (!seen.has(ref)) {
          seen.add(ref);
          fallback.push(ref);
        }
      }
    }
  }
  return fallback;
}

const TRUSTED_ASSOCIATIONS = new Set(["OWNER", "MEMBER", "COLLABORATOR"]);

export function isTrustedPrAuthor(pr, expectedRepoFullName = "") {
  if (!pr || typeof pr !== "object") return false;
  const user = pr.user;
  if (!user || typeof user !== "object") return false;
  const userType = typeof user.type === "string" ? user.type.trim().toLowerCase() : "";
  const login = typeof user.login === "string" ? user.login.trim().toLowerCase() : "";
  if (userType === "bot" || login.endsWith("[bot]") || login.startsWith("app/")) return false;
  const assoc = typeof pr.author_association === "string" ? pr.author_association.trim().toUpperCase() : "";
  if (TRUSTED_ASSOCIATIONS.has(assoc)) {
    return userType === "user" && Boolean(login);
  }
  const headFull = pr.head && pr.head.repo && typeof pr.head.repo.full_name === "string"
    ? pr.head.repo.full_name.toLowerCase()
    : "";
  const baseFull = pr.base && pr.base.repo && typeof pr.base.repo.full_name === "string"
    ? pr.base.repo.full_name.toLowerCase()
    : "";
  const expected = expectedRepoFullName ? expectedRepoFullName.toLowerCase() : "";
  const sameRepo = Boolean(headFull && baseFull && headFull === baseFull && (!expected || baseFull === expected));
  return sameRepo && userType === "user" && Boolean(login);
}

export function deriveItemStatus(itemCfg, issues, prs) {
  if (prs.some((p) => p.state === "ready")) return "in_review";
  if (prs.some((p) => p.state === "draft")) return "in_progress";
  if (
    itemCfg.done_when_issues_closed !== false
    && issues.length > 0
    && issues.every((i) => i.state === "closed")
  ) {
    return "done";
  }
  return itemCfg.default_status || "planned";
}

export async function fetchSnapshot(config, existingSnapshot = null) {
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN || "";
  const projectToken = process.env.PROJECT_BOARD_DISPATCH_TOKEN || process.env.ORG_PROJECT_READ_TOKEN || token;
  const org = config.org;
  const mainRepo = config.main_repo;
  const versionsJson = JSON.parse(readFileSync(VERSIONS_PATH, "utf8"));
  const comp = versionsJson.components || {};

  // 1. Milestones from main repo
  const milestonesRaw = await ghPaginatedJson(`${API}/repos/${org}/${mainRepo}/milestones?state=all`, token);
  const milestones = {};
  for (const m of milestonesRaw) {
    const open = Number(m.open_issues) || 0;
    const closed = Number(m.closed_issues) || 0;
    const total = open + closed;
    milestones[String(m.number)] = {
      open,
      closed,
      pct: total > 0 ? Math.round((closed / total) * 100) : 0,
    };
  }

  // 2. Open PRs across active org repositories (maintainer/member or same-repo human authored only)
  const reposRaw = await ghPaginatedJson(`${API}/orgs/${org}/repos?type=public`, token);
  const activeRepos = reposRaw.filter((r) => !r.archived);
  const allowedRepos = allowedReposFromConfig(config);
  const prByIssue = new Map();
  const prsByRepo = new Map();
  const repoPrCounts = new Map();
  const repoOpenIssues = new Map();
  let orgReady = 0;
  let orgDraft = 0;

  for (const r of activeRepos) {
    const prs = await ghPaginatedJson(`${API}/repos/${org}/${r.name}/pulls?state=open`, token);
    let rCount = 0;
    const repoPrList = [];
    const repoAllowed = allowedRepos.has(r.name);
    for (const pr of prs) {
      if (!isTrustedPrAuthor(pr, `${org}/${r.name}`)) continue;
      const st = pr.draft ? "draft" : "ready";
      if (st === "draft") orgDraft++;
      else orgReady++;
      rCount++;
      if (!repoAllowed) continue;
      const entry = { repo: r.name, n: pr.number, state: st };
      repoPrList.push(entry);
      for (const key of extractReferencedIssues(r.name, pr)) {
        if (!prByIssue.has(key)) prByIssue.set(key, []);
        const list = prByIssue.get(key);
        if (!list.some((x) => x.repo === r.name && x.n === pr.number)) {
          list.push(entry);
        }
      }
    }
    prsByRepo.set(r.name, repoPrList);
    repoPrCounts.set(r.name, rCount);
    // GitHub's open_issues_count includes open PRs; subtract total open PRs.
    const rawOpenIssues = Number.isInteger(r.open_issues_count) && r.open_issues_count >= 0
      ? r.open_issues_count
      : 0;
    repoOpenIssues.set(r.name, Math.max(0, rawOpenIssues - prs.length));
  }

  // 3. Tracked issue states for timeline cards
  const issueStateCache = new Map();
  async function getIssueState(repo, n) {
    const k = `${repo}#${n}`;
    if (issueStateCache.has(k)) return issueStateCache.get(k);
    const data = await ghJson(`${API}/repos/${org}/${repo}/issues/${n}`, token);
    const st = data.state === "closed" ? "closed" : "open";
    issueStateCache.set(k, st);
    return st;
  }

  const items = {};
  for (const ph of config.phases) {
    for (const itemCfg of ph.items) {
      const issues = [];
      const linkedPrs = [];
      const seenPr = new Set();
      for (const ref of itemCfg.issues || []) {
        const st = await getIssueState(ref.repo, ref.n);
        issues.push({ repo: ref.repo, n: ref.n, state: st });
        for (const pr of prByIssue.get(`${ref.repo}#${ref.n}`) || []) {
          const pk = `${pr.repo}#${pr.n}`;
          if (!seenPr.has(pk)) {
            seenPr.add(pk);
            linkedPrs.push(pr);
          }
        }
      }
      if (itemCfg.tracking_repo) {
        for (const pr of prsByRepo.get(itemCfg.tracking_repo) || []) {
          const pk = `${pr.repo}#${pr.n}`;
          if (!seenPr.has(pk)) {
            seenPr.add(pk);
            linkedPrs.push(pr);
          }
        }
      }
      linkedPrs.sort((a, b) => a.n - b.n);
      items[itemCfg.id] = {
        status: ph.id === "done" ? "done" : deriveItemStatus(itemCfg, issues, linkedPrs),
        issues,
        prs: linkedPrs,
      };
    }
  }

  // 4. Kanban Project #1 counts (fail closed if token/GraphQL is unavailable or truncated)
  if (!projectToken) {
    throw new Error("Project #1 GraphQL token missing; refusing to stamp stale Kanban counts with a fresh timestamp");
  }
  let kanban;
  {
    const counts = { total: 0, done: 0, in_review: 0, in_progress: 0, backlog: 0 };
    let cursor = null;
    let finished = false;
    for (let page = 0; page < 20; page++) {
      const q = `query($org: String!, $num: Int!, $after: String) {
        organization(login: $org) {
          projectV2(number: $num) {
            items(first: 100, after: $after) {
              pageInfo { hasNextPage endCursor }
              nodes {
                isArchived
                statusField: fieldValueByName(name: "Status") {
                  ... on ProjectV2ItemFieldSingleSelectValue {
                    name
                  }
                }
              }
            }
          }
        }
      }`;
      const data = await ghGraphql(q, { org, num: config.project_number, after: cursor }, projectToken);
      const conn = data && data.organization && data.organization.projectV2 && data.organization.projectV2.items;
      if (!conn) {
        throw new Error("Project #1 GraphQL query returned empty or failed response");
      }
      for (const node of conn.nodes || []) {
        if (node.isArchived) continue;
        counts.total++;
        const st = node.statusField && node.statusField.name
          ? String(node.statusField.name).toLowerCase()
          : "";
        if (st === "done") counts.done++;
        else if (st === "in review") counts.in_review++;
        else if (st === "in progress") counts.in_progress++;
        else counts.backlog++;
      }
      if (!conn.pageInfo || !conn.pageInfo.hasNextPage) {
        finished = true;
        break;
      }
      cursor = conn.pageInfo.endCursor;
    }
    if (!finished) {
      throw new Error("Project #1 GraphQL pagination exceeded 20 pages; refusing partial Kanban counts");
    }
    kanban = counts;
  }

  // 5. Platform matrix
  const versions = {
    core: comp.core.version,
    android: comp.android.version,
    android_build: comp.android.build,
    linux: comp.linux.version,
    server: comp.server.version,
  };
  const platforms = config.platforms.map((p) => {
    const release = p.version_component && versions[p.version_component] ? versions[p.version_component] : null;
    return {
      id: p.id,
      repo: p.repo,
      status: p.default_status,
      release,
      open_prs: repoPrCounts.get(p.repo) || 0,
      open_issues: repoOpenIssues.get(p.repo) || 0,
    };
  });

  const nowIso = new Date().toISOString().replace(/\.\d{3}Z$/, "Z");
  const snapshot = {
    schema: 1,
    generated_at: nowIso,
    versions,
    kanban,
    org_prs: { ready: orgReady, draft: orgDraft },
    milestones,
    items,
    platforms,
  };
  const errs = validateSnapshot(snapshot, config);
  if (errs.length) throw new Error(`Fetched snapshot failed validation:\n${errs.join("\n")}`);
  return snapshot;
}

// --- CLI -----------------------------------------------------------------

async function main() {
  const args = new Set(process.argv.slice(2));
  const doFetch = args.has("--fetch");
  const doWrite = doFetch || args.has("--write");

  const config = JSON.parse(readFileSync(CONFIG_PATH, "utf8"));
  const enDict = JSON.parse(readFileSync(EN_I18N_PATH, "utf8"));

  let snapshot;
  if (doFetch) {
    const prev = existsSync(SNAPSHOT_PATH) ? JSON.parse(readFileSync(SNAPSHOT_PATH, "utf8")) : null;
    snapshot = await fetchSnapshot(config, prev);
    const serialized = JSON.stringify(snapshot, null, 2) + "\n";
    if (serialized.length > 262_144) {
      throw new Error(`snapshot.json length ${serialized.length} exceeds 262144-char endpoint limit`);
    }
    writeFileSync(SNAPSHOT_PATH, serialized);
    console.log(`roadmap: fetched snapshot (${snapshot.kanban.done}/${snapshot.kanban.total} kanban, ${snapshot.org_prs.ready} ready PRs)`);
  } else {
    snapshot = JSON.parse(readFileSync(SNAPSHOT_PATH, "utf8"));
    const errs = validateSnapshot(snapshot, config);
    if (errs.length) {
      console.error("roadmap snapshot invalid:\n" + errs.join("\n"));
      process.exit(1);
    }
    const serialized = JSON.stringify(snapshot, null, 2) + "\n";
    if (serialized.length > 262_144) {
      console.error(`roadmap snapshot invalid:\nsnapshot.json length ${serialized.length} exceeds 262144-char endpoint limit`);
      process.exit(1);
    }
  }

  const wantedRoadmap = renderRoadmapPage(config, snapshot, enDict);
  const currentHome = readFileSync(HOME_PAGE, "utf8");
  const wantedHome = applyHomeSummary(currentHome, config, snapshot, enDict);

  if (doWrite) {
    writeFileSync(ROADMAP_PAGE, wantedRoadmap);
    writeFileSync(HOME_PAGE, wantedHome);
    console.log("roadmap: wrote site/public/roadmap/index.html and synced site/public/index.html #roadmap");
    return;
  }

  const errors = [];
  const currentRoadmap = readFileSync(ROADMAP_PAGE, "utf8");
  if (currentRoadmap !== wantedRoadmap) {
    errors.push("site/public/roadmap/index.html is out of date; run `node site/tools/roadmap.mjs --write`");
  }
  if (currentHome !== wantedHome) {
    errors.push("site/public/index.html #roadmap summary is out of date; run `node site/tools/roadmap.mjs --write`");
  }
  if (errors.length) {
    console.error(errors.join("\n"));
    process.exit(1);
  }
  console.log(`roadmap ok: ${config.phases.length} phases, ${snapshot.platforms.length} platforms, snapshot valid`);
}

if (process.argv[1] && existsSync(process.argv[1]) && pathToFileURL(process.argv[1]).href === import.meta.url) {
  main().catch((e) => {
    console.error(e.message || e);
    process.exit(1);
  });
}

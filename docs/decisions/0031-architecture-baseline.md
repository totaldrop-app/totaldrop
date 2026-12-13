# ADR 0031: Architecture Baseline and Agent Governance

- **Status:** Proposed
- **Date:** 2026-12-14
- **Related:** [docs/ARCHITECTURE.md](../ARCHITECTURE.md), [docs/decisions/README.md](README.md), [0001-monorepo.md](0001-monorepo.md), [0019-english-by-default.md](0019-english-by-default.md), [0025-modular-repositories.md](0025-modular-repositories.md)

## Context

TotalDrop (`totaldrop-app/totaldrop`) already enforces key architectural
invariants mechanically in CI:

- One-way Rust crate dependencies via `tools/check-layers.mjs` and the
  `%% layers` Mermaid block in `docs/ARCHITECTURE.md`.
- Code-citation freshness via `tools/check-doc-refs.mjs` and
  `docs/ARCHITECTURE.refs.json`.
- Android `ChangeNotifier` state-machine safety via
  `tools/check-state-machines.mjs`.
- Hidden/BiDi Unicode rejection across agent instruction files via
  `tools/check-agent-instructions.mjs`.

However, repository-wide AI guidance previously lived only in a long
`CLAUDE.md`, without a concise, tool-agnostic root `AGENTS.md` or
on-demand `.agents/rules/` files, and `docs/ARCHITECTURE.md` did not yet
explicitly separate **Current State (Verified from Repository)** from
**Target Architecture (Proposed)** or state security boundaries, error
handling policy, and explicit Non-Goals in one canonical place.

## Decision

1. **Canonical architecture map (`docs/ARCHITECTURE.md`):** Keep
   `docs/ARCHITECTURE.md` as the single code-level source of truth (without
   breaking `%% layers` or `docs/ARCHITECTURE.refs.json`), and add explicit
   sections separating Current State from Target Architecture, documenting
   security/privacy/identity/cryptography boundaries, error handling policy,
   and explicit Non-Goals.
2. **Minimal root invariants (`AGENTS.md`):** Maintain a root `AGENTS.md`
   with no YAML frontmatter and at most 50 lines containing only universal
   invariants, verified build/lint/type-check/quiet-test commands, and a
   one-line pointer to `docs/ARCHITECTURE.md`.
3. **Scoped Antigravity rules (`.agents/rules/`):**
   - Place `.agents/rules/architecture-gate.md` (`trigger: model_decision`)
     directly under `.agents/rules/` to enforce architectural and ADR review
     before structural changes.
   - Place glob-scoped rules (`trigger: glob`) directly under
     `.agents/rules/` only for directories that actually exist in this
     repository (`core-crypto-proto.md`, `servers-workers.md`,
     `apps-ui-bridges.md`, `l10n-and-site.md`, `packaging-and-ci.md`).
4. **Language, size, and safety discipline:** Write all architecture and
   agent-governance files in English (matching `README.md` and ADR 0019),
   keep every rule file well below the 24,000-byte limit without repeating
   `AGENTS.md`, and keep every file clean under
   `tools/check-agent-instructions.mjs`.
5. **Single ADR directory (`docs/decisions/`):** Record this decision as
   `0031-architecture-baseline.md` directly in `docs/decisions/` (the sole
   decision record directory per `docs/process.md`), indexed in
   `docs/decisions/README.md`, rather than opening a second ADR folder.

## Consequences

- **Lower token overhead and fewer regressions:** Always-on context stays
  small (`AGENTS.md` <= 50 lines), while directory-specific rules load only
  when matching layers are edited and the architecture gate triggers only on
  structural work.
- **Zero-assumption accuracy:** Contributors and agents cannot confuse
  planned target architecture (ADR 0025 split repositories, Ghost Ring
  accounts, future Windows/Apple clients) with verified files in this tree.
- **Maintenance requirement:** Adding a new top-level crate or layer
  requires updating `tools/check-layers.mjs`, `docs/ARCHITECTURE.md`,
  `docs/ARCHITECTURE.refs.json`, and the corresponding `.agents/rules/*.md`
  file in the same pull request.

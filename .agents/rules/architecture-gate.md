---
trigger: model_decision
description: Apply before adding a new module or crate, modifying protocol or cryptography, changing cross-layer interfaces, or performing a large refactor to verify docs/ARCHITECTURE.md alignment and ADR requirements.
---

# Architecture and ADR Gate

Before writing code for any structural change (new crate/module, wire or cryptographic change, cross-layer API change, or large refactor), complete this checklist:

1. **Verify layer direction:** Check `docs/ARCHITECTURE.md` (Section 1) and `tools/check-layers.mjs` (`ALLOWED`, `ALLOWED_DEV`). Reject any upward edge, app-to-app dependency, or server dependency on `totaldrop-crypto`/`totaldrop-core`.
2. **Verify security and privacy boundaries:** Confirm against `docs/ARCHITECTURE.md` (Section 8) that cryptography stays in `totaldrop-crypto`/`totaldrop-core`, untrusted parsing stays in `totaldrop-proto` with fuzz coverage, servers stay zero-knowledge/no-log, and no Non-Goal (Section 10) is violated.
3. **Check Current State vs. Target Architecture:** Do not assume planned target components (ADR 0025 split repos, Ghost Ring account flows, Windows/macOS/iOS clients) exist in this tree unless explicitly introduced by an approved ADR and task.
4. **Decide whether a new ADR is required:** Draft a new ADR before coding if the change alters trust boundaries, cryptographic primitives/contexts, wire formats, layer rules, licensing, release pipeline trust, or repository topology (see `docs/decisions/README.md` and `docs/decisions/0031-architecture-baseline.md`).
5. **Plan mechanical doc updates:** When crate edges or cited lines move, update `docs/ARCHITECTURE.md`, `tools/check-layers.mjs`, and `docs/ARCHITECTURE.refs.json` (`node tools/check-doc-refs.mjs --fix` or `--accept`) in the same PR.

---
trigger: glob
globs:
  - packaging/**
  - .github/**
---

# Packaging and CI Pipeline Rules

- **CI-only reproducible builds:** All published packages and binaries are built in GitHub Actions from tagged commits (never on a developer machine); Flathub builds from the tagged source and `packaging/flatpak` recipe.
- **Format isolation (`packaging/`):** Keep each Linux packaging format (`arch`, `debian`, `rpm`, `flatpak`, `appimage`, `snap`) self-contained inside its own directory without cross-format coupling.
- **Component versioning:** Each platform/component carries its own version (`versions.json`, `docs/versioning.md`). Keep manifests, lockfiles, and package recipes synchronized and verify with `node tools/version.mjs check`, `tools/check-component-versions.sh`, and `packaging/check-versions.sh`.
- **Secrets and supply-chain safety:**
  - Never commit signing keys, `key.properties`, `*.jks`, `*.keystore`, tokens, or `.gitleaksignore`.
  - Keep third-party GitHub Actions pinned to immutable commit SHAs and preserve least-privilege workflow `permissions`.
  - Keep `.github/workflows/ci.yml`'s final `CI` gate job covering every required check (`layers`, `changelog`, `versions`, `advisories`, `test-patterns`, `secrets`, `reuse`, `agent-instructions`, and changed-area workflows).
- **Play release safeguard:** Automated Google Play uploads must remain `draft` releases (`docs/play-release.md`) so a maintainer explicitly approves publication.

- **CI & Supply Chain:** Isolated Android release keystore signing from
  Flutter/Gradle/Cargokit and added `origin/main` ancestry verification,
  removed `pull_request` trigger from `project-board-sync.yml`, restricted
  Scorecard jobs to `refs/heads/main`, fixed stable Linux releases lacking
  `~` filenames via `shopt -s nullglob`, audited `fuzz/Cargo.toml` in
  `cargo-deny` and pinned `cargo-fuzz`, enabled `pipefail` + merge-commit
  scanning in `ci.yml`, and synced `docs/ARCHITECTURE.md` references
  (#772).

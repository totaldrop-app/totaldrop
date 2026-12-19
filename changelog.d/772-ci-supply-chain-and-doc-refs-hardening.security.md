- **CI & Supply Chain:** Split Android release into secret-free `build`,
  isolated `sign` (no checkout/Flutter/Cargo/Gradle), and `upload` jobs
  with SHA-256 artifact verification and `origin/main` ancestry checks,
  removed `pull_request` trigger from `project-board-sync.yml`, restricted
  Scorecard jobs to `refs/heads/main`, fixed stable Linux releases lacking
  `~` filenames via `shopt -s nullglob`, audited `fuzz/Cargo.toml` in
  `cargo-deny` and pinned `cargo-fuzz`, enabled `pipefail` + merge-commit
  secret scanning in `ci.yml`, and synced `docs/ARCHITECTURE.md`
  references (#772).

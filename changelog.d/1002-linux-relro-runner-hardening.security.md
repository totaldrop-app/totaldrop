- **Linux:** Enforce Full RELRO (`-z relro -z now`) across all Linux
  packaging recipes, add C/C++ hardening defaults for AppImage and native
  Alpine builds, pin Linux workflow runners to `ubuntu-24.04`, attest
  `packages/SHA256SUMS` in `linux-release.yml`, and use saturating
  addition in `folder_size` (#1002).

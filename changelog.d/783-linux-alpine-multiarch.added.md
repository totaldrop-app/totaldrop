- **Linux:** add reproducible Alpine Linux 3.23 (musl + Qt 6.10) `.apk`
  packaging across 6 architectures (`x86_64` and `aarch64` native; `armv7`,
  `ppc64le`, `riscv64`, and `loongarch64` cross-compiled with offline
  `qemu-user` loopback smoke verification), tracked in `check-eol.mjs`,
  `reproducible.yml`, and Sigstore release provenance (#783).

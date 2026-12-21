- **CI / Server fuzz:** Pass `--fuzz-dir server/fuzz` explicitly to
  `cargo fuzz run` in `.github/workflows/fuzz.yml` so `cargo-fuzz` targets
  `server/fuzz/Cargo.toml` instead of walking up to the root
  `fuzz/Cargo.toml` (#932).

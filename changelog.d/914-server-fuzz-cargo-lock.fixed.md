- **CI / Server fuzz:** Refreshed `server/fuzz/Cargo.lock` to include
  `zeroize_derive v1.5.0` under `zeroize v1.9.2` so
  `cargo check --manifest-path server/fuzz/Cargo.toml --bins --locked`
  passes again after #754 (#914).

- **Core, CLI:** Add a deterministic CBOR signed community relay directory
  format with Ed25519 signature, key-rotation, expiry, and anti-rollback
  verification, strictly off by default and opted into via
  `--relay-directory`, `--relay-directory-key`, `--community-relay`, and
  optional `--relay-directory-min-sequence` (#43).

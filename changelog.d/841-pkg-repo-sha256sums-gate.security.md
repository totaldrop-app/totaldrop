- **Packaging:** Add an optional `--sha256sums` pre-signing manifest gate
  to the APT, RPM, and Arch repository builders, verifying staged copies
  before wiping existing output or signing (#841).

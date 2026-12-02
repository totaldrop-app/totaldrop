- **Linux, packaging:** Replace legacy `gcc-libs` with `libgcc` and
  `libstdc++`, update the optional Nautilus extension package name to
  `nautilus-python`, set `CARGO_TARGET_DIR` in `check()`, enforce `namcap`
  on the Arch `PKGBUILD` and built package in CI, and add a release
  staging script (`packaging/arch/prepare-aur.sh`) and release checklist
  step for the `totaldrop` and `totaldrop-bin` AUR packages (#34).

- **Linux:** Multi-architecture Arch Linux `.pkg.tar.zst` packages now build
  for Arch Linux ARM (`aarch64`, `armv7h`) and Arch RISC-V (`riscv64`)
  alongside `x86_64`, using GPG-verified target sysroots and offline
  `qemu-user` loopback transfer smoke tests (#782, #726).

/* SPDX-FileCopyrightText: 2026 The TotalDrop Contributors */
/* SPDX-License-Identifier: GPL-3.0-or-later */

/*
 * Workaround for rust-lang/rust#165520 (fixed in rust-lang/rust#165575 for
 * Rust 1.102.0): Rust 1.99.1 bundles musl 1.2.5 for riscv64gc-unknown-linux-musl,
 * whose __clone omits `andi a1, a1, -16` (upstream musl commit 5e03c03f,
 * shipped in musl 1.2.6). Without 16-byte stack alignment per the RISC-V psABI,
 * worker threads can start with sp % 16 == 8, causing LLVM-compiled code
 * (including ring AES-128-GCM) to compute wrong stack addresses and corrupt
 * ciphertext.
 *
 * Linked via `rust-lld --wrap=__clone` for static riscv64gc-unknown-linux-musl
 * CLI builds only. Safe to remove once rust-toolchain.toml ships musl >= 1.2.6.
 */
.section .text.__wrap___clone,"ax",@progbits
.p2align 1
.globl __wrap___clone
.type __wrap___clone, @function
__wrap___clone:
	andi a1, a1, -16
	tail __real___clone
.size __wrap___clone, . - __wrap___clone

.section .note.GNU-stack,"",@progbits

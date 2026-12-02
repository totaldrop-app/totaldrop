#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Unit tests for check_16kb_elf.py (#632, #672)."""

from __future__ import annotations

import io
import os
import struct
import tempfile
import unittest
import warnings
import zipfile
from contextlib import redirect_stderr, redirect_stdout
from unittest import mock

from check_16kb_elf import (
    ABI_64_RE,
    ANY_SO_RE,
    ELF_MAGIC,
    ELFCLASS64,
    ELFDATA2LSB,
    ELFDATA2MSB,
    PAGE_SIZE_16K,
    PN_XNUM,
    PT_LOAD,
    check_archive,
    check_elf64_load_alignment,
    find_zipalign,
    inspect_archive,
    main,
    parse_build_tools_version,
    run_zipalign_check,
)

PT_GNU_STACK = 0x6474E551


def make_elf64(
    segments: list[tuple[int, int, int, int]],
    *,
    ei_class: int = ELFCLASS64,
    ei_data: int = ELFDATA2LSB,
    e_phoff: int = 64,
    e_phnum_override: int | None = None,
) -> bytes:
    """Build a minimal ELF binary from (p_type, p_offset, p_vaddr, p_align) tuples."""
    endian = "<" if ei_data == ELFDATA2LSB else ">"
    e_phentsize = 56
    e_phnum = len(segments) if e_phnum_override is None else e_phnum_override
    ehdr = bytearray(64)
    ehdr[0:4] = ELF_MAGIC
    ehdr[4] = ei_class
    ehdr[5] = ei_data
    ehdr[6] = 1  # EV_CURRENT
    struct.pack_into(f"{endian}Q", ehdr, 32, e_phoff)
    struct.pack_into(f"{endian}HH", ehdr, 54, e_phentsize, e_phnum)

    phdrs = bytearray()
    for p_type, p_offset, p_vaddr, p_align in segments:
        phdr = bytearray(56)
        struct.pack_into(f"{endian}I", phdr, 0, p_type)
        struct.pack_into(f"{endian}Q", phdr, 8, p_offset)
        struct.pack_into(f"{endian}Q", phdr, 16, p_vaddr)
        struct.pack_into(f"{endian}Q", phdr, 48, p_align)
        phdrs.extend(phdr)
    return bytes(ehdr + phdrs)


def write_aligned_stored_entry(
    zf: zipfile.ZipFile,
    arcname: str,
    payload: bytes,
    *,
    align: int = PAGE_SIZE_16K,
) -> None:
    """Write a ZIP_STORED entry padded via local extra bytes so its payload starts at an `align` boundary."""
    current_pos = zf.fp.tell()
    base_data_offset = current_pos + 30 + len(arcname.encode("utf-8"))
    pad = (-base_data_offset) % align
    info = zipfile.ZipInfo(arcname)
    info.compress_type = zipfile.ZIP_STORED
    info.extra = b"\x00" * pad
    zf.writestr(info, payload)


def _create_fake_zipalign(root: str, version: str, *, executable: bool = True, script: str | None = None) -> str:
    bt_dir = os.path.join(root, "build-tools", version)
    os.makedirs(bt_dir, exist_ok=True)
    path = os.path.join(bt_dir, "zipalign")
    with open(path, "w", encoding="utf-8") as fh:
        fh.write(script if script is not None else "#!/bin/sh\nexit 0\n")
    mode = 0o755 if executable else 0o644
    os.chmod(path, mode)
    return path


class Check16KbElfTest(unittest.TestCase):
    def test_accepts_16kb_and_64kb_aligned_segments_and_skips_non_load(self) -> None:
        elf = make_elf64(
            [
                (PT_LOAD, 0x0, 0x0, PAGE_SIZE_16K),
                (PT_LOAD, 0x1234, 0x11234, 65536),
                (PT_GNU_STACK, 0, 0, 16),
            ]
        )
        self.assertEqual(check_elf64_load_alignment(elf, "libtest.so"), [])

    def test_big_endian_elf64_accepts_16kb_and_rejects_4kb(self) -> None:
        good_be = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)], ei_data=ELFDATA2MSB)
        self.assertEqual(check_elf64_load_alignment(good_be, "libbe_ok.so"), [])

        bad_be = make_elf64([(PT_LOAD, 0, 0, 4096)], ei_data=ELFDATA2MSB)
        errors = check_elf64_load_alignment(bad_be, "libbe_bad.so")
        self.assertEqual(len(errors), 1)
        self.assertIn("p_align=4096", errors[0])

    def test_rejects_4kb_aligned_segment(self) -> None:
        elf = make_elf64(
            [
                (PT_LOAD, 0, 0, PAGE_SIZE_16K),
                (PT_LOAD, 0, 0, 4096),
            ]
        )
        errors = check_elf64_load_alignment(elf, "libbad.so")
        self.assertEqual(len(errors), 1)
        self.assertIn("p_align=4096", errors[0])

    def test_rejects_non_power_of_two_p_align(self) -> None:
        elf = make_elf64([(PT_LOAD, 0, 0, 3 * PAGE_SIZE_16K)])
        errors = check_elf64_load_alignment(elf, "libnonpow2.so")
        self.assertEqual(len(errors), 1)
        self.assertIn("power of two", errors[0])

    def test_rejects_offset_vaddr_mod_16kb_mismatch(self) -> None:
        elf = make_elf64([(PT_LOAD, 0x1000, 0x2000, PAGE_SIZE_16K)])
        errors = check_elf64_load_alignment(elf, "libcongruence.so")
        self.assertEqual(len(errors), 1)
        self.assertIn("not congruent mod 16 KB", errors[0])

    def test_rejects_non_elf_elf32_empty_phdr_bad_phoff_pn_xnum_truncated_and_missing_pt_load(self) -> None:
        self.assertIn("not a valid ELF", check_elf64_load_alignment(b"not-an-elf", "x.so")[0])

        elf32 = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)], ei_class=1)
        self.assertIn("expected ELF64", check_elf64_load_alignment(elf32, "32.so")[0])

        zero_phnum = make_elf64([])
        self.assertIn("invalid program header table", check_elf64_load_alignment(zero_phnum, "z.so")[0])

        overlapping_phoff = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)], e_phoff=16)
        self.assertIn("invalid program header table", check_elf64_load_alignment(overlapping_phoff, "o.so")[0])

        pn_xnum = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)], e_phnum_override=PN_XNUM)
        self.assertIn("PN_XNUM", check_elf64_load_alignment(pn_xnum, "xnum.so")[0])

        truncated = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)], e_phnum_override=4)
        self.assertIn("exceeds file length", check_elf64_load_alignment(truncated, "trunc.so")[0])

        no_load = make_elf64([(PT_GNU_STACK, 0, 0, 16)])
        self.assertIn("no PT_LOAD", check_elf64_load_alignment(no_load, "noload.so")[0])

    def test_sanitizes_control_and_bidi_characters_in_errors(self) -> None:
        dirty_name = "lib/arm64-v8a/lib\x1b[31m\u202ebad.so"
        errors = check_elf64_load_alignment(b"not-elf", dirty_name)
        self.assertEqual(len(errors), 1)
        self.assertNotIn("\x1b", errors[0])
        self.assertNotIn("\u202e", errors[0])
        self.assertIn("\\u001b", errors[0])
        self.assertIn("\\u202e", errors[0])

    def test_regexes_reject_trailing_newlines_and_unsafe_prerelease_chars(self) -> None:
        self.assertIsNone(ABI_64_RE.match("lib/arm64-v8a/librust_lib_totaldrop.so\n"))
        self.assertIsNone(ANY_SO_RE.match("lib/arm64-v8a/librust_lib_totaldrop.so\n"))
        self.assertIsNone(parse_build_tools_version("35.0.0\n"))
        self.assertIsNone(parse_build_tools_version("35.0.0-rc1\x1b[31m"))
        self.assertIsNone(parse_build_tools_version("35.0.0-rc1\u202e"))

        good_elf = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)])
        with tempfile.TemporaryDirectory() as tmp:
            apk = os.path.join(tmp, "trailing_nl.apk")
            with zipfile.ZipFile(apk, "w", compression=zipfile.ZIP_STORED) as zf:
                write_aligned_stored_entry(zf, "lib/arm64-v8a/librust_lib_totaldrop.so\n", good_elf)
            checked, errors = check_archive(
                apk,
                require_uncompressed=True,
                require_libs=("librust_lib_totaldrop.so",),
            )
            self.assertEqual(checked, 0)
            self.assertTrue(any("no 64-bit native libraries" in e for e in errors))

    def test_archive_checks_aab_and_apk_compression_offset_and_required_libs(self) -> None:
        good_elf = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)])
        bad_elf = make_elf64([(PT_LOAD, 0, 0, 4096)])
        with tempfile.TemporaryDirectory() as tmp:
            aab = os.path.join(tmp, "app.aab")
            with zipfile.ZipFile(aab, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                zf.writestr("base/lib/arm64-v8a/librust_lib_totaldrop.so", good_elf)
                zf.writestr("base/lib/arm64-v8a/libzxingcpp_android.so", good_elf)
                zf.writestr("base/lib/x86_64/librust_lib_totaldrop.so", good_elf)
                zf.writestr("base/lib/x86_64/libzxingcpp_android.so", good_elf)
            checked, errors = check_archive(
                aab,
                require_uncompressed=False,
                require_libs=("librust_lib_totaldrop.so", "libzxingcpp_android.so"),
            )
            self.assertEqual(checked, 4)
            self.assertEqual(errors, [])

            # Missing required lib in one 64-bit ABI must fail.
            aab_missing_abi = os.path.join(tmp, "missing_abi.aab")
            with zipfile.ZipFile(aab_missing_abi, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                zf.writestr("base/lib/arm64-v8a/librust_lib_totaldrop.so", good_elf)
                zf.writestr("base/lib/arm64-v8a/libzxingcpp_android.so", good_elf)
                zf.writestr("base/lib/x86_64/librust_lib_totaldrop.so", good_elf)
            _, errors = check_archive(aab_missing_abi, require_libs=("libzxingcpp_android.so",))
            self.assertEqual(len(errors), 1)
            self.assertIn("libzxingcpp_android.so missing for ABI x86_64", errors[0])

            # Misaligned third-party library (e.g. libzxingcpp_android.so) must fail.
            apk_bad_zxing = os.path.join(tmp, "bad_zxing.apk")
            with zipfile.ZipFile(apk_bad_zxing, "w", compression=zipfile.ZIP_STORED) as zf:
                write_aligned_stored_entry(zf, "lib/arm64-v8a/librust_lib_totaldrop.so", good_elf)
                write_aligned_stored_entry(zf, "lib/arm64-v8a/libzxingcpp_android.so", bad_elf)
            _, errors = check_archive(apk_bad_zxing, require_uncompressed=True)
            self.assertTrue(any("libzxingcpp_android.so" in e and "p_align=4096" in e for e in errors))

            # Duplicate native library entry must fail.
            apk_dup = os.path.join(tmp, "dup.apk")
            with warnings.catch_warnings():
                warnings.simplefilter("ignore", UserWarning)
                with zipfile.ZipFile(apk_dup, "w", compression=zipfile.ZIP_STORED) as zf:
                    write_aligned_stored_entry(zf, "lib/arm64-v8a/librust_lib_totaldrop.so", good_elf)
                    write_aligned_stored_entry(zf, "lib/arm64-v8a/librust_lib_totaldrop.so", good_elf)
            _, errors = check_archive(apk_dup, require_uncompressed=True)
            self.assertTrue(any("duplicate native library entry" in e for e in errors))

            apk_compressed = os.path.join(tmp, "compressed.apk")
            with zipfile.ZipFile(apk_compressed, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                zf.writestr("lib/arm64-v8a/librust.so", good_elf)
            _, errors = check_archive(apk_compressed, require_uncompressed=True)
            self.assertTrue(any("compressed" in e for e in errors))

            apk_unaligned = os.path.join(tmp, "unaligned.apk")
            with zipfile.ZipFile(apk_unaligned, "w", compression=zipfile.ZIP_STORED) as zf:
                zf.writestr("lib/arm64-v8a/librust.so", good_elf)
            _, errors = check_archive(apk_unaligned, require_uncompressed=True)
            self.assertTrue(any("uncompressed payload offset" in e for e in errors))

            apk_aligned = os.path.join(tmp, "aligned.apk")
            with zipfile.ZipFile(apk_aligned, "w", compression=zipfile.ZIP_STORED) as zf:
                write_aligned_stored_entry(zf, "lib/arm64-v8a/librust.so", good_elf)
            libs, errors = inspect_archive(apk_aligned, require_uncompressed=True)
            self.assertEqual(libs, ["lib/arm64-v8a/librust.so"])
            self.assertEqual(errors, [])

            empty_aab = os.path.join(tmp, "empty.aab")
            with zipfile.ZipFile(empty_aab, "w") as zf:
                zf.writestr("base/manifest/AndroidManifest.xml", b"x")
            checked, errors = check_archive(empty_aab, require_uncompressed=False)
            self.assertEqual(checked, 0)
            self.assertTrue(any("no 64-bit native libraries" in e for e in errors))

            # Corrupt non-ZIP and missing files return clean error lists (no uncaught exception).
            corrupt = os.path.join(tmp, "corrupt.apk")
            with open(corrupt, "wb") as fh:
                fh.write(b"not a zip archive")
            checked, errors = check_archive(corrupt)
            self.assertEqual(checked, 0)
            self.assertTrue(any("failed to read archive" in e for e in errors))

            checked, errors = check_archive(os.path.join(tmp, "missing.apk"))
            self.assertEqual(checked, 0)
            self.assertTrue(any("failed to read archive" in e for e in errors))

            out = io.StringIO()
            err = io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                rc_ok = main(["--require-uncompressed", apk_aligned])
                rc_fail = main(["--require-uncompressed", apk_unaligned])
            self.assertEqual(rc_ok, 0)
            self.assertEqual(rc_fail, 1)
            self.assertIn("16 KB ELF alignment ok", out.getvalue())
            self.assertIn("lib/arm64-v8a/librust.so", out.getvalue())
            self.assertIn("FAIL:", err.getvalue())

    def test_parse_build_tools_version_orders_stable_over_prerelease(self) -> None:
        versions = ["33.0.2", "35.0.0-rc1", "35.0.0", "36.0.0-rc2", "36.0.0-rc10", "36.0.0"]
        parsed = [parse_build_tools_version(v) for v in versions]
        self.assertTrue(all(p is not None for p in parsed))
        self.assertEqual(parsed, sorted(parsed))
        self.assertIsNone(parse_build_tools_version("not-a-version"))

    def test_find_zipalign_picks_newest_35_plus_and_rejects_older_rc_or_missing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            _create_fake_zipalign(tmp, "33.0.2")
            _create_fake_zipalign(tmp, "34.0.0")
            _create_fake_zipalign(tmp, "35.0.0-rc1")
            # Only < 35.0.0 stable (including 35.0.0-rc1) -> must fail loudly.
            with self.assertRaises(FileNotFoundError) as ctx:
                find_zipalign(tmp)
            self.assertIn("lacking -P 16", str(ctx.exception))
            self.assertIn("35.0.0-rc1", str(ctx.exception))

            # Non-executable 36.0.0 must be skipped in favor of executable 35.0.0.
            z35 = _create_fake_zipalign(tmp, "35.0.0", executable=True)
            _create_fake_zipalign(tmp, "36.0.0", executable=False)
            self.assertEqual(find_zipalign(tmp), z35)

            # Executable 36.0.0-rc1 and 36.0.0 -> 36.0.0 wins.
            _create_fake_zipalign(tmp, "36.0.0-rc1", executable=True)
            z36 = _create_fake_zipalign(tmp, "36.0.0", executable=True)
            self.assertEqual(find_zipalign(tmp), z36)

            # --print-zipalign reads ANDROID_HOME / ANDROID_SDK_ROOT.
            out = io.StringIO()
            with mock.patch.dict(os.environ, {"ANDROID_HOME": tmp, "ANDROID_SDK_ROOT": ""}, clear=False):
                with redirect_stdout(out):
                    rc = main(["--print-zipalign"])
            self.assertEqual(rc, 0)
            self.assertEqual(out.getvalue().strip(), z36)

        # Control/Bidi characters in ANDROID_HOME path must be sanitized in error output.
        dirty_root = "/nonexistent/\x1b[31m\u202esdk"
        with self.assertRaises(FileNotFoundError) as ctx:
            find_zipalign(dirty_root)
        self.assertNotIn("\x1b", str(ctx.exception))
        self.assertNotIn("\u202e", str(ctx.exception))
        self.assertIn("\\u001b", str(ctx.exception))
        self.assertIn("\\u202e", str(ctx.exception))

        # Unset SDK env -> fails loudly.
        err = io.StringIO()
        with mock.patch.dict(os.environ, {"ANDROID_HOME": "", "ANDROID_SDK_ROOT": ""}, clear=False):
            with redirect_stderr(err):
                rc = main(["--print-zipalign"])
        self.assertEqual(rc, 1)
        self.assertIn("ANDROID_HOME", err.getvalue())

    def test_run_zipalign_check_with_fake_binaries_and_non_utf8_output(self) -> None:
        good_elf = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)])
        with tempfile.TemporaryDirectory() as tmp:
            apk = os.path.join(tmp, "sample.apk")
            with zipfile.ZipFile(apk, "w", compression=zipfile.ZIP_STORED) as zf:
                write_aligned_stored_entry(zf, "lib/arm64-v8a/librust_lib_totaldrop.so", good_elf)

            ok_bin = _create_fake_zipalign(
                tmp,
                "35.0.0",
                script="#!/bin/sh\n"
                '[ "$1" = "-c" ] && [ "$2" = "-P" ] && [ "$3" = "16" ] && [ "$4" = "-v" ] && [ "$5" = "4" ] || exit 2\n'
                'echo "   16384 lib/arm64-v8a/librust_lib_totaldrop.so (OK)"\n'
                'echo "Verification succesful"\n'
                "exit 0\n",
            )
            self.assertEqual(run_zipalign_check(apk, ok_bin), [])

            bad_bin = _create_fake_zipalign(
                tmp,
                "35.0.1",
                script="#!/bin/sh\n"
                'echo "    4096 lib/arm64-v8a/libzxingcpp_android.so (BAD - 4096)"\n'
                'echo "Verification FAILED"\n'
                "exit 1\n",
            )
            errors = run_zipalign_check(apk, bad_bin)
            self.assertEqual(len(errors), 1)
            self.assertIn("libzxingcpp_android.so (BAD - 4096)", errors[0])

            # Non-UTF-8 bytes in zipalign output must not raise UnicodeDecodeError.
            raw_bin = _create_fake_zipalign(
                tmp,
                "35.0.2",
                script="#!/bin/sh\n"
                "printf '    4096 lib/arm64-v8a/\\377\\376bad.so (BAD - 4096)\\n'\n"
                "exit 1\n",
            )
            errors = run_zipalign_check(apk, raw_bin)
            self.assertEqual(len(errors), 1)
            self.assertIn("BAD - 4096", errors[0])

            # Missing zipalign binary fails loudly.
            missing_errors = run_zipalign_check(apk, os.path.join(tmp, "no-such-zipalign"))
            self.assertEqual(len(missing_errors), 1)
            self.assertIn("not found or not executable", missing_errors[0])

            # CLI --zipalign-bin integration.
            out = io.StringIO()
            err = io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                rc_ok = main(["--require-uncompressed", "--zipalign-bin", ok_bin, apk])
                rc_bad = main(["--require-uncompressed", "--zipalign-bin", bad_bin, apk])
            self.assertEqual(rc_ok, 0)
            self.assertIn("zipalign -c -P 16 ok", out.getvalue())
            self.assertEqual(rc_bad, 1)
            self.assertIn("BAD - 4096", err.getvalue())

    def test_live_sdk_zipalign_when_installed(self) -> None:
        try:
            real_zipalign = find_zipalign()
        except FileNotFoundError:
            self.skipTest("Android SDK build-tools >= 35.0.0 not installed in this environment")
        self.assertTrue(os.access(real_zipalign, os.X_OK))

        good_elf = make_elf64([(PT_LOAD, 0, 0, PAGE_SIZE_16K)])
        with tempfile.TemporaryDirectory() as tmp:
            apk_ok = os.path.join(tmp, "aligned16k.apk")
            with zipfile.ZipFile(apk_ok, "w", compression=zipfile.ZIP_STORED) as zf:
                write_aligned_stored_entry(
                    zf, "lib/arm64-v8a/libzxingcpp_android.so", good_elf, align=PAGE_SIZE_16K
                )
            self.assertEqual(run_zipalign_check(apk_ok, real_zipalign), [])

            apk_4k = os.path.join(tmp, "aligned4k.apk")
            with zipfile.ZipFile(apk_4k, "w", compression=zipfile.ZIP_STORED) as zf:
                write_aligned_stored_entry(
                    zf, "lib/arm64-v8a/libzxingcpp_android.so", good_elf, align=4096
                )
            errors = run_zipalign_check(apk_4k, real_zipalign)
            self.assertTrue(any("libzxingcpp_android.so" in e and "BAD" in e for e in errors))


if __name__ == "__main__":
    unittest.main()

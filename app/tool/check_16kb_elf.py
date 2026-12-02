#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Verify 16 KB ELF PT_LOAD and APK zipalign alignment for Android 64-bit native libraries (#632, #672).

Checks every 64-bit shared library (`arm64-v8a`, `x86_64`, and `riscv64`) inside
an `.apk` or `.aab` archive:
  - Every ELF64 `PT_LOAD` segment must have `p_align >= 16384`, be a power of
    two, and satisfy `p_offset % 16384 == p_vaddr % 16384`, as required for
    Android 15+ 16 KB page-size devices and Google Play.
  - With `--require-uncompressed` (used for `.apk` outputs), every native
    `.so` entry must also be stored uncompressed (`ZIP_STORED`), and every
    64-bit `.so` payload must start at a 16 KB-aligned file offset inside the
    APK archive.
  - With `--require-lib <basename>` (repeatable), every named shared library
    must be present in every 64-bit ABI found in the archive.
  - With `--zipalign` (or `--zipalign-bin <path>`), runs Android SDK
    Build-Tools (>= 35.0.0) `zipalign -c -P 16 -v 4 <apk>` and fails loudly if
    `zipalign` is missing or reports misaligned entries.
"""

from __future__ import annotations

import argparse
import os
import re
import struct
import subprocess
import sys
import zipfile

PAGE_SIZE_16K = 16384
ELF_MAGIC = b"\x7fELF"
ELFCLASS64 = 2
ELFDATA2LSB = 1
ELFDATA2MSB = 2
PN_XNUM = 0xFFFF
PT_LOAD = 1
ZIP_LFH_MAGIC = b"PK\x03\x04"
ABI_64_RE = re.compile(r"\A(?:base/)?lib/(arm64-v8a|x86_64|riscv64)/([^/]+\.so)\Z")
ANY_SO_RE = re.compile(r"\A(?:base/)?lib/[^/]+/[^/]+\.so\Z")
MIN_ZIPALIGN_BUILD_TOOLS = (35, 0, 0)
MIN_ZIPALIGN_VERSION_KEY = (*MIN_ZIPALIGN_BUILD_TOOLS, 1, ())
BUILD_TOOLS_VERSION_RE = re.compile(r"\A(\d+)\.(\d+)\.(\d+)(?:-([A-Za-z0-9._-]+))?\Z")
_BIDI_CODEPOINTS = frozenset(
    {
        0x061C,
        0x200E,
        0x200F,
        0x202A,
        0x202B,
        0x202C,
        0x202D,
        0x202E,
        0x2066,
        0x2067,
        0x2068,
        0x2069,
    }
)


def _sanitize_label(text: str) -> str:
    """Escape ASCII/C1 control and Unicode Bidi characters before terminal output."""
    out: list[str] = []
    for ch in text:
        cp = ord(ch)
        if cp < 0x20 or 0x7F <= cp <= 0x9F or cp in _BIDI_CODEPOINTS:
            out.append(f"\\u{cp:04x}")
        else:
            out.append(ch)
    return "".join(out)


def _is_power_of_two(value: int) -> bool:
    return value > 0 and (value & (value - 1)) == 0


def check_elf64_load_alignment(data: bytes, name: str) -> list[str]:
    """Return a list of alignment errors for a 64-bit ELF binary."""
    safe_name = _sanitize_label(name)
    if len(data) < 64 or data[:4] != ELF_MAGIC:
        return [f"{safe_name}: not a valid ELF binary"]
    ei_class = data[4]
    if ei_class != ELFCLASS64:
        return [f"{safe_name}: expected ELF64 (class 2), got class {ei_class}"]
    ei_data = data[5]
    if ei_data == ELFDATA2LSB:
        endian = "<"
    elif ei_data == ELFDATA2MSB:
        endian = ">"
    else:
        return [f"{safe_name}: unknown ELF endianness {ei_data}"]

    # ELF64 header fields: e_phoff (offset 32, 8B), e_phentsize (54, 2B), e_phnum (56, 2B)
    (e_phoff,) = struct.unpack_from(f"{endian}Q", data, 32)
    e_phentsize, e_phnum = struct.unpack_from(f"{endian}HH", data, 54)
    if e_phnum == PN_XNUM:
        return [f"{safe_name}: unsupported extended program header count (PN_XNUM)"]
    if e_phoff < 64 or e_phentsize < 56 or e_phnum == 0:
        return [
            f"{safe_name}: invalid program header table "
            f"(phoff={e_phoff}, phentsize={e_phentsize}, phnum={e_phnum})"
        ]
    if e_phoff + e_phentsize * e_phnum > len(data):
        return [f"{safe_name}: program header table exceeds file length"]

    errors: list[str] = []
    load_count = 0
    for i in range(e_phnum):
        off = e_phoff + i * e_phentsize
        # Elf64_Phdr: p_type (0, 4B), p_flags (4, 4B), p_offset (8, 8B),
        # p_vaddr (16, 8B), ..., p_align (48, 8B).
        (p_type,) = struct.unpack_from(f"{endian}I", data, off)
        if p_type != PT_LOAD:
            continue
        load_count += 1
        p_offset, p_vaddr = struct.unpack_from(f"{endian}QQ", data, off + 8)
        (p_align,) = struct.unpack_from(f"{endian}Q", data, off + 48)
        if p_align < PAGE_SIZE_16K or not _is_power_of_two(p_align):
            errors.append(
                f"{safe_name}: PT_LOAD[{i}] p_align={p_align} (0x{p_align:x}) "
                f"must be a power of two >= {PAGE_SIZE_16K}"
            )
        if p_offset % PAGE_SIZE_16K != p_vaddr % PAGE_SIZE_16K:
            errors.append(
                f"{safe_name}: PT_LOAD[{i}] p_offset=0x{p_offset:x} and "
                f"p_vaddr=0x{p_vaddr:x} are not congruent mod 16 KB"
            )
    if load_count == 0:
        errors.append(f"{safe_name}: no PT_LOAD segments found")
    return errors


def _zip_data_offset(raw_file, info: zipfile.ZipInfo) -> int | None:
    """Compute exact payload byte offset from the ZIP Local File Header."""
    raw_file.seek(info.header_offset)
    lfh = raw_file.read(30)
    if len(lfh) != 30 or lfh[:4] != ZIP_LFH_MAGIC:
        return None
    fname_len, extra_len = struct.unpack_from("<HH", lfh, 26)
    return info.header_offset + 30 + fname_len + extra_len


def parse_build_tools_version(
    dirname: str,
) -> tuple[int, int, int, int, tuple[tuple[int, int, str], ...]] | None:
    """Parse an Android SDK build-tools directory name into a comparable key.

    Stable releases sort above pre-release suffixes of the same numeric version
    (for example `36.0.0` > `36.0.0-rc10` > `36.0.0-rc2` > `35.0.0`).
    """
    match = BUILD_TOOLS_VERSION_RE.match(dirname)
    if not match:
        return None
    major, minor, patch = int(match.group(1)), int(match.group(2)), int(match.group(3))
    prerelease = match.group(4)
    if prerelease is None:
        return (major, minor, patch, 1, ())
    tokens: list[tuple[int, int, str]] = []
    for part in re.findall(r"\d+|[A-Za-z]+", prerelease):
        if part.isdigit():
            tokens.append((0, int(part), ""))
        else:
            tokens.append((1, 0, part.lower()))
    return (major, minor, patch, 0, tuple(tokens))


def find_zipalign(sdk_root: str | None = None) -> str:
    """Locate the newest Android SDK build-tools (>= 35.0.0) `zipalign` binary."""
    root = (
        sdk_root
        if sdk_root is not None
        else (os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT") or "")
    )
    if not root:
        raise FileNotFoundError(
            "ANDROID_HOME (or ANDROID_SDK_ROOT) is not set; cannot locate Android SDK build-tools zipalign"
        )
    bt_dir = os.path.join(root, "build-tools")
    safe_bt_dir = _sanitize_label(bt_dir)
    if not os.path.isdir(bt_dir):
        raise FileNotFoundError(f"Android SDK build-tools directory not found: {safe_bt_dir}")

    try:
        entries = os.listdir(bt_dir)
    except OSError as exc:
        raise FileNotFoundError(
            f"Cannot list Android SDK build-tools directory {safe_bt_dir}: {_sanitize_label(str(exc))}"
        ) from exc

    exe_names = ("zipalign.exe", "zipalign") if os.name == "nt" else ("zipalign",)
    candidates: list[tuple[tuple[int, int, int, int, tuple[tuple[int, int, str], ...]], str]] = []
    older_versions: list[str] = []
    for entry in entries:
        ver = parse_build_tools_version(entry)
        if ver is None:
            continue
        entry_dir = os.path.join(bt_dir, entry)
        if not os.path.isdir(entry_dir):
            continue
        binary = next(
            (
                os.path.join(entry_dir, exe)
                for exe in exe_names
                if os.path.isfile(os.path.join(entry_dir, exe))
                and os.access(os.path.join(entry_dir, exe), os.X_OK)
            ),
            None,
        )
        if binary is None:
            continue
        if ver < MIN_ZIPALIGN_VERSION_KEY:
            older_versions.append(entry)
            continue
        candidates.append((ver, binary))

    if not candidates:
        safe_older = ", ".join(_sanitize_label(v) for v in sorted(older_versions))
        detail = (
            f" (found only older versions lacking -P 16: {safe_older})"
            if older_versions
            else ""
        )
        raise FileNotFoundError(
            f"No executable zipalign from Android SDK build-tools >= "
            f"{'.'.join(str(x) for x in MIN_ZIPALIGN_BUILD_TOOLS)} found in {safe_bt_dir}{detail}"
        )

    candidates.sort(key=lambda item: item[0])
    return candidates[-1][1]


def run_zipalign_check(archive_path: str, zipalign_bin: str) -> list[str]:
    """Run `zipalign -c -P 16 -v 4` against an APK and return any errors."""
    safe_archive = _sanitize_label(archive_path)
    safe_bin = _sanitize_label(zipalign_bin)
    if not os.path.isfile(archive_path):
        return [f"{safe_archive}: archive file not found"]
    if not os.path.isfile(zipalign_bin) or not os.access(zipalign_bin, os.X_OK):
        return [f"zipalign binary not found or not executable: {safe_bin}"]

    try:
        proc = subprocess.run(
            [zipalign_bin, "-c", "-P", "16", "-v", "4", archive_path],
            capture_output=True,
            text=True,
            errors="replace",
            check=False,
        )
    except OSError as exc:
        return [f"failed to execute zipalign {safe_bin}: {_sanitize_label(str(exc))}"]

    if proc.returncode == 0:
        return []

    combined = "\n".join(part for part in (proc.stdout, proc.stderr) if part)
    bad_lines = [
        _sanitize_label(line.strip())
        for line in combined.splitlines()
        if "(BAD" in line
    ]
    if bad_lines:
        return [
            f"zipalign -c -P 16 failed for {safe_archive}: {line}"
            for line in bad_lines
        ]
    summary = _sanitize_label(
        " | ".join(line.strip() for line in combined.splitlines() if line.strip())[:400]
    )
    detail = f": {summary}" if summary else ""
    return [f"zipalign -c -P 16 exited with status {proc.returncode} for {safe_archive}{detail}"]


def inspect_archive(
    path: str,
    *,
    require_uncompressed: bool = False,
    require_libs: tuple[str, ...] | list[str] = (),
) -> tuple[list[str], list[str]]:
    """Inspect an APK or AAB zip archive; returns (checked_64bit_lib_names, errors)."""
    safe_path = _sanitize_label(path)
    errors: list[str] = []
    checked_libs: list[str] = []
    libs_by_abi: dict[str, set[str]] = {}
    seen_so_names: set[str] = set()

    try:
        with open(path, "rb") as raw_file, zipfile.ZipFile(raw_file, "r") as zf:
            for info in zf.infolist():
                name = info.filename
                safe_name = _sanitize_label(name)
                match_64 = ABI_64_RE.match(name)
                is_any_so = bool(ANY_SO_RE.match(name))
                if is_any_so:
                    if name in seen_so_names:
                        errors.append(f"{safe_name}: duplicate native library entry in archive")
                    seen_so_names.add(name)
                if require_uncompressed and is_any_so:
                    if info.compress_type != zipfile.ZIP_STORED:
                        errors.append(
                            f"{safe_name}: compressed (method={info.compress_type}), expected ZIP_STORED"
                        )
                    elif match_64:
                        data_offset = _zip_data_offset(raw_file, info)
                        if data_offset is None:
                            errors.append(
                                f"{safe_name}: invalid ZIP local file header at offset {info.header_offset}"
                            )
                        elif data_offset % PAGE_SIZE_16K != 0:
                            errors.append(
                                f"{safe_name}: uncompressed payload offset {data_offset} "
                                f"(0x{data_offset:x}) is not 16 KB aligned"
                            )
                if match_64:
                    abi, basename = match_64.group(1), match_64.group(2)
                    checked_libs.append(safe_name)
                    libs_by_abi.setdefault(abi, set()).add(basename)
                    data = zf.read(info)
                    errors.extend(check_elf64_load_alignment(data, name))
    except (zipfile.BadZipFile, OSError) as exc:
        return [], [f"{safe_path}: failed to read archive ({_sanitize_label(str(exc))})"]

    if not checked_libs:
        errors.append(
            f"{safe_path}: no 64-bit native libraries (arm64-v8a / x86_64 / riscv64) found"
        )
    else:
        for required in require_libs:
            for abi in sorted(libs_by_abi):
                if required not in libs_by_abi[abi]:
                    errors.append(
                        f"{safe_path}: required 64-bit library "
                        f"{_sanitize_label(required)} missing for ABI {abi}"
                    )

    return sorted(checked_libs), errors


def check_archive(
    path: str,
    *,
    require_uncompressed: bool = False,
    require_libs: tuple[str, ...] | list[str] = (),
) -> tuple[int, list[str]]:
    """Inspect an APK or AAB zip archive; returns (checked_64bit_libs_count, errors)."""
    checked_libs, errors = inspect_archive(
        path,
        require_uncompressed=require_uncompressed,
        require_libs=require_libs,
    )
    return len(checked_libs), errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", nargs="?", help="Path to the .apk or .aab file")
    parser.add_argument(
        "--require-uncompressed",
        action="store_true",
        help="Require all native .so entries to be stored uncompressed and 16 KB offset-aligned (APK check)",
    )
    parser.add_argument(
        "--require-lib",
        action="append",
        default=[],
        metavar="BASENAME",
        help="Require this shared library basename (e.g. librust_lib_totaldrop.so) in every 64-bit ABI",
    )
    parser.add_argument(
        "--zipalign",
        action="store_true",
        help="Also run Android SDK build-tools (>= 35.0.0) `zipalign -c -P 16 -v 4` against the APK",
    )
    parser.add_argument(
        "--zipalign-bin",
        default=None,
        metavar="PATH",
        help="Explicit path to the `zipalign` binary (implies --zipalign)",
    )
    parser.add_argument(
        "--print-zipalign",
        action="store_true",
        help="Print the resolved Android SDK build-tools (>= 35.0.0) `zipalign` path and exit",
    )
    args = parser.parse_args(argv)

    if args.print_zipalign:
        try:
            print(find_zipalign())
        except FileNotFoundError as exc:
            print(f"FAIL: {_sanitize_label(str(exc))}", file=sys.stderr)
            return 1
        return 0

    if not args.archive:
        parser.error("archive path is required unless --print-zipalign is specified")

    checked_libs, errors = inspect_archive(
        args.archive,
        require_uncompressed=args.require_uncompressed,
        require_libs=args.require_lib,
    )

    if args.zipalign or args.zipalign_bin is not None:
        if args.zipalign_bin is not None:
            zipalign_bin = args.zipalign_bin
        else:
            try:
                zipalign_bin = find_zipalign()
            except FileNotFoundError as exc:
                errors.append(_sanitize_label(str(exc)))
                zipalign_bin = None
        if zipalign_bin is not None:
            errors.extend(run_zipalign_check(args.archive, zipalign_bin))

    if errors:
        for err in errors:
            print(f"FAIL: {err}", file=sys.stderr)
        return 1

    print(
        f"16 KB ELF alignment ok: checked {len(checked_libs)} 64-bit shared libraries "
        f"in {_sanitize_label(args.archive)}"
    )
    for lib in checked_libs:
        print(f"  - {lib}")
    if args.zipalign or args.zipalign_bin is not None:
        print(f"zipalign -c -P 16 ok: {_sanitize_label(args.archive)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Bundle Debian 13 Qt 6.8 runtime libraries, plugins, and QML modules into an AppDir.

Uses architecture-independent ELF inspection (`readelf -d`, `readelf -l`) and
`patchelf --force-rpath --set-rpath` so both native builds (x86_64, aarch64)
and zero-QEMU cross-builds (armhf, ppc64le, riscv64, s390x) produce identical,
self-contained AppDir trees with zero LD_LIBRARY_PATH leakage into child
processes (#761, #726).
"""

from __future__ import annotations

import argparse
import fnmatch
import os
import shutil
import stat
import subprocess
import sys
from pathlib import Path

# Desktop platform plugins only; omits framebuffer/eglfs/vnc plugins so
# hardware input/DRM stacks (libinput, libmtdev, libts, libwacom) stay out.
ALLOWED_PLATFORM_PLUGINS = frozenset(
    {
        "libqwayland-generic.so",
        "libqwayland-egl.so",
        "libqxcb.so",
        "libqoffscreen.so",
        "libqminimal.so",
    }
)

ALLOWED_PLATFORM_THEMES = frozenset({"libqxdgdesktopportal.so"})

PLUGIN_DIRS = (
    "platforms",
    "platformthemes",
    "platforminputcontexts",
    "imageformats",
    "iconengines",
    "wayland-decoration-client",
    "wayland-graphics-integration-client",
    "wayland-shell-integration",
    "xcbglintegrations",
    "tls",
    "networkinformation",
)

QML_ENTRIES = (
    "QtQml",
    "QtQuick",
    "builtins.qmltypes",
)

# Core glibc + GCC runtime libraries copied ONLY into usr/lib-compat/ for the
# automatic fallback on older LTS hosts (Ubuntu 22.04, Debian 12, Rocky 9).
COMPAT_SONAME_PATTERNS = (
    "ld-linux*.so.*",
    "ld64.so.*",
    "ld.so.*",
    "libc.so.*",
    "libm.so.*",
    "libmvec.so.*",
    "libdl.so.*",
    "libpthread.so.*",
    "librt.so.*",
    "libresolv.so.*",
    "libanl.so.*",
    "libutil.so.*",
    "libstdc++.so.*",
    "libgcc_s.so.*",
)

# Libraries that MUST come from the host OS so GPU drivers (Mesa/NVIDIA/Vulkan),
# Wayland/X11 core protocols, D-Bus, fontconfig, and kernel/NSS ABI never clash.
HOST_ONLY_PATTERNS = (
    # OpenGL / EGL / Vulkan / DRM / GBM (libOpenGL.so.0 and libGLESv2.so.2 are
    # intentionally bundled: both are tiny vendor-neutral GLVND dispatch stubs
    # linking only host libGLdispatch.so.0 + libc.so.6, and libopengl0/libgles2
    # are often absent on minimal desktops that only ship libgl1 + libegl1).
    "libGL.so*",
    "libGLX.so*",
    "libGLdispatch.so*",
    "libEGL.so*",
    "libvulkan.so*",
    "libdrm.so*",
    "libdrm_*.so*",
    "libgbm.so*",
    # Core Wayland / X11 / ICE / SM (xcb-cursor/icccm/image/keysyms/etc. ARE bundled)
    "libwayland-client.so*",
    "libwayland-cursor.so*",
    "libwayland-egl.so*",
    "libwayland-server.so*",
    "libX11.so*",
    "libX11-xcb.so*",
    "libxcb.so.1*",
    "libXau.so*",
    "libXdmcp.so*",
    "libICE.so*",
    "libSM.so*",
    # System bus, fonts, kernel/security/NSS:
    # - GLib/GObject/GIO/libffi ARE bundled because Debian 13 Qt 6 and
    #   libpxbackend require GLib 2.80+ symbols (e.g. g_once_init_leave_pointer)
    #   absent on Ubuntu 22.04 and Debian 12.
    # - libmount.so.1, libblkid.so.1, and libselinux.so.1 ARE bundled because
    #   bundled libgio-2.0.so.0 requires MOUNT_2_40 (mnt_monitor_veil_kernel)
    #   from util-linux 2.40+, which is missing on Ubuntu 22.04, Ubuntu 24.04,
    #   and Debian 12; libmount.so.1 depends on libblkid.so.1 and
    #   libselinux.so.1, and libselinux.so.1 is absent by default on
    #   non-SELinux distros (Arch, Void, etc.). Bundling all three pulls zero
    #   new external SONAMEs (libpcre2-8.so.0 is already bundled) and stays
    #   within GLIBC_2.38.
    "libdbus-1.so*",
    "libfontconfig.so*",
    "libfreetype.so*",
    "libexpat.so*",
    "libz.so.1*",
    "libuuid.so*",
    "libcap.so*",
    "libsystemd.so*",
    "libudev.so*",
    "libnss_*.so*",
    "libasound.so*",
    "libpipewire-*.so*",
    "libpulse*.so*",
)


def validate_soname(soname: str) -> str:
    """Reject empty, relative, or path-containing SONAMEs before Path joining."""
    if (
        not soname
        or "/" in soname
        or "\\" in soname
        or "\0" in soname
        or soname in (".", "..")
    ):
        raise RuntimeError(f"unsafe DT_NEEDED SONAME: {soname!r}")
    return soname


def classify_soname(soname: str) -> str:
    """Return 'compat', 'host', or 'bundle' for a shared-library SONAME."""
    for pat in COMPAT_SONAME_PATTERNS:
        if fnmatch.fnmatch(soname, pat):
            return "compat"
    for pat in HOST_ONLY_PATTERNS:
        if fnmatch.fnmatch(soname, pat):
            return "host"
    return "bundle"


def parse_dt_needed(readelf_d_output: str) -> list[str]:
    """Extract DT_NEEDED SONAMEs from `readelf -d` output."""
    needed: list[str] = []
    for line in readelf_d_output.splitlines():
        if "(NEEDED)" not in line:
            continue
        start = line.find("[")
        end = line.find("]", start + 1)
        if start != -1 and end != -1:
            needed.append(line[start + 1 : end])
    return needed


def parse_interp(readelf_l_output: str) -> str | None:
    """Extract PT_INTERP program interpreter path from `readelf -l` output."""
    for line in readelf_l_output.splitlines():
        marker = "Requesting program interpreter:"
        if marker in line:
            after = line.split(marker, 1)[1].strip()
            if after.endswith("]"):
                after = after[:-1].strip()
            if after:
                return after
    return None


def relative_rpath(elf_path: Path, lib_dir: Path) -> str:
    """Compute a clean $ORIGIN-based RPATH pointing from elf_path's dir to lib_dir."""
    rel = os.path.relpath(lib_dir, elf_path.parent)
    if rel == ".":
        return "$ORIGIN"
    return f"$ORIGIN/{rel.replace(os.sep, '/')}"


def readelf_needed(path: Path) -> list[str]:
    out = subprocess.check_output(["readelf", "-dW", str(path)], text=True)
    return parse_dt_needed(out)


def readelf_interp(path: Path) -> str | None:
    out = subprocess.check_output(["readelf", "-lW", str(path)], text=True)
    return parse_interp(out)


def is_elf_file(path: Path) -> bool:
    if not path.is_file() or path.is_symlink():
        return False
    try:
        with path.open("rb") as fh:
            return fh.read(4) == b"\x7fELF"
    except OSError:
        return False


def copy_deref(src: Path, dst: Path, mode: int | None = None) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    real = src.resolve(strict=True)
    shutil.copyfile(real, dst)
    if mode is not None:
        os.chmod(dst, mode)
    else:
        st = real.stat()
        os.chmod(dst, stat.S_IMODE(st.st_mode) | 0o644)


def copy_qt_runtime(qt_dir: Path, dst_qt_dir: Path) -> list[Path]:
    """Copy required Qt 6 plugins and QML modules; return all copied ELF paths."""
    copied_elfs: list[Path] = []

    plugins_src = qt_dir / "plugins"
    plugins_dst = dst_qt_dir / "plugins"
    for subdir in PLUGIN_DIRS:
        src_dir = plugins_src / subdir
        if not src_dir.is_dir():
            continue
        dst_dir = plugins_dst / subdir
        for entry in sorted(src_dir.iterdir()):
            if not entry.name.endswith(".so"):
                continue
            if subdir == "platforms" and entry.name not in ALLOWED_PLATFORM_PLUGINS:
                continue
            if subdir == "platformthemes" and entry.name not in ALLOWED_PLATFORM_THEMES:
                continue
            target = dst_dir / entry.name
            copy_deref(entry, target, 0o755)
            copied_elfs.append(target)

    qml_src = qt_dir / "qml"
    qml_dst = dst_qt_dir / "qml"
    for rel in QML_ENTRIES:
        src = qml_src / rel
        if not src.exists():
            continue
        dst = qml_dst / rel
        if src.is_file():
            copy_deref(src, dst, 0o644)
        else:
            for dirpath, dirnames, filenames in os.walk(src):
                dirnames.sort()
                filenames.sort()
                dp = Path(dirpath)
                rel_dp = dp.relative_to(qml_src)
                for fn in filenames:
                    s_file = dp / fn
                    d_file = qml_dst / rel_dp / fn
                    if fn.endswith(".so"):
                        copy_deref(s_file, d_file, 0o755)
                        copied_elfs.append(d_file)
                    else:
                        copy_deref(s_file, d_file, 0o644)

    return copied_elfs


def find_library(soname: str, search_dirs: list[Path]) -> Path | None:
    soname = validate_soname(soname)
    for d in search_dirs:
        cand = d / soname
        if cand.exists():
            return cand
    return None


def bundle_appdir(appdir: Path, multiarch_dir: Path) -> None:
    appdir = appdir.resolve()
    multiarch_dir = multiarch_dir.resolve()

    usr_bin = appdir / "usr" / "bin"
    usr_lib = appdir / "usr" / "lib"
    usr_compat = appdir / "usr" / "lib-compat"
    usr_qt = usr_lib / "qt6"

    desktop_bin = usr_bin / "totaldrop-desktop"
    cli_bin = usr_bin / "totaldrop"
    for b in (desktop_bin, cli_bin):
        if not b.is_file():
            raise RuntimeError(f"missing binary: {b}")

    qt_src = multiarch_dir / "qt6"
    if not qt_src.is_dir():
        raise RuntimeError(f"missing Qt 6 directory: {qt_src}")

    # Copy Qt 6 plugins and QML modules first so their dependencies join the closure.
    qt_elfs = copy_qt_runtime(qt_src, usr_qt)

    # Search directories for target-architecture libraries (handles /usr/lib/<multiarch>,
    # /usr/lib/<multiarch>/libproxy for libpxbackend-1.0.so, and /lib/<multiarch>).
    multiarch_name = multiarch_dir.name
    search_dirs = [
        multiarch_dir,
        multiarch_dir / "libproxy",
        Path("/lib") / multiarch_name,
    ]

    compat_libs: dict[str, Path] = {}
    compat_queue: list[Path] = []
    compat_visited: set[Path] = set()

    # Copy the target dynamic linker (PT_INTERP) into usr/lib-compat/.
    interp = readelf_interp(desktop_bin)
    if interp:
        interp_name = validate_soname(Path(interp).name)
        interp_src = find_library(interp_name, search_dirs)
        if interp_src is None:
            cand = Path(interp)
            if cand.exists():
                interp_src = cand
        if interp_src is None:
            raise RuntimeError(
                f"could not locate dynamic linker {interp} in {search_dirs}"
            )
        interp_dst = usr_compat / interp_name
        copy_deref(interp_src, interp_dst, 0o755)
        compat_libs[interp_name] = interp_dst

    # Walk the transitive DT_NEEDED graph of binaries and bundled libraries.
    queue: list[Path] = [desktop_bin, cli_bin, *qt_elfs]
    visited: set[Path] = set()
    bundled_libs: dict[str, Path] = {}

    while queue:
        current = queue.pop()
        real_cur = current.resolve(strict=True)
        if real_cur in visited:
            continue
        visited.add(real_cur)

        for raw_soname in readelf_needed(real_cur):
            soname = validate_soname(raw_soname)
            kind = classify_soname(soname)
            if kind == "host":
                continue
            src = find_library(soname, search_dirs)
            if src is None:
                raise RuntimeError(
                    f"unresolved {kind} dependency '{soname}' required by '{current}'"
                )
            if kind == "compat":
                if soname not in compat_libs:
                    dst = usr_compat / soname
                    copy_deref(src, dst, 0o755)
                    compat_libs[soname] = dst
                    compat_queue.append(src)
                while compat_queue:
                    compat_cur = compat_queue.pop().resolve(strict=True)
                    if compat_cur in compat_visited:
                        continue
                    compat_visited.add(compat_cur)
                    # Do not pull host-only deps of compat libs into usr/lib,
                    # only transitive compat libs (e.g. libstdc++ -> libgcc_s, libm).
                    for raw_sub in readelf_needed(compat_cur):
                        sub = validate_soname(raw_sub)
                        if classify_soname(sub) != "compat":
                            continue
                        if sub not in compat_libs:
                            sub_src = find_library(sub, search_dirs)
                            if sub_src is None:
                                raise RuntimeError(
                                    f"unresolved compat dependency '{sub}' required by '{compat_cur}'"
                                )
                            sub_dst = usr_compat / sub
                            copy_deref(sub_src, sub_dst, 0o755)
                            compat_libs[sub] = sub_dst
                            compat_queue.append(sub_src)
            else:
                if soname not in bundled_libs:
                    dst = usr_lib / soname
                    copy_deref(src, dst, 0o755)
                    bundled_libs[soname] = dst
                    queue.append(src)

    # Rewrite RPATH (DT_RPATH via --force-rpath) to relative $ORIGIN paths
    # pointing at usr/lib so bundled libraries win over host LD_LIBRARY_PATH on
    # fast-path hosts while unbundled host libraries still fall through cleanly.
    elfs_to_patch = [desktop_bin, cli_bin, *sorted(bundled_libs.values()), *qt_elfs]
    for elf in elfs_to_patch:
        if not is_elf_file(elf):
            continue
        rpath = relative_rpath(elf, usr_lib)
        subprocess.check_call(
            ["patchelf", "--force-rpath", "--set-rpath", rpath, str(elf)]
        )

    # Write deterministic qt.conf beside the binaries so Qt 6 resolves plugins
    # and QML modules relative to the bundle prefix.
    qt_conf = usr_bin / "qt.conf"
    qt_conf.write_text(
        "[Paths]\n"
        "Prefix = ..\n"
        "Plugins = lib/qt6/plugins\n"
        "Imports = lib/qt6/qml\n"
        "Qml2Imports = lib/qt6/qml\n",
        encoding="utf-8",
    )
    os.chmod(qt_conf, 0o644)

    print(
        f"bundled {len(bundled_libs)} runtime libs, {len(compat_libs)} compat libs, "
        f"{len(qt_elfs)} Qt plugins/QML modules from {multiarch_dir}"
    )


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--appdir", required=True, type=Path, help="Path to AppDir root"
    )
    parser.add_argument(
        "--multiarch-dir",
        required=True,
        type=Path,
        help="Debian multiarch lib dir (e.g. /usr/lib/x86_64-linux-gnu)",
    )
    args = parser.parse_args(argv)
    bundle_appdir(args.appdir, args.multiarch_dir)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

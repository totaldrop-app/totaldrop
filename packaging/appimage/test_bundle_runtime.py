#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Unit tests for packaging/appimage/bundle_runtime.py."""

from __future__ import annotations

import importlib.util
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

MODULE_PATH = Path(__file__).resolve().with_name("bundle_runtime.py")
SPEC = importlib.util.spec_from_file_location("bundle_runtime", MODULE_PATH)
assert SPEC and SPEC.loader
bundle_runtime = importlib.util.module_from_spec(SPEC)
sys.modules["bundle_runtime"] = bundle_runtime
SPEC.loader.exec_module(bundle_runtime)


class BundleRuntimeTests(unittest.TestCase):
    def test_validate_soname_accepts_valid_and_rejects_unsafe(self) -> None:
        for good in (
            "libQt6Core.so.6",
            "ld-linux-x86-64.so.2",
            "libstdc++.so.6",
            "libmvec.so.1",
            "libpxbackend-1.0.so",
        ):
            self.assertEqual(bundle_runtime.validate_soname(good), good)

        for bad in (
            "",
            ".",
            "..",
            "/etc/passwd",
            "../escape.so",
            "dir/lib.so",
            "a\\b.so",
            "a\0b.so",
        ):
            with self.assertRaises(RuntimeError, msg=f"expected rejection for {bad!r}"):
                bundle_runtime.validate_soname(bad)

    def test_classify_compat_libs(self) -> None:
        for soname in (
            "ld-linux-x86-64.so.2",
            "ld-linux-aarch64.so.1",
            "ld-linux-armhf.so.3",
            "ld-linux-riscv64-lp64d.so.1",
            "ld64.so.2",
            "ld64.so.1",
            "libc.so.6",
            "libm.so.6",
            "libmvec.so.1",
            "libstdc++.so.6",
            "libgcc_s.so.1",
            "libresolv.so.2",
        ):
            self.assertEqual(bundle_runtime.classify_soname(soname), "compat", soname)

    def test_check_package_contents_leak_regex_matches_patterns(self) -> None:
        script = (
            MODULE_PATH.parents[1]
            .joinpath("check-package-contents.sh")
            .read_text(encoding="utf-8")
        )
        found = re.search(r"grep -Eq '\^usr/lib/\((ld-linux[^']*)\)\$'", script)
        self.assertIsNotNone(found, "leak regex not found in check-package-contents.sh")
        assert found is not None

        def translate(pattern: str) -> str:
            return "".join(
                "[^/]*" if c == "*" else ("\\" + c if c in ".+" else c) for c in pattern
            )

        patterns = (
            bundle_runtime.COMPAT_SONAME_PATTERNS + bundle_runtime.HOST_ONLY_PATTERNS
        )
        self.assertEqual(found.group(1), "|".join(translate(p) for p in patterns))
        leak = re.compile(r"^(" + found.group(1) + r")$")
        fillers = ("", "1", "0.3", "-16.1", "x86-64", "_amdgpu", "files", "test")
        names = {p.replace("*", fill) for p in patterns for fill in fillers} | {
            "libpulsecommon-16.1.so",
            "libGL.so",
            "libzstd.so.1",
            "libcap-ng.so.0",
            "libSMtest.so.1",
            "libQt6Core.so.6",
            "libxcb-cursor.so.0",
            "libwayland-foo.so.0",
            "libOpenGL.so.0",
            "libGLESv2.so.2",
        }
        for name in sorted(names):
            self.assertEqual(
                bool(leak.match(name)),
                bundle_runtime.classify_soname(name) != "bundle",
                name,
            )

    def test_classify_host_only_libs(self) -> None:
        for soname in (
            "libGL.so.1",
            "libEGL.so.1",
            "libGLX.so.0",
            "libGLdispatch.so.0",
            "libvulkan.so.1",
            "libdrm.so.2",
            "libgbm.so.1",
            "libwayland-client.so.0",
            "libwayland-egl.so.1",
            "libX11.so.6",
            "libX11-xcb.so.1",
            "libxcb.so.1",
            "libdbus-1.so.3",
            "libfontconfig.so.1",
            "libfreetype.so.6",
            "libsystemd.so.0",
            "libnss_files.so.2",
            "libasound.so.2",
        ):
            self.assertEqual(bundle_runtime.classify_soname(soname), "host", soname)

    def test_classify_bundled_qt_and_support_libs(self) -> None:
        for soname in (
            "libQt6Core.so.6",
            "libQt6Gui.so.6",
            "libQt6Qml.so.6",
            "libQt6Quick.so.6",
            "libQt6QuickControls2.so.6",
            "libQt6WaylandClient.so.6",
            "libQt6Svg.so.6",
            "libOpenGL.so.0",
            "libGLESv2.so.2",
            "libglib-2.0.so.0",
            "libgobject-2.0.so.0",
            "libgio-2.0.so.0",
            "libffi.so.8",
            "libmount.so.1",
            "libblkid.so.1",
            "libselinux.so.1",
            "libicui18n.so.76",
            "libicuuc.so.76",
            "libicudata.so.76",
            "libdouble-conversion.so.3",
            "libb2.so.1",
            "libmd4c.so.0",
            "libpcre2-16.so.0",
            "libxcb-cursor.so.0",
            "libxcb-icccm.so.4",
            "libxcb-keysyms.so.1",
            "libxkbcommon-x11.so.0",
            "libproxy.so.1",
            "libpxbackend-1.0.so",
        ):
            self.assertEqual(bundle_runtime.classify_soname(soname), "bundle", soname)

    def test_parse_dt_needed(self) -> None:
        sample = """
Dynamic section at offset 0x1000 contains 30 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libQt6Core.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x000000000000000e (SONAME)             Library soname: [libfoo.so.1]
"""
        self.assertEqual(
            bundle_runtime.parse_dt_needed(sample),
            ["libQt6Core.so.6", "libc.so.6"],
        )

    def test_parse_interp_all_arches(self) -> None:
        for interp in (
            "/lib64/ld-linux-x86-64.so.2",
            "/lib/ld-linux-aarch64.so.1",
            "/lib/ld-linux-armhf.so.3",
            "/lib64/ld64.so.2",
            "/lib/ld-linux-riscv64-lp64d.so.1",
            "/lib/ld64.so.1",
        ):
            sample = f"  INTERP 0x000318 [Requesting program interpreter: {interp}]\n"
            self.assertEqual(bundle_runtime.parse_interp(sample), interp)
        self.assertIsNone(bundle_runtime.parse_interp("no interpreter here"))

    def test_relative_rpath(self) -> None:
        lib = Path("/app/usr/lib")
        self.assertEqual(
            bundle_runtime.relative_rpath(Path("/app/usr/bin/totaldrop-desktop"), lib),
            "$ORIGIN/../lib",
        )
        self.assertEqual(
            bundle_runtime.relative_rpath(Path("/app/usr/lib/libQt6Core.so.6"), lib),
            "$ORIGIN",
        )
        self.assertEqual(
            bundle_runtime.relative_rpath(
                Path("/app/usr/lib/qt6/plugins/platforms/libqxcb.so"), lib
            ),
            "$ORIGIN/../../..",
        )
        self.assertEqual(
            bundle_runtime.relative_rpath(
                Path(
                    "/app/usr/lib/qt6/qml/QtQuick/Controls/Fusion/libqtquickcontrols2fusionstyleplugin.so"
                ),
                lib,
            ),
            "$ORIGIN/../../../../..",
        )

    def test_copy_qt_runtime_filters_plugins_and_themes(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            qt_src = root / "qt_src"
            qt_dst = root / "qt_dst"

            (qt_src / "plugins" / "platforms").mkdir(parents=True)
            (qt_src / "plugins" / "platformthemes").mkdir(parents=True)
            (qt_src / "plugins" / "imageformats").mkdir(parents=True)
            (qt_src / "qml" / "QtQuick" / "Controls" / "Fusion").mkdir(parents=True)

            # Allowed vs disallowed platform plugins & themes.
            (qt_src / "plugins" / "platforms" / "libqxcb.so").write_bytes(b"\x7fELFxcb")
            (qt_src / "plugins" / "platforms" / "libqoffscreen.so").write_bytes(
                b"\x7fELFoff"
            )
            (qt_src / "plugins" / "platforms" / "libqlinuxfb.so").write_bytes(
                b"\x7fELFfb"
            )
            (
                qt_src / "plugins" / "platformthemes" / "libqxdgdesktopportal.so"
            ).write_bytes(b"\x7fELFportal")
            (qt_src / "plugins" / "platformthemes" / "libqgtk3.so").write_bytes(
                b"\x7fELFgtk3"
            )
            (qt_src / "plugins" / "imageformats" / "libqsvg.so").write_bytes(
                b"\x7fELFsvg"
            )
            (qt_src / "qml" / "QtQuick" / "Controls" / "Fusion" / "qmldir").write_text(
                "module Fusion\n", encoding="utf-8"
            )
            (
                qt_src / "qml" / "QtQuick" / "Controls" / "Fusion" / "libfusion.so"
            ).write_bytes(b"\x7fELFfus")

            copied = bundle_runtime.copy_qt_runtime(qt_src, qt_dst)
            copied_names = {p.name for p in copied}

            self.assertEqual(
                copied_names,
                {
                    "libqxcb.so",
                    "libqoffscreen.so",
                    "libqxdgdesktopportal.so",
                    "libqsvg.so",
                    "libfusion.so",
                },
            )
            self.assertFalse(
                (qt_dst / "plugins" / "platforms" / "libqlinuxfb.so").exists()
            )
            self.assertFalse(
                (qt_dst / "plugins" / "platformthemes" / "libqgtk3.so").exists()
            )
            self.assertTrue(
                (
                    qt_dst / "qml" / "QtQuick" / "Controls" / "Fusion" / "qmldir"
                ).is_file()
            )

    def test_bundle_appdir_transitive_compat_single_interp_and_force_rpath(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            appdir = root / "appdir"
            multiarch = root / "multiarch" / "x86_64-linux-gnu"
            (appdir / "usr" / "bin").mkdir(parents=True)
            (multiarch / "qt6" / "plugins" / "platforms").mkdir(parents=True)

            desktop = appdir / "usr" / "bin" / "totaldrop-desktop"
            cli = appdir / "usr" / "bin" / "totaldrop"
            desktop.write_bytes(b"\x7fELFdesktop")
            cli.write_bytes(b"\x7fELFcli")
            (
                multiarch / "qt6" / "plugins" / "platforms" / "libqoffscreen.so"
            ).write_bytes(b"\x7fELFoff")

            # Synthetic libraries forming a 3-hop compat chain:
            # desktop -> libstdc++.so.6 -> libm.so.6 -> libmvec.so.1 -> libc.so.6 -> ld-linux-x86-64.so.2
            for libname in (
                "libQt6Core.so.6",
                "libstdc++.so.6",
                "libm.so.6",
                "libmvec.so.1",
                "libc.so.6",
                "ld-linux-x86-64.so.2",
            ):
                (multiarch / libname).write_bytes(b"\x7fELF" + libname.encode())

            needed_map = {
                "totaldrop-desktop": [
                    "libQt6Core.so.6",
                    "libstdc++.so.6",
                    "libGL.so.1",
                ],
                "totaldrop": ["libc.so.6"],
                "libqoffscreen.so": ["libQt6Core.so.6"],
                "libQt6Core.so.6": ["libstdc++.so.6", "libc.so.6"],
                "libstdc++.so.6": ["libm.so.6"],
                "libm.so.6": ["libmvec.so.1"],
                "libmvec.so.1": ["libc.so.6"],
                "libc.so.6": ["ld-linux-x86-64.so.2"],
                "ld-linux-x86-64.so.2": [],
            }

            copy_targets: list[str] = []
            orig_copy_deref = bundle_runtime.copy_deref

            def tracked_copy_deref(
                src: Path, dst: Path, mode: int | None = None
            ) -> None:
                copy_targets.append(dst.name)
                orig_copy_deref(src, dst, mode)

            patchelf_calls: list[list[str]] = []

            with (
                mock.patch.object(
                    bundle_runtime,
                    "readelf_interp",
                    return_value="/lib64/ld-linux-x86-64.so.2",
                ),
                mock.patch.object(
                    bundle_runtime,
                    "readelf_needed",
                    side_effect=lambda p: needed_map[p.name],
                ),
                mock.patch.object(
                    bundle_runtime, "copy_deref", side_effect=tracked_copy_deref
                ),
                mock.patch.object(
                    bundle_runtime.subprocess,
                    "check_call",
                    side_effect=lambda cmd: patchelf_calls.append(cmd),
                ),
            ):
                bundle_runtime.bundle_appdir(appdir, multiarch)

            # All transitive compat libs copied into usr/lib-compat/, none into usr/lib/.
            for compat_name in (
                "ld-linux-x86-64.so.2",
                "libstdc++.so.6",
                "libm.so.6",
                "libmvec.so.1",
                "libc.so.6",
            ):
                self.assertTrue(
                    (appdir / "usr" / "lib-compat" / compat_name).is_file(), compat_name
                )
                self.assertFalse(
                    (appdir / "usr" / "lib" / compat_name).exists(), compat_name
                )

            # PT_INTERP copied exactly once (not duplicated when encountered via libc DT_NEEDED).
            self.assertEqual(copy_targets.count("ld-linux-x86-64.so.2"), 1)

            # Bundled Qt lib placed in usr/lib/; host libGL skipped.
            self.assertTrue((appdir / "usr" / "lib" / "libQt6Core.so.6").is_file())
            self.assertFalse((appdir / "usr" / "lib" / "libGL.so.1").exists())

            # Every patchelf invocation must pass --force-rpath and an absolute resolved path.
            self.assertTrue(patchelf_calls)
            for cmd in patchelf_calls:
                self.assertEqual(cmd[:3], ["patchelf", "--force-rpath", "--set-rpath"])
                self.assertTrue(cmd[3].startswith("$ORIGIN"))
                self.assertTrue(cmd[4].startswith("/"))

    def test_bundle_appdir_raises_on_unresolved_compat_subdep(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            appdir = root / "appdir"
            multiarch = root / "multiarch" / "x86_64-linux-gnu"
            (appdir / "usr" / "bin").mkdir(parents=True)
            (multiarch / "qt6" / "plugins").mkdir(parents=True)

            (appdir / "usr" / "bin" / "totaldrop-desktop").write_bytes(
                b"\x7fELFdesktop"
            )
            (appdir / "usr" / "bin" / "totaldrop").write_bytes(b"\x7fELFcli")
            (multiarch / "libstdc++.so.6").write_bytes(b"\x7fELFstd")

            needed_map = {
                "totaldrop-desktop": ["libstdc++.so.6"],
                "totaldrop": [],
                "libstdc++.so.6": ["libmvec.so.999"],
            }
            with (
                mock.patch.object(bundle_runtime, "readelf_interp", return_value=None),
                mock.patch.object(
                    bundle_runtime,
                    "readelf_needed",
                    side_effect=lambda p: needed_map[p.name],
                ),
                self.assertRaisesRegex(
                    RuntimeError, "unresolved compat dependency 'libmvec.so.999'"
                ),
            ):
                bundle_runtime.bundle_appdir(appdir, multiarch)

    def test_bundle_appdir_rejects_unsafe_dt_needed_soname(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            appdir = root / "appdir"
            multiarch = root / "multiarch" / "x86_64-linux-gnu"
            (appdir / "usr" / "bin").mkdir(parents=True)
            (multiarch / "qt6" / "plugins").mkdir(parents=True)

            (appdir / "usr" / "bin" / "totaldrop-desktop").write_bytes(
                b"\x7fELFdesktop"
            )
            (appdir / "usr" / "bin" / "totaldrop").write_bytes(b"\x7fELFcli")

            with (
                mock.patch.object(bundle_runtime, "readelf_interp", return_value=None),
                mock.patch.object(
                    bundle_runtime, "readelf_needed", return_value=["../escape.so"]
                ),
                self.assertRaisesRegex(RuntimeError, "unsafe DT_NEEDED SONAME"),
            ):
                bundle_runtime.bundle_appdir(appdir, multiarch)


if __name__ == "__main__":
    unittest.main()

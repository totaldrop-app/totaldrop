# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests for the Caja extension, without Caja: `gi` is replaced by
# a stand-in that records what the extension asks of it.
#
#   python3 -I packaging/linux/file-managers/test_totaldrop_caja.py

import contextlib
import importlib.util
import io
import pathlib
import sys
import types
import unittest

HERE = pathlib.Path(__file__).resolve().parent
# Leave no __pycache__ next to the installed sources.
sys.dont_write_bytecode = True


class GLibError(Exception):
    pass


class FakeAppInfo:
    launched = []
    fail = False

    @classmethod
    def new(cls, desktop_id):
        cls.desktop_id = desktop_id
        return None if desktop_id == "missing.desktop" else cls()

    def launch_uris(self, uris, context):
        if FakeAppInfo.fail:
            raise GLibError("no")
        FakeAppInfo.launched.append((list(uris), context))
        return True


class FakeMenuItem:
    def __init__(self, name, label):
        self.name = name
        self.label = label
        self.handlers = []

    def connect(self, signal, handler):
        assert signal == "activate"
        self.handlers.append(handler)

    def activate(self):
        for h in self.handlers:
            h(self)


def load(language_names=("C",)):
    gi = types.ModuleType("gi")
    versions = []

    def require_version(name, version):
        if name == "Gdk":
            raise ValueError("no display in tests")
        versions.append((name, version))

    gi.require_version = require_version
    repo = types.ModuleType("gi.repository")
    repo.Gio = types.SimpleNamespace(DesktopAppInfo=FakeAppInfo)
    repo.GLib = types.SimpleNamespace(Error=GLibError, get_language_names=lambda: list(language_names))
    repo.GObject = types.SimpleNamespace(GObject=type("GObject", (), {}))
    repo.Caja = types.SimpleNamespace(MenuProvider=type("MenuProvider", (), {}), MenuItem=FakeMenuItem)
    gi.repository = repo
    sys.modules["gi"] = gi
    sys.modules["gi.repository"] = repo
    spec = importlib.util.spec_from_file_location("totaldrop_caja", HERE / "totaldrop_caja.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module._versions = versions
    return module


class FakeFile:
    def __init__(self, uri, activation=None):
        self.uri = uri
        self.activation = activation or uri

    def get_uri_scheme(self):
        return self.uri.split(":", 1)[0]

    def get_uri(self):
        return self.uri

    def get_activation_uri(self):
        return self.activation


class TestTotalDropCaja(unittest.TestCase):
    def setUp(self):
        FakeAppInfo.launched.clear()
        FakeAppInfo.fail = False

    def test_local_uris_filters_non_file_schemes(self):
        mod = load()
        self.assertIsNone(mod.local_uris([]))
        self.assertIsNone(mod.local_uris([FakeFile("")]))
        self.assertIsNone(mod.local_uris([FakeFile("smb://server/file.txt")]))
        self.assertIsNone(mod.local_uris([FakeFile("sftp://server/file.txt")]))
        self.assertIsNone(mod.local_uris([FakeFile("trash:///file.txt")]))
        self.assertIsNone(mod.local_uris([FakeFile("file:///tmp/ok.txt"), FakeFile("http://evil/x")]))
        uris = [
            "file:///tmp/a.txt",
            "file:///tmp/-rf%20%22x%22.txt",
            "file:///tmp/;%20rm%20-rf%20/",
        ]
        self.assertEqual(
            mod.local_uris([FakeFile(u) for u in uris]),
            uris,
        )

    def test_menu_item_activation(self):
        mod = load()
        provider = mod.TotalDropCajaMenu()
        items = provider.get_file_items(None, [FakeFile("file:///tmp/doc.pdf")])
        self.assertEqual(len(items), 1)
        self.assertEqual(items[0].name, "TotalDrop::send")
        self.assertEqual(items[0].label, "Send with TotalDrop")
        items[0].activate()
        self.assertEqual(len(FakeAppInfo.launched), 1)
        self.assertEqual(FakeAppInfo.launched[0][0], ["file:///tmp/doc.pdf"])

    def test_menu_item_labels_localization(self):
        mod = load(["tr_TR.UTF-8", "tr", "en_US", "en", "C"])
        provider = mod.TotalDropCajaMenu()
        items = provider.get_file_items([FakeFile("file:///tmp/doc.pdf")])
        if "tr" in mod.LABELS:
            self.assertEqual(items[0].label, mod.LABELS["tr"])


if __name__ == "__main__":
    unittest.main()

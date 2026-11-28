# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/third-party-licenses lists what the programs carry and each
licence text once.

    python3 -m unittest scripts/tests/test_third_party_licenses.py
"""

import importlib.machinery
import importlib.util
import os
import tempfile
import unittest

SCRIPTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
_loader = importlib.machinery.SourceFileLoader("tpl", os.path.join(SCRIPTS, "third-party-licenses"))
tpl = importlib.util.module_from_spec(importlib.util.spec_from_loader("tpl", _loader))
_loader.exec_module(tpl)


def dep(pkg, kind=None):
    return {"pkg": pkg, "dep_kinds": [{"kind": kind}]}


class ThirdPartyLicenses(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = self.tmp.name

        def crate(name, licence_text=None):
            folder = os.path.join(root, name)
            os.makedirs(folder)
            if licence_text:
                with open(os.path.join(folder, "LICENSE-MIT"), "w") as f:
                    f.write(licence_text)
            return {"id": name, "name": name, "version": "1.0.0", "license": "MIT",
                    "manifest_path": os.path.join(folder, "Cargo.toml")}

        self.meta = {
            "workspace_members": ["app"],
            "packages": [crate("app"), crate("a", "MIT text\n"), crate("b", "MIT  text"),
                         crate("built", "build"), crate("testonly", "dev")],
            "resolve": {"nodes": [
                {"id": "app", "deps": [dep("a"), dep("built", "build"), dep("testonly", "dev")]},
                {"id": "a", "deps": [dep("b")]},
                {"id": "b", "deps": []}, {"id": "built", "deps": []}, {"id": "testonly", "deps": []},
            ]},
        }

    def tearDown(self):
        self.tmp.cleanup()

    def test_normal_and_build_dependencies_are_carried_dev_ones_are_not(self):
        self.assertEqual(tpl.needed(self.meta, ["app"]), {"app", "a", "b", "built"})

    def test_the_workspace_itself_is_not_a_third_party(self):
        names = [e[0] for e in tpl.entries(self.meta, tpl.needed(self.meta, ["app"]))]
        self.assertEqual(names, ["a 1.0.0", "b 1.0.0", "built 1.0.0"])

    def test_the_same_text_is_written_once_with_whom_it_is_for(self):
        text = tpl.render(tpl.entries(self.meta, {"a", "b"}), "T")
        self.assertEqual(text.count("MIT text") + text.count("MIT  text"), 1)
        self.assertIn("LICENSE-MIT of: a 1.0.0, b 1.0.0", text)


if __name__ == "__main__":
    unittest.main()

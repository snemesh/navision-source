# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/check-hygiene, rule 1: an #[allow(...)] says why on its own line
(a `// why` comment after it or `reason = "..."` in it), and nothing else
on the line passes for a reason.

    python3 -m unittest scripts/tests/test_hygiene_allows.py
"""

import importlib.machinery
import importlib.util
import os
import shutil
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def hygiene(root):
    loader = importlib.machinery.SourceFileLoader("check_hygiene_allows", os.path.join(SCRIPTS, "check-hygiene"))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    loader.exec_module(module)
    module.ROOT = root
    return module


class Allows(unittest.TestCase):
    def found(self, *lines):
        tmp = tempfile.mkdtemp(prefix="hygiene-allows-")
        self.addCleanup(shutil.rmtree, tmp, True)
        os.makedirs(os.path.join(tmp, "crates", "x", "src"))
        with open(os.path.join(tmp, "crates", "x", "src", "lib.rs"), "w") as f:
            f.write("\n".join(lines) + "\n")
        return hygiene(tmp).allows(["crates/x/src/lib.rs"])

    def test_a_comment_or_a_reason_passes(self):
        self.assertEqual(self.found(
            "#[allow(dead_code)] // kept for the next protocol version",
            '#[allow(clippy::too_many_arguments, reason = "one per wire field")]',
            '#![expect(unused, reason = "generated")]',
            "    #[allow(clippy::type_complexity)] //! the callback's type is the API",
        ), [])

    def test_slashes_in_a_string_are_no_reason(self):
        bad = self.found('#[allow(dead_code)] const HOME: &str = "https://example.org";')
        self.assertEqual(len(bad), 1, bad)

    def test_a_name_with_reason_in_it_is_no_reason(self):
        bad = self.found("#[allow(clippy::too_many_arguments)] fn reasonable(a: u8) {}", '#[allow(unused)] let reason = "x";')
        self.assertEqual(len(bad), 2, bad)

    def test_an_empty_comment_or_reason_is_no_reason(self):
        bad = self.found("#[allow(dead_code)] //", '#[allow(dead_code, reason = "")]')
        self.assertEqual(len(bad), 2, bad)

    def test_an_attribute_inside_a_string_is_not_one(self):
        self.assertEqual(self.found('let src = "struct S {\\n    #[allow(dead_code)]\\n    b: u8,\\n}";'), [])


if __name__ == "__main__":
    unittest.main()

# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Every test file of scripts/tests/ is run by a workflow: ci.yml names its
tests one by one, and a file nobody named there runs nowhere.

    python3 -m unittest scripts/tests/test_tests_run.py
"""

import os
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


class Named(unittest.TestCase):
    def test_every_test_file_is_named_in_a_workflow(self):
        folder = os.path.join(ROOT, "ci", "reference", "workflows")
        text = ""
        for name in os.listdir(folder):
            with open(os.path.join(folder, name), encoding="utf-8") as f:
                text += f.read()
        tests = sorted(n for n in os.listdir(os.path.join(ROOT, "scripts", "tests")) if n.startswith("test_") and n.endswith(".py"))
        self.assertEqual([n for n in tests if "scripts/tests/" + n not in text], [],
                         "no workflow runs these: add `python3 -m unittest scripts/tests/<file>` to ci/reference/workflows/ci.yml")


if __name__ == "__main__":
    unittest.main()

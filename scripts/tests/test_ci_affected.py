# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/ci-affected: a check of a pull request's run is chosen when what
it runs of scripts/ changed, its helpers kept in a folder beside it too.

No cargo: the workspace is empty here, only the scripts decide.

    python3 -m unittest scripts/tests/test_ci_affected.py
"""

import importlib.machinery
import importlib.util
import os
import unittest

SCRIPTS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def affected():
    loader = importlib.machinery.SourceFileLoader("ci_affected", os.path.join(SCRIPTS, "ci-affected"))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    loader.exec_module(module)
    module.metadata = lambda: []
    return module


class Scripts(unittest.TestCase):
    def chosen(self, *changed):
        return affected().answer(list(changed))[2]

    def test_a_check_runs_when_its_script_changes(self):
        self.assertIn("check-remote-app", self.chosen("scripts/check-remote-app"))

    def test_a_check_runs_when_a_helper_in_its_folder_changes(self):
        self.assertEqual(self.chosen("scripts/check-remote-app.d/fixtures.py"), ["check-remote-app"])

    def test_another_checks_folder_runs_nothing_of_this_one(self):
        self.assertNotIn("check-remote-app", self.chosen("scripts/hygiene.d/waits.py"))
        self.assertEqual(self.chosen("scripts/tests/test_ci_pool.py"), [])


if __name__ == "__main__":
    unittest.main()

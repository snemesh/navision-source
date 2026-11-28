# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of `scripts/check-ci --lint` (`lint_problems`): every check of
the full set has a row in the CI baseline, a red one names its issue:
`python3 -m unittest scripts/tests/test_check_ci_lint.py`."""

import importlib.machinery
import importlib.util
import json
import os
import unittest

SCRIPTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")


def check_ci():
    loader = importlib.machinery.SourceFileLoader("check_ci", os.path.join(SCRIPTS, "check-ci"))
    spec = importlib.util.spec_from_loader(loader.name, loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


CI = check_ci()


class Lint(unittest.TestCase):
    def test_whole_baseline_passes(self):
        rows = {"check-a": {"status": "pass"}, "check-b": {"status": "fail", "issue": 7}, "check-c": {"status": "skip"}}
        self.assertEqual(CI.lint_problems(rows, ["check-a", "check-b", "check-c"]), [])

    def test_red_without_issue(self):
        for status in ("fail", "hung", "unstable"):
            got = CI.lint_problems({"check-a": {"status": status}}, ["check-a"])
            self.assertEqual(len(got), 1)
            self.assertIn("without its issue", got[0])

    def test_check_without_row(self):
        # The hole the issue rule had: a red check with no row at all passed.
        got = CI.lint_problems({"check-a": {"status": "pass"}}, ["check-a", "check-new"])
        self.assertEqual(len(got), 1)
        self.assertTrue(got[0].startswith("check-new: runs in the full set but has no row"))

    def test_row_of_a_gone_check(self):
        got = CI.lint_problems({"check-a": {"status": "pass"}, "check-gone": {"status": "pass"}}, ["check-a"])
        self.assertEqual(len(got), 1)
        self.assertTrue(got[0].startswith("check-gone: a row"))

    def test_repository_baseline(self):
        # What CI runs: the baseline in the tree covers the tree's full set.
        with open(os.path.join(CI.BASE_DIR, "checks.json")) as f:
            rows = json.load(f).get("checks", {})
        self.assertEqual(CI.lint_problems(rows, CI.checks_for("full")), [])


class OutDir(unittest.TestCase):
    """#1897: a check that refuses check-ci's OUT_DIR is red on the runner only (scripts/ci_out_dir.py)."""

    def test_strict_argparse_refuses_the_path(self):
        strict = 'parser = argparse.ArgumentParser(description=__doc__)\nparser.add_argument("--bin", type=Path)\n'
        self.assertIn("argparse", CI.ci_out_dir.refusal(strict))
        self.assertIsNone(CI.ci_out_dir.refusal(strict + 'parser.add_argument("out", nargs="?")\n'))

    def test_bare_unittest_takes_the_path_for_a_test(self):
        self.assertIn("unittest", CI.ci_out_dir.refusal("unittest.main(verbosity=2)\n"))
        self.assertIsNone(CI.ci_out_dir.refusal("unittest.main(argv=[sys.argv[0]], verbosity=2)\n"))

    def test_a_check_that_hands_its_arguments_on_is_judged_by_its_body(self):
        import tempfile
        with tempfile.TemporaryDirectory() as scripts:
            os.mkdir(os.path.join(scripts, "x_fixture"))
            with open(os.path.join(scripts, "check-x"), "w") as f:
                f.write('#!/usr/bin/env python3\nscript = Path(__file__).resolve().parent / "x_fixture" / "check.py"\n')
            with open(os.path.join(scripts, "x_fixture", "check.py"), "w") as f:
                f.write("unittest.main()\n")
            with open(os.path.join(scripts, "check-sh"), "w") as f:
                f.write("#!/usr/bin/env bash\n")
            got = CI.ci_out_dir.problems(scripts, ["check-x", "check-sh"], set())
            self.assertEqual(len(got), 1)
            self.assertTrue(got[0].startswith("check-x: ") and "x_fixture/check.py" in got[0], got)
            self.assertEqual(CI.ci_out_dir.problems(scripts, ["check-x"], {"check-x"}), [])

    def test_repository_checks_take_out_dir(self):
        # What CI runs: every Python check of the tree's full set takes the folder check-ci gives it.
        self.assertEqual(CI.ci_out_dir.problems(CI.SCRIPTS, CI.checks_for("full"), CI.rework.NO_OUT), [])


if __name__ == "__main__":
    unittest.main()

# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/check-docs never passes having checked nothing by mistake: a word
that is no package scope is refused, and the night's set (scripts/check-ci),
which gives every check a folder for its output, does not run it.

A cargo of the test's own: `metadata` answers an empty workspace, every call
is written down, nothing is built.

    python3 -m unittest scripts/tests/test_check_docs.py
"""

import importlib.machinery
import importlib.util
import os
import shutil
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CARGO = """#!/bin/sh
echo "cargo $*" >>"$CARGO_LOG"
case "$1" in metadata) echo '{"packages":[]}' ;; esac
"""


class CheckDocs(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="check-docs-")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        os.makedirs(os.path.join(self.tmp, "bin"))
        with open(os.path.join(self.tmp, "bin", "cargo"), "w") as f:
            f.write(CARGO)
        os.chmod(os.path.join(self.tmp, "bin", "cargo"), 0o755)
        self.log = os.path.join(self.tmp, "cargo.log")

    def run_docs(self, *args):
        env = dict(os.environ, CARGO_LOG=self.log, PATH=os.path.join(self.tmp, "bin") + os.pathsep + os.environ["PATH"])
        r = subprocess.run([os.path.join(SCRIPTS, "check-docs"), *args], env=env, capture_output=True, text=True, timeout=60)
        with open(self.log) as f:
            return r, [line.strip() for line in f if line.startswith("cargo doc")]

    def test_a_folder_for_output_is_not_a_scope(self):
        r, docs = self.run_docs(os.path.join(self.tmp, "out", "checks", "check-docs"))
        self.assertNotEqual(r.returncode, 0, "passed having run: %s\n%s" % (docs, r.stdout + r.stderr))
        self.assertEqual(docs, [])

    def test_no_package_changed_is_nothing_to_check(self):
        r, docs = self.run_docs("--locked")
        self.assertEqual((r.returncode, docs), (0, []), r.stdout + r.stderr)
        self.assertIn("nothing to check", r.stdout)

    def test_packages_are_documented_with_the_flags(self):
        r, docs = self.run_docs("-p", "nova-comp", "-p", "nova-remote-app", "--locked")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertEqual(docs, ["cargo doc --no-deps --document-private-items -p nova-comp --locked"])

    def test_the_nights_set_does_not_run_it(self):
        loader = importlib.machinery.SourceFileLoader("check_ci_docs", os.path.join(SCRIPTS, "check-ci"))
        ci = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
        loader.exec_module(ci)
        self.assertNotIn("check-docs", ci.checks_for("full"))


if __name__ == "__main__":
    unittest.main()

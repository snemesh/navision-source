# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What is a Rust file's code and what its tests, for the rules of
scripts/hygiene.d/ and for scripts/check-done (#2616): a `#[cfg(test)]`
item near the top of a file does not turn the rest of it into tests.

    python3 -m unittest scripts/tests/test_hygiene_split.py
"""

import importlib.machinery
import importlib.util
import os
import shutil
import sys
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(SCRIPTS, "hygiene.d"))
import _files  # noqa: E402


def load(name):
    """A script of scripts/ (or a rule of hygiene.d/) as a module."""
    loader = importlib.machinery.SourceFileLoader(name.replace("-", "_").replace("/", "_").replace(".", "_"), os.path.join(SCRIPTS, name))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    loader.exec_module(module)
    return module


EARLY_USE = """#[cfg(test)]
use std::time::Instant;

pub fn at(t: std::time::Instant) -> f32 { span(t.elapsed()) }

#[cfg(test)]
fn helper() { std::thread::sleep(D) }

pub fn more() {}

#[cfg(test)]
mod tests {
    fn t() {}
}
""".splitlines()


class Split(unittest.TestCase):
    def test_an_early_test_item_does_not_end_the_code(self):
        code, tests = _files.split_tests(EARLY_USE)
        self.assertEqual(code[3], EARLY_USE[3], "the code after `#[cfg(test)] use` is code")
        self.assertEqual(code[8], "pub fn more() {}")
        self.assertEqual([n for n, line in enumerate(code, 1) if line], [4, 9], "its lines keep their numbers, the tests' are blank")

    def test_the_tests_are_every_test_item_and_the_module(self):
        code, tests = _files.split_tests(EARLY_USE)
        start = len(EARLY_USE) - len(tests)
        self.assertEqual([start + i + 1 for i, line in enumerate(tests) if line.strip()], [1, 2, 6, 7, 11, 12, 13, 14])

    def test_a_test_module_kept_in_its_own_file_is_an_item(self):
        lines = ["#[cfg(test)]", "mod tests;", "", "pub fn draw() {}"]
        code, tests = _files.split_tests(lines)
        self.assertEqual(code, ["", "", "", "pub fn draw() {}"])
        self.assertEqual(tests, ["#[cfg(test)]", "mod tests;", "", ""])

    def test_a_file_as_most_are_written_splits_at_its_module(self):
        lines = ["fn a() {}", "", "#[cfg(test)]", "mod tests {", "    fn t() {}", "}"]
        self.assertEqual(_files.split_tests(lines), (lines[:2], lines[2:]))
        self.assertEqual(_files.split_tests(lines[:2]), (lines[:2], []))

    def test_a_rule_sees_the_code_after_an_early_test_item(self):
        tmp = tempfile.mkdtemp(prefix="hygiene-split-")
        self.addCleanup(shutil.rmtree, tmp, True)
        os.makedirs(os.path.join(tmp, "crates", "nova-dock", "src"))
        with open(os.path.join(tmp, "crates", "nova-dock", "src", "lib.rs"), "w") as f:
            f.write("\n".join(EARLY_USE) + "\n")
        found = load("hygiene.d/motion_clock.py").check(tmp)
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("crates/nova-dock/src/lib.rs:4:"), found)


class Debt(unittest.TestCase):
    def test_what_a_rule_found_late_stays_known_and_one_more_fails(self):
        hy = load("check-hygiene")
        known = {("r.py", "crates/a/src/x.rs"): 1}
        one = ["crates/a/src/x.rs:5: bad"]
        self.assertEqual(hy.past_debt("r.py", one, known), [])
        two = one + ["crates/a/src/x.rs:9: bad"]
        self.assertEqual(hy.past_debt("r.py", two, known), two)
        self.assertEqual(hy.past_debt("other.py", one, known), one, "another rule's failure in that file is new")
        self.assertEqual(hy.past_debt("r.py", ["crates/b/src/y.rs:1: bad"], known), ["crates/b/src/y.rs:1: bad"])


class Done(unittest.TestCase):
    def test_code_after_an_early_test_item_is_code(self):
        done = load("check-done")
        src = "#[cfg(test)]\nmod tests;\n\npub fn draw() {}\npub fn paint() { red() }\n"
        diff = "@@ -5 +5 @@\n-pub fn paint() { blue() }\n+pub fn paint() { red() }\n"
        change = done.split_change("crates/nova-shell-ui/src/a.rs", diff, src, src)
        self.assertEqual(change, (True, False))
        self.assertFalse(done.verdict([("crates/nova-shell-ui/src/a.rs", *change)], "")[1], "a visible change without a test does not pass")


if __name__ == "__main__":
    unittest.main()

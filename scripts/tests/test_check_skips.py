# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A check that cannot run here says so with exit status 77 and a `SKIP:`
line, never 0: scripts/check-rework and check-ci write 0 down as passed.

    python3 -m unittest scripts/tests/test_check_skips.py
"""

import ast
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SKIP_CODE = 77
# Ends the whole check as passed.
PASSED = re.compile(r"(sys\.)?exit\((0)?\)|raise SystemExit\((0)?\)")
# Checks whose skip is reached with nothing installed: PATH has python3 only.
BARE = ["check-keyring", "check-keyring-pam", "check-sound-policy", "check-wireplumber-fixes"]


def python_checks():
    for name in sorted(os.listdir(SCRIPTS)):
        path = os.path.join(SCRIPTS, name)
        if not name.startswith("check-") or not os.path.isfile(path):
            continue
        with open(path, encoding="utf-8", errors="replace") as f:
            src = f.read()
        if src.startswith("#!") and "python" in src.splitlines()[0]:
            yield name, src


def says_skip(node):
    """A `print(...)` whose words say the check is skipped."""
    return isinstance(node, ast.Expr) and isinstance(node.value, ast.Call) and getattr(node.value.func, "id", "") == "print" \
        and re.search(r"skip", ast.unparse(node), re.I) is not None


def skips_as_passed(src):
    """Lines where a check prints «skip» and then ends as passed: exit(0), or
    a `return` out of `main`."""
    found = []
    for scope in ast.walk(ast.parse(src)):
        for field in ("body", "orelse", "finalbody"):
            body = getattr(scope, field, None)
            if not isinstance(body, list):
                continue
            for i, node in enumerate(body):
                if not says_skip(node):
                    continue
                for after in body[i + 1:i + 3]:
                    text = ast.unparse(after)
                    if PASSED.fullmatch(text):
                        found.append(node.lineno)
    # `return` right after the word, in `main` itself (not in a part of the check).
    for fn in ast.walk(ast.parse(src)):
        if isinstance(fn, ast.FunctionDef) and fn.name == "main":
            for node in ast.walk(fn):
                body = getattr(node, "body", None)
                if isinstance(body, list):
                    found += [n.lineno for n, after in zip(body, body[1:]) if says_skip(n) and re.match(r"skip\b|\S*: skip\b|.*\bSKIP[,:]", _words(n)) and passes(after)]
    return sorted(set(found))


def passes(node):
    """A bare `return` or `return 0`: the check's main ends as passed."""
    return isinstance(node, ast.Return) and (node.value is None or (isinstance(node.value, ast.Constant) and node.value.value in (0, None)))


def _words(node):
    """The first string of a print, as written."""
    for part in ast.walk(node):
        if isinstance(part, ast.Constant) and isinstance(part.value, str):
            return part.value
    return ""


class Skips(unittest.TestCase):
    def test_no_check_skips_with_status_zero(self):
        bad = ["%s:%d" % (name, line) for name, src in python_checks() for line in skips_as_passed(src)]
        self.assertEqual(bad, [], "these say «skip» and end as passed; print `SKIP: why` and exit %d (headless_desk.skip)" % SKIP_CODE)

    def test_the_scan_finds_what_it_looks_for(self):
        self.assertEqual(skips_as_passed('import sys\nif x:\n    print("skip: no pipewire")\n    sys.exit(0)\n'), [3])
        self.assertEqual(skips_as_passed('def main():\n    if x:\n        print("check-x: SKIP, no tool")\n        return\n'), [3])
        self.assertEqual(skips_as_passed('def part():\n    print("  skip  Chrome is not installed")\n    return\n'), [], "a part of a check may be passed over")
        self.assertEqual(skips_as_passed('import sys\nprint("SKIP: no gpu")\nsys.exit(77)\n'), [])
        self.assertEqual(skips_as_passed('def main():\n    if x:\n        print("SKIP: not built")\n        return SKIP\n'), [])

    def test_a_check_with_nothing_to_run_on_says_skipped(self):
        tmp = tempfile.mkdtemp(prefix="check-skips-")
        self.addCleanup(shutil.rmtree, tmp, True)
        os.makedirs(os.path.join(tmp, "bin"))
        os.makedirs(os.path.join(tmp, "home"))
        os.symlink(sys.executable, os.path.join(tmp, "bin", "python3"))
        for name in BARE:
            with self.subTest(check=name):
                r = subprocess.run([os.path.join(tmp, "bin", "python3"), os.path.join(SCRIPTS, name), os.path.join(tmp, "out-" + name)],
                                   env={"HOME": os.path.join(tmp, "home"), "PATH": os.path.join(tmp, "bin")}, cwd=tmp,
                                   capture_output=True, text=True, timeout=60)
                self.assertEqual(r.returncode, SKIP_CODE, r.stdout + r.stderr)
                self.assertTrue(any(line.startswith("SKIP:") for line in r.stdout.splitlines()), r.stdout)


if __name__ == "__main__":
    unittest.main()

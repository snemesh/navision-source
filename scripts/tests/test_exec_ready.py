# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of `scripts/exec_ready.py` on real processes (#2463):
`python3 -m unittest scripts/tests/test_exec_ready.py`."""

import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
from exec_ready import NotStarted, start  # noqa: E402

# What scripts/check-releases runs: say "I run", then sleep until killed.
HOLD = ["-c", "echo; read -t 600 x <> <(:)"]


class Start(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="exec-ready-")
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        self.prog = os.path.join(self.tmp, "nova-comp")
        shutil.copy(shutil.which("bash"), self.prog)

    def held(self, argv):
        p = start(argv)
        self.addCleanup(p.wait)
        self.addCleanup(p.kill)
        return p

    def test_a_late_exec_is_waited_for(self):
        # The race of #2463 made wide: the child is something else (a
        # wrapper) for a while after Popen returned, and only then execs
        # the program. Reading /proc/PID/exe without the wait names `sh`.
        wrapper = os.path.join(self.tmp, "late")
        with open(wrapper, "w") as f:
            f.write('#!/bin/sh\nsleep 0.3\nexec "$@"\n')
        os.chmod(wrapper, 0o755)
        p = self.held([wrapper, self.prog] + HOLD)
        self.assertEqual(os.readlink("/proc/%d/exe" % p.pid), self.prog)

    def test_every_start_is_the_program_at_once(self):
        for _ in range(300):
            p = start([self.prog] + HOLD)
            exe = os.readlink("/proc/%d/exe" % p.pid)
            p.kill()
            p.wait()
            self.assertEqual(exe, self.prog)

    def test_a_program_that_dies_first_is_an_error_not_a_hang(self):
        with self.assertRaises(NotStarted) as e:
            start([self.prog, "-c", "exit 3"])
        self.assertIn("exit 3", str(e.exception))


if __name__ == "__main__":
    unittest.main()

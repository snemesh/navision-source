# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of the checks' waits (`scripts/headless_wait.py`) on real
processes: `python3 -m unittest scripts/tests/test_headless_wait.py`."""

import os
import subprocess
import sys
import time
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
from headless_wait import Activity, Stuck, idle, until  # noqa: E402


class Waits(unittest.TestCase):
    def test_a_true_condition_returns_at_once(self):
        self.assertEqual(until(lambda: 7, "seven"), 7)

    def test_a_process_waited_on_that_exits_ends_the_wait(self):
        p = subprocess.Popen(["sh", "-c", "exit 3"])
        p.wait()
        with self.assertRaises(Stuck) as e:
            until(lambda: False, "never", waiting_on=[p])
        self.assertIn("exited with 3", str(e.exception))

    def test_quiet_processes_end_a_wait_that_cannot_come(self):
        sleeper = subprocess.Popen(["sleep", "30"])
        try:
            t = time.monotonic()
            with self.assertRaises(Stuck) as e:
                until(lambda: False, "never", quiet=0.5)
            self.assertIn("nothing ran", str(e.exception))
            self.assertLess(time.monotonic() - t, 5)
        finally:
            sleeper.kill()
            sleeper.wait()

    def test_work_keeps_a_wait_going(self):
        # A busy child for ~1.2 s: a wait of quiet=0.5 outlasts it and ends after it.
        spin = subprocess.Popen([sys.executable, "-c", "import time\nt=time.time()\nwhile time.time()-t<1.2: pass"])
        try:
            t = time.monotonic()
            with self.assertRaises(Stuck):
                until(lambda: False, "never", quiet=0.5)
            self.assertGreater(time.monotonic() - t, 1.2)
        finally:
            spin.wait()

    def test_idle_waits_out_work(self):
        spin = subprocess.Popen([sys.executable, "-c", "import time\nt=time.time()\nwhile time.time()-t<0.8: pass"])
        took = idle(window=0.3)
        self.assertGreater(took, 0.8)
        spin.wait()

    def test_a_new_process_counts_as_work(self):
        a = Activity()
        before = a.sample()
        p = subprocess.Popen([sys.executable, "-c", "sum(range(10**6))\nimport time\ntime.sleep(1)"])
        time.sleep(0.4)
        ns, per = Activity.work(before, a.sample())
        p.kill()
        p.wait()
        self.assertIn(p.pid, per)
        self.assertGreater(ns, 0)


if __name__ == "__main__":
    unittest.main()

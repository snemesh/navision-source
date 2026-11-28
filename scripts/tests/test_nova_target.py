# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of the build slots (`scripts/nova-target`):
`python3 -m unittest scripts/tests/test_nova_target.py`."""

import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

TOOL = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "nova-target")
MB = 1 << 20
GIB = 1 << 30
# How long a lease holder may take to start on a loaded machine.
START = 30.0


class Slots(unittest.TestCase):
    def setUp(self):
        self.top = tempfile.mkdtemp(prefix="nova-target-test.")
        # Budget in GiB as the tool reads it; the reserve off: the test's disk is not ours to judge.
        self.env = dict(os.environ, NOVA_TARGETS=self.top, NOVA_TARGETS_BUDGET=str(3 * MB / GIB), NOVA_TARGETS_RESERVE="0")

    def tearDown(self):
        shutil.rmtree(self.top)

    def tool(self, *args, env=None):
        return subprocess.run([sys.executable, TOOL, *args], env=env or self.env, capture_output=True, text=True)

    def build(self, name, mb):
        """A run of slot `name` that writes `mb` MB into its target folder."""
        script = 'head -c %d /dev/zero > "$CARGO_TARGET_DIR/out"' % (mb * MB)
        r = self.tool("run", name, "--", "sh", "-c", script)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r

    def test_a_run_gets_its_slot_as_cargo_target_dir_and_its_exit(self):
        r = self.tool("run", "main", "--", "sh", "-c", 'echo "$CARGO_TARGET_DIR"; exit 3')
        self.assertEqual(r.returncode, 3)
        self.assertEqual(r.stdout.strip(), os.path.join(self.top, "main"))
        self.assertEqual(self.tool("path", "main").stdout.strip(), os.path.join(self.top, "main"), "the same slot again")

    def test_the_least_recently_used_slot_goes_when_the_budget_is_passed(self):
        self.build("old", 1)
        time.sleep(0.05)
        self.build("mid", 1)
        time.sleep(0.05)
        self.build("main", 1)
        self.assertEqual(sorted(os.listdir(self.top)), [".locks", ".meta", "main", "mid", "old"], "3 MB fit the budget")
        time.sleep(0.05)
        r = self.build("new", 1)
        self.assertNotIn("old", os.listdir(self.top), "the oldest went for the new one")
        self.assertIn("removed slot old", r.stderr, "and the run says so")
        self.assertIn("mid", os.listdir(self.top))
        # A slot reused moves to the front: the next to go is mid, not main.
        time.sleep(0.05)
        self.build("main", 1)
        time.sleep(0.05)
        self.build("more", 1)
        self.assertEqual(sorted(n for n in os.listdir(self.top) if not n.startswith(".")), ["main", "more", "new"])

    def test_a_slot_in_use_is_never_evicted(self):
        self.build("busy", 2)
        ready = os.path.join(self.top, "ready")
        # A command still running in its slot (and holding the lease).
        script = 'echo $$ > "%s.new"; mv "%s.new" "%s"; exec sleep 60' % (ready, ready, ready)
        holder = subprocess.Popen([sys.executable, TOOL, "run", "busy", "--", "sh", "-c", script], env=self.env)
        sleeper = None
        try:
            deadline = time.monotonic() + START
            while not os.path.exists(ready):
                self.assertLess(time.monotonic(), deadline, "the holder did not start")
                time.sleep(0.02)
            sleeper = int(open(ready).read())
            self.assertIn("в работе", self.tool("list").stdout)
            self.build("other", 2)
            self.assertIn("busy", os.listdir(self.top), "over the budget, but in use: it stays")
            self.assertEqual(self.tool("gc").returncode, 0)
            self.assertIn("busy", os.listdir(self.top))
            # The run is gone, what it started still holds the lease it was given.
            holder.kill()
            holder.wait()
            self.tool("gc")
            self.assertIn("busy", os.listdir(self.top), "a process the run left keeps the slot")
        finally:
            holder.kill()
            holder.wait()
            if sleeper:
                os.kill(sleeper, 9)
        none = dict(self.env, NOVA_TARGETS_BUDGET="0")
        deadline = time.monotonic() + START
        while not self.tool("gc", env=none).returncode and "busy" in os.listdir(self.top):
            self.assertLess(time.monotonic(), deadline, "the slot was not let go")
            time.sleep(0.05)

    def test_gc_evicts_down_to_the_budget_and_drop_removes_one(self):
        self.build("a", 2)
        time.sleep(0.05)
        self.build("b", 1)
        big = dict(self.env, NOVA_TARGETS_BUDGET="10")
        self.assertEqual(self.tool("gc", env=big).stderr, "", "within a big budget nothing goes")
        small = dict(self.env, NOVA_TARGETS_BUDGET=str(1.5 * MB / GIB))
        self.tool("gc", env=small)
        self.assertEqual(sorted(n for n in os.listdir(self.top) if not n.startswith(".")), ["b"])
        self.assertEqual(self.tool("drop", "b").returncode, 0)
        self.assertEqual(sorted(n for n in os.listdir(self.top) if not n.startswith(".")), [])
        self.assertIn("b", os.listdir(os.path.join(self.top, ".locks")), "the lease file stays: a waiter never locks a removed file")

    def test_a_name_is_a_plain_word(self):
        for bad in ("../x", ".hidden", "a/b", ""):
            self.assertNotEqual(self.tool("path", bad).returncode, 0, bad)


if __name__ == "__main__":
    unittest.main()

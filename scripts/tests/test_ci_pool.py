# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of check-ci's scheduler (`scripts/ci_pool.py`) with made-up
checks that only sleep: `python3 -m unittest scripts/tests/test_ci_pool.py`."""

import os
import sys
import threading
import time
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import ci_pool  # noqa: E402


class Fake:
    """Checks that take `secs` (scaled to a few ms) and end with `results`,
    a list per check (one per run); records the order, who ran beside whom."""

    def __init__(self, results=None, secs=None):
        self.results, self.secs = results or {}, secs or {}
        self.lock = threading.Lock()
        self.running, self.started, self.most, self.beside = set(), [], 0, {}

    def __call__(self, name, retry):
        with self.lock:
            self.started.append((name, retry))
            self.beside[name] = set(self.running) | self.beside.get(name, set())
            for other in self.running:
                self.beside[other] = self.beside.get(other, set()) | {name}
            self.running.add(name)
            self.most = max(self.most, len(self.running))
        time.sleep(self.secs.get(name, 1) * 0.002)
        with self.lock:
            self.running.discard(name)
            runs = self.results.get(name, ["pass"])
            st = runs.pop(0) if len(runs) > 1 else runs[0]
        return st, 1.0, "%s %s" % (name, st)


SECS = {"long": 100, "mid": 50, "short": 5, "tiny": 1, "timer": 20}


class PoolTest(unittest.TestCase):
    def run_pool(self, fake, names, alone=(), jobs=3):
        return ci_pool.run(names, set(alone), SECS, jobs, fake, say=lambda _: None)

    def test_longest_first_side_by_side_and_alone_after(self):
        fake = Fake(secs=SECS)
        got = self.run_pool(fake, ["tiny", "short", "timer", "mid", "long"], alone={"timer"})
        order = [n for n, _ in fake.started]
        self.assertEqual(order[:3], ["long", "mid", "short"], "the longest start first")
        self.assertEqual(order[-1], "timer", "the one that needs the machine runs last")
        self.assertEqual(fake.beside["timer"], set(), "and nothing runs beside it")
        self.assertEqual(fake.most, 3)
        self.assertEqual({n: g[0] for n, g in got.items()}, dict.fromkeys(SECS, "pass"))

    def test_one_job_runs_them_one_at_a_time(self):
        fake = Fake(secs=SECS)
        self.run_pool(fake, list(SECS), jobs=1)
        self.assertEqual(fake.most, 1)
        self.assertEqual([n for n, _ in fake.started], ["long", "mid", "timer", "short", "tiny"])

    def test_a_failure_beside_others_runs_again_alone(self):
        fake = Fake(results={"mid": ["fail", "pass"], "short": ["fail", "fail"]}, secs=SECS)
        got = self.run_pool(fake, ["long", "mid", "short", "tiny"])
        self.assertEqual(got["mid"][0], "flaky", "green alone: it needed its second run")
        self.assertEqual(got["short"][0], "fail", "red twice is red")
        self.assertEqual(got["mid"][3], "mid fail", "the first run's output is kept for the report")
        self.assertEqual(got["mid"][1], 2.0, "both runs' seconds")
        retries = [i for i, (_, retry) in enumerate(fake.started) if retry]
        self.assertEqual(len(retries), 2)
        self.assertTrue(all(i >= 4 for i in retries), "after every first run")
        self.assertEqual(fake.beside["mid"] - {"long", "short", "tiny"}, set())

    def test_an_alone_check_retries_at_once(self):
        fake = Fake(results={"timer": ["hung", "pass"]}, secs=SECS)
        got = self.run_pool(fake, ["timer", "tiny"], alone={"timer"})
        self.assertEqual(fake.started[-2:], [("timer", False), ("timer", True)])
        self.assertEqual(got["timer"][0], "flaky")
        self.assertEqual(got["timer"][3], "timer hung")

    def test_a_skip_is_not_run_again(self):
        fake = Fake(results={"mid": ["skip"]}, secs=SECS)
        got = self.run_pool(fake, ["mid", "tiny"])
        self.assertEqual(got["mid"][0], "skip")
        self.assertEqual(len(fake.started), 2)

    def test_unknown_checks_take_the_median_place(self):
        self.assertEqual(ci_pool.longest_first(["new", "long", "tiny"], SECS), ["long", "new", "tiny"])

    def test_default_jobs(self):
        self.assertEqual(ci_pool.default_jobs(2), 1)
        self.assertEqual(ci_pool.default_jobs(4), 1)
        self.assertEqual(ci_pool.default_jobs(8), 2)
        self.assertEqual(ci_pool.default_jobs(12), 3)
        self.assertEqual(ci_pool.default_jobs(64), ci_pool.MAX_JOBS)


if __name__ == "__main__":
    unittest.main()

# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""cpu_wait: the share of a main thread's runnable time it did not run."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import cpu_wait  # noqa: E402

MS = 1_000_000


def snap(threads, steal=(0, 0)):
    return {"threads": threads, "steal": steal}


class Hungry(unittest.TestCase):
    def test_run_queue_wait_is_the_share_of_runnable_time(self):
        got, steal = cpu_wait.hungry(snap({1: (100 * MS, 10 * MS)}), snap({1: (400 * MS, 110 * MS)}))
        self.assertAlmostEqual(got[1], 0.25)
        self.assertEqual(steal, 0.0)

    def test_steal_takes_its_share_of_the_running_time(self):
        a = snap({1: (0, 0)}, steal=(1000, 100_000))
        b = snap({1: (300 * MS, 100 * MS)}, steal=(1500, 101_000))
        got, steal = cpu_wait.hungry(a, b)
        self.assertAlmostEqual(steal, 0.5)
        self.assertAlmostEqual(got[1], 0.25 + 0.75 * 0.5)

    def test_a_thread_gone_or_asleep_is_not_hungry(self):
        a = snap({1: (100 * MS, 10 * MS), 2: (5 * MS, 1 * MS)})
        got, _ = cpu_wait.hungry(a, snap({2: (5 * MS, 1 * MS), 1: (0, 0)}))
        self.assertEqual(got, {1: 0.0, 2: 0.0})

    def test_steal_from_proc_stat(self):
        stat = "cpu  38631850 8208 3679332 349237298 317889 0 98327 9458127 0 0\ncpu0 1 2 3 4 5 6 7 8 0 0\n"
        steal, ticks = cpu_wait.steal_ticks(stat)
        self.assertEqual(steal, 9458127)
        self.assertEqual(ticks, 38631850 + 8208 + 3679332 + 349237298 + 317889 + 0 + 98327 + 9458127)
        self.assertEqual(cpu_wait.steal_ticks(""), (0, 0))

    def test_this_process_main_thread_is_read(self):
        ran, waited = cpu_wait.main_thread(os.getpid())
        self.assertGreater(ran, 0)
        self.assertGreaterEqual(waited, 0)
        self.assertEqual(cpu_wait.main_thread(2 ** 31 - 2), (0, 0))


def reading(t_ms, threads, ticks):
    """A `Timeline` reading: {process: {tid: (kind, ran, waited)}} at t_ms."""
    return t_ms * MS, threads, ticks


class Slices(unittest.TestCase):
    def test_busy_steal_is_of_the_busy_time_not_of_all(self):
        # user nice system idle iowait irq softirq steal: 10 busy, 10 stolen, 980 idle.
        a, b = (0,) * 8, (10, 0, 0, 980, 0, 0, 0, 10)
        self.assertAlmostEqual(cpu_wait.busy_steal(a, b), 0.5)
        self.assertEqual(cpu_wait.busy_steal(a, a), 0.0)

    def test_cpu_ticks_from_proc_stat(self):
        stat = "cpu  1 2 3 4 5 6 7 8 9 10\ncpu0 1 1 1 1 1 1 1 1 0 0\n"
        self.assertEqual(cpu_wait.cpu_ticks(stat), (1, 2, 3, 4, 5, 6, 7, 8))
        self.assertEqual(cpu_wait.cpu_ticks(""), (0,) * 8)

    def test_kinds_by_name_and_all_threads_together(self):
        self.assertEqual(cpu_wait.group("llvmpipe-11"), "llvmpipe")
        self.assertEqual(cpu_wait.group("nova-comp"), "nova-comp")
        a = reading(0, {"comp": {1: ("nova-comp", 0, 0), 2: ("llvmpipe", 0, 0)}}, (0,) * 8)
        # The main thread ran 18 ms and waited 2; a rasterizer waited 9 of 10.
        b = reading(20, {"comp": {1: ("nova-comp", 18 * MS, 2 * MS), 2: ("llvmpipe", 1 * MS, 9 * MS)}}, (0,) * 8)
        h = cpu_wait.slice_of(a, b)["hunger"]["comp"]
        self.assertAlmostEqual(h["nova-comp"], 0.1)
        self.assertAlmostEqual(h["llvmpipe"], 0.9)
        self.assertAlmostEqual(h["all"], 11 / 30)

    def test_a_short_burst_counts_for_its_time_not_diluted_in_the_run(self):
        # #1508: 1 s of 4 starved, the rest calm. Averaged over the run, the
        # main thread looked fed; the slices put a quarter of the step in it.
        slices = []
        for i in range(200):
            starved = 50 <= i < 100
            slices.append({"start": i * 20 * MS, "end": (i + 1) * 20 * MS, "steal": 0.0,
                           "hunger": {"comp": {"all": 0.8 if starved else 0.05}}})
        self.assertAlmostEqual(cpu_wait.starved_share(slices, 0, 4000 * MS, 0.5), 0.25)
        self.assertAlmostEqual(cpu_wait.starved_share(slices, 1000 * MS, 1500 * MS, 0.5), 1.0)
        self.assertEqual(cpu_wait.starved_share(slices, 2000 * MS, 4000 * MS, 0.5), 0.0)

    def test_steal_of_a_slice_takes_a_share_of_each_process(self):
        a = reading(0, {"comp": {1: ("nova-comp", 0, 0)}}, (0,) * 8)
        b = reading(20, {"comp": {1: ("nova-comp", 10 * MS, 0)}}, (6, 0, 0, 10, 0, 0, 0, 6))
        s = cpu_wait.slice_of(a, b)
        self.assertAlmostEqual(s["steal"], 0.5)
        self.assertAlmostEqual(s["hunger"]["comp"]["all"], 0.5)

    def test_this_process_threads_are_read(self):
        got = cpu_wait.threads(os.getpid())
        self.assertIn(os.getpid(), got)
        self.assertEqual(cpu_wait.threads(2 ** 31 - 2), {})

    def test_a_timeline_reads_slices_while_it_runs(self):
        import time
        # Waits for the slices themselves, not for a time they should fit in:
        # on a loaded runner 50 ms held one slice (run 45695339952). The guard
        # is long on purpose and only ends a sampler that reads nothing.
        guard = time.monotonic() + 60
        with cpu_wait.Timeline({"me": os.getpid()}, every=0.005) as tl:
            while len(tl.slices) < 3 and time.monotonic() < guard:
                time.sleep(0.005)
        self.assertGreater(len(tl.slices), 2)
        self.assertIn("me", tl.overall())
        procs, steal, late = tl.worst(tl.slices[0]["start"], tl.slices[-1]["end"])
        self.assertIn("all", procs["me"])


if __name__ == "__main__":
    unittest.main()

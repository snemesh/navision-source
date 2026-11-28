# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of the benchmark's pure parts (`scripts/benchmark`,
`scripts/bench_proc.py`, `scripts/bench_report.py`), no compositor:
`python3 -m unittest scripts/tests/test_benchmark.py`."""

import importlib.machinery
import importlib.util
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
_loader = importlib.machinery.SourceFileLoader("benchmark", os.path.join(HERE, "..", "benchmark"))
_spec = importlib.util.spec_from_loader("benchmark", _loader)
bm = importlib.util.module_from_spec(_spec)
_loader.exec_module(bm)
import bench_proc  # noqa: E402
import bench_report  # noqa: E402

LOG = """2026-11-06T08:00:00.000001Z \x1b[32m INFO\x1b[0m nova_comp::session::startup: startup \x1b[3mphase\x1b[0m\x1b[2m=\x1b[0m"theme and state" \x1b[3mms\x1b[0m\x1b[2m=\x1b[0m"9.0"
2026-11-06T08:00:00.1Z  INFO nova_comp::session::startup: startup phase="first frame" ms="400.0"
2026-11-06T09:00:00.0Z  INFO nova_comp::session::startup: startup phase="theme and state" ms="8.5"
2026-11-06T09:00:00.1Z  INFO nova_comp::session::startup: startup phase="backend" ms="120.2"
2026-11-06T09:00:00.2Z  INFO nova_comp::session::startup: startup phase="first frame" ms="310.4"
"""


class StartupTest(unittest.TestCase):
    def test_the_last_start_is_kept_with_colours_stripped(self):
        self.assertEqual(bm.startup_phases(LOG), [("theme and state", 8.5), ("backend", 120.2), ("first frame", 310.4)])

    def test_a_log_without_starts_gives_nothing(self):
        self.assertEqual(bm.startup_phases("nothing here\n"), [])


class RatesTest(unittest.TestCase):
    def snap(self, t, ticks, sw, gpu, pss):
        return {"t": t, "procs": {1: {"comm": "comp", "ticks": ticks, "switches": sw, "gpu": gpu, "pss_kb": pss, "rss_kb": pss}}}

    def test_per_second_costs_of_a_tree(self):
        a = self.snap(0.0, 0, {"1": 100}, {"7": 1_000_000}, 1024)
        b = self.snap(2.0, bench_proc.TICK, {"1": 300}, {"7": 5_000_000}, 2048)
        r = bench_proc.rates(a, b)
        self.assertEqual(r["cpu_ms_s"], 500.0)
        self.assertEqual(r["wakeups_s"], 100.0)
        self.assertEqual(r["gpu_ms_s"], 2.0)
        self.assertEqual(r["pss_mb"], 2.0)
        self.assertTrue(r["gpu"])

    def test_a_process_born_in_between_adds_memory_not_time(self):
        a = {"t": 0.0, "procs": {}}
        b = self.snap(1.0, 500, {"1": 5}, {}, 1024)
        r = bench_proc.rates(a, b)
        self.assertEqual((r["cpu_ms_s"], r["pss_mb"], r["gpu"]), (0.0, 1.0, False))

    def test_a_thread_that_ended_does_not_make_wakeups_negative(self):
        a = self.snap(0.0, 0, {"1": 100, "2": 900}, {}, 1024)
        b = self.snap(1.0, 0, {"1": 130, "3": 20}, {}, 1024)
        self.assertEqual(bench_proc.rates(a, b)["wakeups_s"], 50.0)


class ReportTest(unittest.TestCase):
    def test_every_part_renders_and_missing_ones_are_left_out(self):
        res = {
            "machine": {"commit": "abc", "cpu": "Ryzen", "threads": 24, "gpu": ["Radeon"], "load": [0.1, 0.2, 0.3]},
            "footprint": {"default": {"pss_mb": 300.0, "cpu_ms_s": 4.0, "wakeups_s": 30.0, "gpu_ms_s": 1.0,
                                      "procs": [{"comm": "nova-comp", "pss_mb": 200.0}], "startup": [["first frame", 300.0]]},
                          "still": {"error": "no sandbox"}},
            "compare": {"meta": {"pixels": "3840x2160"}, "desktops": {
                "novaos": {"label": "NovaOS", "first_window_ms": 300.0, "idle": {"pss_mb": 200.0}, "probe": {"hitch_ms_per_s": 0.0}},
                "gnome": {"label": "GNOME Shell", "error": "no socket"}}},
        }
        md = bench_report.markdown(res)
        self.assertIn("| NovaOS | 300.0 | 200.0 |", md)
        self.assertIn("ошибка: no socket", md)
        self.assertIn("| first frame | 300.0 |", md)
        self.assertNotIn("Плавность", md)


if __name__ == "__main__":
    unittest.main()

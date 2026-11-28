# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""gpu_hitch_judge: a release worse than the one before on the GPU, told
apart from the noise of a shared machine."""

import itertools
import json
import os
import random
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import gpu_hitch_judge as judge  # noqa: E402

R = "wheel.comp.render_avg_ms"
H = "open-close.probe.hitch_ms_per_s"
P = "smooth.probe.latency_p95_ms"
ELECTRON_PROFILE = ("frame stats 4.7s: main thread 6.6% cpu, frames 280 (full 0, content 280, wallpaper 0, cursor 0, empty 0), "
                    "hitch 7.08 ms/s (late 33.3 ms), reshaded 1.53 Mp/frame, gpu avg 0.60 max 1.98 ms, render avg 3.57 max 20.00 ms, "
                    "shown 280 (late 2), commit to screen 279 avg 15.97 max 28.75 ms")


def run(render=2.0, hitch=0.0, p95=17.0, frames=300):
    return {"scenarios": {"wheel": {"comp": {"render_avg_ms": render, "frames": frames}},
                          "open-close": {"probe": {"hitch_ms_per_s": hitch}},
                          "smooth": {"probe": {"latency_p95_ms": p95}}},
            "meta": {"gpu_neighbours": [], "compositors": 2}}


class Values(unittest.TestCase):
    def test_only_judged_numbers_each_run_a_value(self):
        got = judge.values([run(2.0), run(2.2)])
        self.assertEqual(got[R], [2.0, 2.2])
        self.assertIn(H, got)
        self.assertIn(P, got)
        self.assertNotIn("wheel.comp.frames", got, "counts of frames are read, not judged")


class Worse(unittest.TestCase):
    def test_a_cost_above_every_old_run_beyond_the_margin_is_worse(self):
        old = judge.values([run(2.0), run(2.1), run(2.2)])
        new = judge.values([run(3.0), run(3.1), run(3.2)])
        self.assertEqual(list(judge.worse(old, new)), [R])

    def test_one_new_run_inside_the_old_ones_is_not_worse(self):
        old = judge.values([run(2.0), run(2.1), run(2.2)])
        new = judge.values([run(2.1), run(3.1), run(3.2)])
        self.assertEqual(judge.worse(old, new), {})

    def test_within_the_margin_is_not_worse(self):
        old = judge.values([run(2.0), run(2.1), run(2.2)])
        new = judge.values([run(2.6), run(2.7), run(2.7)])  # 2.75 is 2.2 by 25 %
        self.assertEqual(judge.worse(old, new), {})

    def test_the_margin_and_the_floor_are_two_bars_not_their_sum(self):
        """#2632: the module's words promised `max(old) * (1 + MARGIN) + FLOOR`, the
        code (and check-hitch against its base, and docs/AUTO-INSTALL.md) asks
        for each bar apart."""
        old = judge.values([run(18.0), run(19.0), run(20.0)])
        new = judge.values([run(25.3), run(25.4), run(25.5)])  # past 25.0 (the margin) and past 20.5 (the floor), under 25.5 (their sum)
        self.assertEqual(list(judge.worse(old, new)), [R])
        self.assertNotIn("(1 + MARGIN) + FLOOR", judge.__doc__, "the words say what the code does")
        self.assertIn("`min(new) > max(old) + FLOOR`", judge.__doc__)

    def test_one_missed_vblank_more_is_the_grain_not_a_change(self):
        old = judge.values([run(hitch=0.0), run(hitch=0.0), run(hitch=0.0)])
        new = judge.values([run(hitch=3.3), run(hitch=3.3), run(hitch=3.3)])
        self.assertEqual(judge.worse(old, new), {})
        new = judge.values([run(hitch=6.7), run(hitch=6.7), run(hitch=13.4)])
        self.assertEqual(list(judge.worse(old, new)), [H])

    def test_better_is_never_worse(self):
        old = judge.values([run(3.0, 10, 20)] * 3)
        new = judge.values([run(1.0, 0, 16)] * 3)
        self.assertEqual(judge.worse(old, new), {})

    def test_one_run_tells_no_spread(self):
        self.assertEqual(judge.worse(judge.values([run(2.0)]), judge.values([run(9.0)] * 3)), {})


class Verdict(unittest.TestCase):
    old = judge.values([run(2.0), run(2.1), run(2.2)])
    slow = judge.values([run(3.0), run(3.1), run(3.2)])

    def test_same(self):
        self.assertEqual(judge.verdict(self.old, self.old), ("same", {}))

    def test_worse_once_asks_for_a_second_measure(self):
        kind, bad = judge.verdict(self.old, self.slow)
        self.assertEqual((kind, list(bad)), ("confirm", [R]))
        self.assertEqual(judge.scenarios(bad), ["wheel"])

    def test_worse_twice_is_a_regression(self):
        kind, bad = judge.verdict(self.old, self.slow, self.slow)
        self.assertEqual((kind, list(bad)), ("worse", [R]))
        self.assertEqual(len(bad[R][1]), 6, "both measures' runs are shown")

    def test_worse_once_only_is_noise(self):
        self.assertEqual(judge.verdict(self.old, self.slow, self.old)[0], "noise")


class Noise(unittest.TestCase):
    def test_runs_of_one_distribution_seldom_look_worse(self):
        """The bound the module states: among 2N runs of one cost, all N new
        above all N old is one split in C(2N, N); the margin cuts it more."""
        rnd = random.Random(1)
        hits = trials = 0
        for _ in range(300):
            draws = [run(rnd.gauss(2.0, 0.15)) for _ in range(6)]
            for idx in itertools.combinations(range(6), 3):
                old = judge.values([draws[i] for i in idx])
                new = judge.values([draws[i] for i in range(6) if i not in idx])
                hits += bool(judge.worse(old, new))
                trials += 1
        self.assertLess(hits / trials, 1 / 20)

    def test_a_regression_wider_than_the_noise_is_caught_every_time(self):
        rnd = random.Random(2)
        for _ in range(200):
            old = judge.values([run(rnd.gauss(2.0, 0.05)) for _ in range(3)])
            new = judge.values([run(rnd.gauss(3.0, 0.05)) for _ in range(3)])
            again = judge.values([run(rnd.gauss(3.0, 0.05)) for _ in range(3)])
            self.assertEqual(judge.verdict(old, new, again)[0], "worse")


class Shared(unittest.TestCase):
    def test_totals_are_attributed_to_the_scenario_or_the_legacy_snapshot(self):
        r = run()
        r["meta"].update(compositors=10, live=False)
        self.assertEqual(judge.hitch.compositor_count(r, "wheel"), "10 (до запуска headless)")
        r["meta"]["live"] = True
        self.assertEqual(judge.hitch.compositor_count(r, "wheel"), "10 (начало live-прогона)")
        r["scenarios"]["wheel"]["gpu_at_start"] = {"compositors": 3, "gpu_neighbours": ["steam"]}
        self.assertEqual(judge.hitch.compositor_count(r, "wheel"), "3 (сценарий)")
        self.assertEqual(judge.hitch.gpu_programs([r]), ["steam"])
        self.assertEqual(judge.hitch.compositor_count({}, "wheel"), "—")


class Report(unittest.TestCase):
    def test_2773_missing_scene_frames_cannot_clear_the_initial_signal(self):
        gpu = judge.load_script("gpu-hitch")
        def electron(frames, scene_frames, mp):
            comp = {"frames": frames, "full": scene_frames}
            if mp is not None:
                comp["reshaded_scene_mp"] = mp
            return {"scenarios": {"electron": {"steps": 20, "comp": comp}}}
        old = electron(295, 2, 1.21)
        initial = electron(295, 2, 4.33)
        without_scene = electron(275, 0, None)
        metric = "electron.comp.reshaded_scene_mp"
        env = {"gpu": "test"}
        base = {"sha": "9a3d9e9d", "values": judge.values([old] * 3), "env": env}
        first = [initial] * 3
        with tempfile.TemporaryDirectory() as tmp, patch.object(gpu, "REPORTS", tmp):
            for count in range(3):
                repeat = [initial] * count + [without_scene] * (3 - count)
                kind, bad = judge.verdict(base["values"], judge.values(first), judge.values(repeat))
                self.assertEqual((kind, list(bad)), ("incomplete", [metric]))
                path = Path(tmp, "report.md")
                gpu.write_report(path, "49141afe", base, kind, bad, first, repeat, env, tmp)
                text = path.read_text()
                self.assertIn("не проверен", text)
                self.assertIn(f"повтор {count}/3", text)
                self.assertNotIn("не подтвердился", text)
            self.assertEqual(judge.verdict(base["values"], judge.values(first), judge.values([old] * 3))[0], "noise")
            self.assertEqual(judge.verdict(base["values"], judge.values(first), judge.values(first))[0], "worse")

    def test_confirmed_metric_survives_an_unmeasured_metric_in_the_same_repeat(self):
        scene = "electron.comp.reshaded_scene_mp"
        render = "electron.comp.render_avg_ms"
        old = {scene: [1.21] * 3, render: [1.5] * 3}
        first = {scene: [4.33] * 3, render: [3.0] * 3}
        kind, bad = judge.verdict(old, first, {render: [3.0] * 3})
        self.assertEqual(kind, "worse")
        self.assertEqual(set(bad), {scene, render})

    def test_report_attributes_one_clock_frame_and_two_gesture_frames(self):
        gpu = judge.load_script("gpu-hitch")
        with tempfile.TemporaryDirectory() as tmp:
            for i, (count, marks) in enumerate([(1, "clock 1"), (2, "agent 2")], 1):
                folder = Path(tmp, "run-%d" % i)
                folder.mkdir()
                scenario = {"electron": {"comp": {"frames": 295, "full": count}}}
                (folder / "results.json").write_text(json.dumps({"scenarios": scenario}))
                (folder / "profile-lines.txt").write_text("electron: scene marked by [%s]\n" % marks)
            rows = gpu.frame_context(["electron"], [("повтор", gpu.read_runs(tmp))])
            self.assertTrue(any("1 (clock 1)" in row for row in rows))
            self.assertTrue(any("2 (agent 2)" in row for row in rows))

    def test_incomplete_measurement_returns_an_error_and_can_be_retried(self):
        gpu = judge.load_script("gpu-hitch")
        key = "electron.comp.reshaded_scene_mp"
        measured = {"scenarios": {"control": {"gesture_seed": 60}, "electron": {"gesture_seed": 70, "comp": {"reshaded_scene_mp": 4.33}}}}
        empty = {"scenarios": {"electron": {"comp": {"full": 0, "frames": 275}}}}
        with tempfile.TemporaryDirectory() as tmp, patch.object(gpu, "REPORTS", tmp), patch.object(sys, "argv", ["gpu-hitch"]), \
                patch.object(gpu, "installed", return_value="49141afe"), patch.object(gpu, "build_examples"), patch.object(gpu, "target"), \
                patch.object(gpu, "env_of_driver", return_value={"gpu": "test"}), patch.object(gpu, "say"), \
                patch.object(gpu, "load", side_effect=[None, {"values": {key: [1.21] * 3}, "sha": "9a3d9e9d"}]), \
                patch.object(gpu, "measure_without_game", side_effect=[[measured] * 3, [empty] * 3]) as measure, \
                patch.object(gpu, "save") as save, patch.object(gpu, "file_issue") as issue:
            with self.assertRaises(SystemExit) as stopped:
                gpu.main()
            self.assertEqual(stopped.exception.code, 2)
            self.assertTrue(Path(tmp, "gpu-hitch-49141afe", "report.md").is_file())
            self.assertEqual(measure.call_args.args[2], ["control", "electron"])
            self.assertEqual(measure.call_args.args[3], [{"control": 60, "electron": 70}] * 3)
            issue.assert_not_called()
            save.assert_not_called()

    def test_a_failed_setup_on_retry_cannot_reuse_previous_runs(self):
        gpu = judge.load_script("gpu-hitch")
        with tempfile.TemporaryDirectory() as tmp, patch.object(gpu.subprocess, "run", return_value=Mock(returncode=1)):
            Path(tmp, "summary.json").write_text("{}")
            for i in range(1, 4):
                folder = Path(tmp, "run-%d" % i)
                folder.mkdir()
                (folder / "results.json").write_text(json.dumps(run()))
            with self.assertRaisesRegex(SystemExit, "код 1"):
                gpu.measure(tmp, "unused")

    def test_2763_prints_both_series_and_distinguishes_the_three_clocks(self):
        gpu = judge.load_script("gpu-hitch")
        base_values = [1.42, 1.8, 1.68]
        first = [2.79, 2.47, 2.5]
        repeat = [2.48, 3.57, 2.47]
        def electron(value, count):
            return {"meta": {"live": False, "compositors": count}, "scenarios": {"electron": {"comp": {
                "frames": 280, "render_avg_ms": value, "commit_to_screen_avg_ms": 15.97, "shown": 280, "late": 2}}}}
        a = [electron(v, n) for v, n in zip(first, [2, 2, 1])]
        b = [electron(v, n) for v, n in zip(repeat, [10, 8, 6])]
        old = [electron(v, 1) for v in base_values]
        env = {"gpu": "test"}
        base = {"sha": "9a3d9e9d", "values": judge.values(old), "env": env}
        kind, bad = judge.verdict(base["values"], judge.values(a), judge.values(b))
        self.assertEqual(kind, "worse")
        with tempfile.TemporaryDirectory() as tmp, patch.object(gpu, "REPORTS", tmp):
            for i, r in enumerate(old, 1):
                folder = Path(tmp, "gpu-hitch-9a3d9e9d", "first", "run-%d" % i)
                folder.mkdir(parents=True)
                (folder / "results.json").write_text(json.dumps(r))
                (folder / "profile-lines.txt").write_text("electron: gpu avg 0.41 max 0.79 ms, render avg 1.42 max 9.86 ms\n")
            b[1]["scenarios"]["electron"]["comp"]["gpu_avg_ms"] = .6
            path = Path(tmp, "report.md")
            gpu.write_report(path, "82cee553", base, kind, bad, a, b, env, tmp)
            report = path.read_text()
            self.assertIn("1.42, 1.8, 1.68 | 2.79, 2.47, 2.5 | 2.48, 3.57, 2.47 | +49 % / +48 %", report)
            self.assertIn("electron | база 1 | 1.42 | 0.41 |", report)
            self.assertIn("electron | первый 1 | 2.79 | — |", report)
            self.assertIn("electron | повтор 2 | 3.57 | 0.6 | 15.97 | 2 / 280 | 8 (до запуска headless)", report)
            # A different series saved in the same archive is not the pinned base.
            base["values"]["electron.comp.render_avg_ms"][0] = 1.43
            gpu.write_report(path, "82cee553", base, kind, bad, a, b, env, tmp)
            self.assertNotIn("electron | база 1", path.read_text())

    def test_optional_gpu_query_comes_from_the_hardware_clock(self):
        comp = judge.hitch.parse_line(ELECTRON_PROFILE)
        self.assertEqual((comp["gpu_avg_ms"], comp["render_avg_ms"], comp["commit_to_screen_avg_ms"]), (0.60, 3.57, 15.97))
        self.assertNotIn("gpu_avg_ms", judge.hitch.parse_line(ELECTRON_PROFILE.replace("gpu avg 0.60 max 1.98 ms, ", "")))


class AnimatedFixture(unittest.TestCase):
    def test_filtered_run_replays_each_scenarios_original_gesture_stream(self):
        h, desk = judge.hitch, Mock()
        desk.ctl_json.return_value = []
        desk.window.return_value = None
        desk.wait_window.return_value = {"id": 1, "title": "hitch-probe", "drawn": True}
        desk.ctl.return_value = Mock(returncode=0, stdout="settled 402")
        seeds = {"control": 60, "electron": 70}
        with tempfile.TemporaryDirectory() as tmp, patch.object(h, "need"):
            r = h.Run(desk, tmp, live=False)
            Path(tmp, "probe.txt").touch()
            def measure(name, step, setup):
                r.gesture({"kind": "move", "to": {"x": 5, "y": 5}})
                self.assertEqual(desk.ctl.call_args.args[-1], seeds[name] + 1)
                r.res[name] = {}
            try:
                with patch.object(r, "measure", side_effect=measure), patch.object(r, "window", return_value={"id": 2}):
                    result = r.run(seeds.__contains__, replay=seeds)
                self.assertEqual({k: s["gesture_seed"] for k, s in result.items()}, seeds)
            finally:
                r.close()

    def test_initial_setup_waits_for_three_buffers_while_the_probe_keeps_drawing(self):
        h, desk = judge.hitch, Mock()
        desk.ctl_json.return_value = []
        desk.window.return_value = None
        desk.ctl.return_value = Mock(returncode=0, stdout="settled 402")
        shown = iter(["hitch-probe", "hitch-one", "hitch-two"])
        def wait_window(pred, alive):
            w = {"id": 1, "title": next(shown), "drawn": True}
            self.assertFalse(pred(dict(w, drawn=False)))
            self.assertTrue(pred(w))
            return w
        desk.wait_window.side_effect = wait_window
        with tempfile.TemporaryDirectory() as tmp, patch.object(h, "need"):
            r = h.Run(desk, tmp, live=False)
            Path(tmp, "probe.txt").touch()
            try:
                r.run(lambda name: False)
                self.assertEqual(desk.ctl.call_args_list.count(call("settle", "--own")), 3)
                desk.settle.assert_not_called()
            finally:
                r.close()

    def test_electron_waits_for_its_drawn_animated_page_and_shell_motion(self):
        h = judge.hitch
        desk = Mock()
        ready = {"id": 7, "app_id": "chromium", "title": "hitch-spin-ready", "drawn": True}
        def wait_window(pred, alive):
            self.assertFalse(pred(dict(ready, title="about:blank")))
            self.assertFalse(pred(dict(ready, drawn=False)))
            self.assertTrue(pred(ready))
            return ready
        desk.wait_window.side_effect = wait_window
        desk.ctl.return_value = Mock(returncode=0, stdout="settled 403", stderr="")
        desk.ctl_json.return_value = []
        with tempfile.TemporaryDirectory() as tmp, patch.object(h, "CHROME", "chromium"):
            r = h.Run(desk, tmp, live=False)
            try:
                self.assertTrue(r.electron_setup())
                self.assertIn("animationstart", Path(tmp, "spin.html").read_text())
                desk.ctl.assert_called_with("settle", "--own")
                r.gesture({"kind": "move", "to": {"x": 10, "y": 10}})
                r.settle("electron", placed=True)
                desk.ctl.assert_called_with("settle", "--own", int(h.CALM * 1000))
                r.settle("electron")
                desk.ctl.assert_called_with("settle", "--own")
                r.settle("files")
                desk.settle.assert_called_once_with()
                r.live = True
                r.settle("electron")
                self.assertEqual(desk.settle.call_count, 2)
                r.live = False
                desk.ctl.return_value.stdout = "unsettled 10000 (layout)"
                with self.assertRaisesRegex(SystemExit, "layout"):
                    r.settle("electron")
            finally:
                r.close()

    def test_electron_samples_processes_before_its_scroll_steps(self):
        h, desk = judge.hitch, Mock()
        desk.ctl.return_value = Mock(returncode=0, stdout="settled 400")
        with tempfile.TemporaryDirectory() as tmp, patch.object(h, "gpu_neighbours", return_value=([], 3)) as sample:
            r = h.Run(desk, tmp, live=False)
            r.counted = Mock(return_value=True)
            r.last_line = Mock(side_effect=["", ELECTRON_PROFILE])
            step = Mock(side_effect=lambda i: sample.assert_called_once_with())
            try:
                with patch.object(h, "CALM", 0), patch.object(h.time, "sleep"):
                    r.measure("electron", step)
                self.assertEqual(r.res["electron"]["gpu_at_start"], {"compositors": 3, "gpu_neighbours": []})
                self.assertEqual(step.call_count, h.COUNTED_STEPS["electron"])
                desk.ctl.assert_called_with("settle", "--own")
                desk.settle.assert_not_called()
            finally:
                r.close()


if __name__ == "__main__":
    unittest.main()

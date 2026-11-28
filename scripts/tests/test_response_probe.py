# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of the response plan's readers (`scripts/response_probe.py`,
`scripts/wl_debug.py`) on made-up lines: `python3 -m unittest
scripts/tests/test_response_probe.py`."""

import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import response_probe as rp  # noqa: E402
import wl_debug  # noqa: E402
import datetime  # noqa: E402

MS = 1_000_000


def probe(lines):
    f = tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False)
    f.write("\n".join(lines) + "\n")
    f.close()
    try:
        return rp.read(f.name)
    finally:
        os.unlink(f.name)


class InputTest(unittest.TestCase):
    def test_events_meet_the_frame_that_answered_them(self):
        # Two motions read at 100 and 104 ms, one frame shown at 116 ms
        # answers both; a key at 200 ms shown at 201 ms.
        run = probe([
            "# clock_id 1",
            "E 0 motion 99 %d" % (100 * MS),
            "E 1 motion 103 %d" % (104 * MS),
            "P %d %d 1 16666666 0 0 2 0 0 480 320" % (105 * MS, 116 * MS),
            "E 2 key 200 %d" % (200 * MS),
            "P %d %d 2 16666666 0 2 3 0 0 480 320" % (int(200.2 * MS), 201 * MS),
        ])
        s = rp.input_summary(run)
        self.assertEqual(s["clock"], "monotonic", "stamps within a second of the read are the same clock")
        self.assertEqual(s["motion"]["events"], 2)
        self.assertEqual(s["motion"]["frames"], 1)
        self.assertEqual(s["motion"]["recv_max_ms"], 16.0, "the older motion waited 16 ms")
        self.assertEqual(s["motion"]["event_max_ms"], 17.0, "its stamp was 1 ms before the read")
        self.assertEqual(s["key"]["recv_p50_ms"], 1.0)
        self.assertEqual(s["motion"]["unanswered"], 0)

    def test_compositor_clock_is_estimated_and_lost_events_counted(self):
        # NovaOS's own clock (since its start): stamps far from the read.
        run = probe([
            "E 0 motion 5000 %d" % (900_000 * MS),
            "E 1 motion 5010 %d" % (900_012 * MS),
            "P %d %d 1 0 0 0 1 0 0 480 320" % (900_001 * MS, 900_008 * MS),
            "D %d 1 2 0 0 480 320" % (900_013 * MS),
        ])
        s = rp.input_summary(run, kinds=("motion",))
        self.assertEqual(s["clock"], "estimated")
        self.assertEqual(s["clock_offset_ms"], 895_000.0, "the smallest read − stamp")
        self.assertEqual(s["motion"]["unanswered"], 1, "a discarded frame shows nothing")
        self.assertEqual(s["motion"]["event_p50_ms"], 8.0)

    def test_other_clock_is_refused(self):
        with self.assertRaises(SystemExit):
            probe(["# clock_id 0"])


class ResizeTest(unittest.TestCase):
    def test_configures_and_superseded(self):
        run = probe([
            "C 0 10 600 400 %d" % (10 * MS),
            "C 1 11 610 410 %d" % (12 * MS),
            "P %d %d 1 0 0 0 0 0 2 610 410" % (14 * MS, 30 * MS),
            "C 2 12 620 420 %d" % (40 * MS),
            "P %d %d 2 0 0 0 0 2 3 620 420" % (41 * MS, 50 * MS),
            "C 3 13 0 0 %d" % (60 * MS),
        ])
        s = rp.resize_summary(run)
        self.assertEqual(s["configures"], 3, "a configure without a size is not a resize")
        self.assertEqual(s["superseded"], 1, "600x400 was never drawn")
        self.assertEqual(s["configure_commit_p50_ms"], 2.0)
        self.assertEqual(s["configure_screen_max_ms"], 18.0)
        self.assertEqual(s["commit_screen_p50_ms"], 16.0)


class WlDebugTest(unittest.TestCase):
    def recs(self):
        lines = [
            (0, "[1234.567] -> xdg_wm_base#5.get_xdg_surface(new id xdg_surface#12, wl_surface#10)"),
            (1, "[1234.568][rs] <- xdg_toplevel@13.configure(800, 600, [])"),
            (2, "[1234.568] xdg_surface#12.configure(7)"),
            (3, " -> xdg_surface#12.ack_configure(7)"),
            (4, " -> wl_surface#10.attach(wl_buffer#20, 0, 0)"),
            (5, " -> wl_surface#10.damage_buffer(0, 0, 2147483647, 2147483647)"),
            (6, " -> wl_surface#10.commit()"),
            (7, " -> wl_surface#99.commit()"),
            (2007, " -> wl_surface#10.attach(wl_buffer#21, 0, 0)"),
            (2008, " -> wl_surface#10.damage_buffer(4, 4, 2, 16)"),
            (2009, " -> wl_surface#10.commit()"),
        ]
        out = []
        for t, line in lines:
            for kind, pat in wl_debug.RE.items():
                m = pat.search(line)
                if m:
                    out.append((t * MS, kind, m.groups()))
                    break
        return out

    def test_first_frame_ready_and_configure(self):
        recs = self.recs()
        self.assertEqual(wl_debug.toplevel_surfaces(recs), {"10"}, "the cursor surface #99 is not the window")
        self.assertEqual(wl_debug.first_frame(recs), 6 * MS)
        self.assertEqual(wl_debug.ready(recs, 1000 * MS, 64 * 64), 6 * MS, "the caret's damage after it does not count")
        (got,) = wl_debug.configures(recs)
        self.assertEqual(got, (2 * MS, 800, 600, 3 * MS, 6 * MS, False))


    def test_start_steps(self):
        line = 'nova-files: first frame shown steps="instance 0.4 connect 1.2 gl 30.1 draw 5.2 = 37.0 ms"'
        m = wl_debug.RE["steps"].search(line)
        got = wl_debug.start_steps([(0, "steps", m.groups())])
        self.assertEqual(got, {"instance": 0.4, "connect": 1.2, "gl": 30.1, "draw": 5.2, "total": 37.0})
        self.assertEqual(wl_debug.start_steps([]), {}, "an app without the line says nothing")

    def test_first_frame_from_the_apps_own_line(self):
        # As the log prints it: its own UTC stamp, ms quoted, steps not.
        line = '2026-10-27T12:59:45.780272Z  INFO nova_app::client::frame: first frame shown ms="33.8" size=(1138, 607) scale=2.0 steps=instance 0.1 gl 17.5 draw 8.5 = 33.8 ms\n'
        m = wl_debug.RE["steps"].search(line)
        recs = [(0, "steps", m.groups())]
        self.assertEqual(wl_debug.start_steps(recs), {"instance": 0.1, "gl": 17.5, "draw": 8.5, "total": 33.8})
        spawned = int(datetime.datetime(2026, 10, 27, 12, 59, 45, 746000, tzinfo=datetime.timezone.utc).timestamp()) * 10**9 + 746000 * 1000
        self.assertEqual(wl_debug.shown(recs, spawned), (34.3, 33.8), "34.3 ms from the spawn, 0.5 of them before main")
        self.assertIsNone(wl_debug.shown([], spawned))


if __name__ == "__main__":
    unittest.main()

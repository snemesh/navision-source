# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A check that reads a motion frame by frame moves it by frames (a ratchet).

A headless check that writes every frame (`nova-comp --frames DIR`) and
judges the frames of a motion (a fading, a window coming in) sees, on the
wall clock, whichever moments of the motion its frames happened to be
drawn at: on a quiet machine a frame every 30 ms, on a runner busy starting
a client the next one when the motion is nearly over, and the moment the
check looks for is never drawn (#1151: `check-programs-launch` red on a
train's batch, green on its repeat). With `Desk(by_frames=True)`
(NOVA_MOTION_FRAMES, `scripts/headless_desk.py`) each frame drawn moves
every motion by a 60th of a second, so the frames are the same steps on
any machine.

Counted, per file of `check_scripts()`: a `Desk(...)` whose arguments pass
`"--frames"` without `by_frames=True`.
"""

import os
import sys

# check-hygiene puts this folder on the path; run on its own (`-v`), it does it.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from _files import check_scripts, read  # noqa: E402

NAME = "frames-clock"
WHAT = "кадры движения (--frames) по настенным часам"
INSTEAD = "Desk(..., by_frames=True): движение идёт по нарисованным кадрам (NOVA_MOTION_FRAMES, scripts/headless_desk.py)"
HEADER = """Checks that read a motion's frames (nova-comp --frames) with the motion on the wall clock
(scripts/hygiene.d/frames_clock.py, #1151): pass by_frames=True to Desk instead."""


def calls(lines):
    """(line number, text) of each `Desk(` call, its arguments joined over
    the lines up to its closing parenthesis."""
    out = []
    for n, line in enumerate(lines, 1):
        at = line.find("Desk(")
        if at < 0 or line.lstrip().startswith(("#", "class ", "def ")):
            continue
        text, depth, k = "", 0, n - 1
        rest = line[at + len("Desk"):]
        while True:
            for ch in rest:
                text += ch
                depth += ch == "("
                depth -= ch == ")"
                if depth == 0:
                    break
            if depth == 0 or k + 1 >= len(lines):
                break
            k += 1
            rest = lines[k]
        out.append((n, text))
    return out


def count(root):
    found = {}
    for path in check_scripts(root):
        hits = [(n, "Desk" + text.split("\n")[0][:120]) for n, text in calls(read(root, path))
                if '"--frames"' in text and "by_frames=True" not in text]
        if hits:
            found[path] = hits
    return found


if __name__ == "__main__":
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    for path, hits in sorted(count(root).items()):
        for n, text in hits:
            print("%s:%d: %s" % (path, n, text))

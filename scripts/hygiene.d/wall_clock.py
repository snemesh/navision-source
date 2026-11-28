# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Headless checks wait for events, not for the wall clock (rule 9, a ratchet).

A check that sleeps a fixed time and hopes, stops NovaOS at a deadline or
fails on how long something took is right on a quiet machine and red on a
loaded one: on the CI VM a capture took 2 s and a picker's first frame 5 s
(#1091, #1092). What is counted, per file of `check_scripts()`:

- the compositor stopped by a timer: `--after N` beside `--screenshot`,
  a locker's `--exit-after N` (`--after` with `--bench` is a bench's, and
  stays);
- a bare `time.sleep(<number>)`;
- a timetable: `.at(<number>` (an action N seconds after a start);
- a deadline of the wall clock: `time.time() + N`, `time.monotonic() + N`;
- a judged upper bound of time: `ms`, `took`, `elapsed` or `secs` on the
  left of `<` / `<=` inside a `check(`.

The waits themselves live in `headless_wait.py` (and `headless_desk.py`
wraps them for a desk): they are not counted. Instead: `Desk.until`,
`Desk.expect`, `Desk.idle`, a client's line (`Client.wait_said`), the own
frame read back (`Desk.frame`), and times only printed on the software
renderer (`timed_check`). See docs/SANDBOX.md, «Ожидания — событиями».
"""

import os
import re
import sys

# check-hygiene puts this folder on the path; run on its own (`-v`), it does it.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from _files import check_scripts, read  # noqa: E402

NAME = "wall-clock"
WHAT = "ожидания по часам (sleep(N), .at(N), time()+N, выход по --after, пороги времени)"
INSTEAD = ("ждите события: Desk.until/expect/idle, строку клиента, кадр через Desk.frame (scripts/headless_wait.py); "
           "время на llvmpipe — только печатать (timed_check)")
HEADER = """Waits for the wall clock in the headless checks (scripts/hygiene.d/wall_clock.py, #1091 #1092):
the compositor stopped by --after, bare time.sleep(N), timetables .at(N), deadlines time()+N, judged time bounds.
Wait for the event instead: Desk.until/expect/idle (scripts/headless_wait.py)."""

# Where the waits are written once, for every check.
WAITS = {"scripts/headless_wait.py", "scripts/headless_desk.py"}

PATTERNS = [
    # The compositor stopped by a timer: `--after N` with a screenshot to take.
    re.compile(r"""["']--after["'].*["']--screenshot["']|["']--screenshot["'].*["']--after["']"""),
    re.compile(r"""["']--exit-after["']"""),
    re.compile(r"""\btime\.sleep\(\s*[\d.]+\s*\)"""),
    re.compile(r"""\.at\(\s*[\d.]+\s*[,)]"""),
    re.compile(r"""\btime\.(?:time|monotonic)\(\)\s*\+\s*[\w.(]"""),
    re.compile(r"""\bcheck\(.*\b\w*(?:ms|took|elapsed|secs)\w*\s*<=?\s*[\w.\[]"""),
]


def count(root):
    found = {}
    for path in check_scripts(root):
        if path in WAITS:
            continue
        hits = []
        for n, line in enumerate(read(root, path), 1):
            code = line.split("#", 1)[0] if not line.lstrip().startswith(("\"", "'")) else line
            if any(p.search(code) for p in PATTERNS):
                hits.append((n, line.strip()))
        if hits:
            found[path] = hits
    return found


if __name__ == "__main__":
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    total = 0
    for path, hits in sorted(count(root).items()):
        total += len(hits)
        if "-v" in sys.argv:
            for n, text in hits:
                print("%s:%d: %s" % (path, n, text))
        else:
            print(path, len(hits))
    print("total", total)

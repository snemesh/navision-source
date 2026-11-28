# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Motion between two moments is `nova_anim::clock::ago`/`between`, not
`span` of a wall-clock difference.

`span(now.saturating_duration_since(t))` and `span(t.elapsed())` move an
animation by the wall clock even when NOVA_MOTION_FRAMES asks motion to
move by frames drawn. Counted headless checks (`check-hitch`) set it so a
frame shades the same on a slow runner as on a fast one: one motion left on
the wall clock jumps further each late frame and shades more, and the
counts move with the runner's speed again (#1166). `span` stays for a span
with no moments to count frames between (one a server told), and Remote
Navision's code (its own crates, the compositor's `backend/remote/`) keeps
its clocks as they are.
"""

import re

from _files import read, rust_files, split_tests

REMOTE_AND_CLOCK = ("crates/nova-anim/", "crates/nova-remote", "crates/nova-comp/src/backend/remote/")
WALL = re.compile(r"\bspan\([^;]*(\.elapsed\(\)|saturating_duration_since\(|duration_since\()")


def check(root):
    bad = []
    for path in rust_files(root):
        if not path.startswith("crates/") or path.startswith(REMOTE_AND_CLOCK):
            continue
        code, _ = split_tests(read(root, path))
        for n, line in enumerate(code, 1):
            if WALL.search(line):
                bad.append(f"{path}:{n}: движение по разнице настенных часов — nova_anim::clock::ago(from, now)"
                           " (scripts/hygiene.d/motion_clock.py, #1166)")
    return bad

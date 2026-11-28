# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Key repeat goes by the compositor's event times, behind its answers (rule 9, #1227).

smithay-client-toolkit's `get_keyboard_with_repeat` repeats a held key on a
calloop timer armed by the clock of the moment the press was read: an app
starved past the repeat delay wakes to the due timer and to the release in
its socket, and the timer goes first — a letter typed twice on a loaded
machine. NovaOS's apps repeat with `nova-app`'s `client/repeat.rs`: a due
repeat first asks `wl_display.sync`, so a release sent before is read first,
and counts from the press's event time. A Wayland client of the workspace
that needs repeat takes that, not the toolkit's timer.
"""

import os
import re
import sys

# check-hygiene puts this folder on the path; run on its own (`-v`), it does it.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from _files import read, rust_files, split_tests  # noqa: E402

TIMER_REPEAT = re.compile(r"\bget_keyboard_with_repeat(?:_with_data)?\b")


def check(root):
    bad = []
    for path in rust_files(root):
        code, _ = split_tests(read(root, path))
        for i, line in enumerate(code):
            if TIMER_REPEAT.search(line) and not line.strip().startswith("//"):
                bad.append(
                    "%s:%d: повтор клавиш таймером sctk по часам чтения — он печатает букву дважды, когда приложение "
                    "голодает (#1227); повтор по времени событий и после wl_display.sync — crates/nova-app/src/client/repeat.rs"
                    % (path, i + 1)
                )
    return bad

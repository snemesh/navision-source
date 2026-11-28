# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Rust tests wait for events, not for the clock (a ratchet, #1156).

A test that sleeps a fixed time and then checks what another thread or task
has done by then is right on a quiet machine and red on a loaded one: the
canceller of `nova-voxd` had not taken speech 80 ms after it started when
the runtime's thread was held up (#1156). What is counted, in the tests of
every crate (the test module at a file's end, and files under `tests/`):

- `thread::sleep(` — the real clock, always;
- `time::sleep(` / `sleep_until(` — tokio's timers, unless the file's tests
  pause tokio's clock (`start_paused`, `time::pause()`): paused, time moves
  only when every task waits, and a sleep is an exact point in the order of
  events.

A sleep that is not a wait (a fake peer that is slow on purpose, a pace a
test sets) says so on its line: `// not a wait: <why>`.

Instead: wait for the event itself — what a channel says (`recv_timeout`
with a long guard named as one), a socket's answer, a process's end, a
window's `Frames::quiet`; or pause tokio's clock.
"""

import re

from _files import read, rust_files, split_tests

NAME = "test-sleeps"
WHAT = "сон по часам в тесте"
INSTEAD = ("ждите само событие: канал (recv_timeout с длинной страховкой), ответ сокета, конец процесса, "
           "Frames::quiet; или остановленные часы tokio (start_paused); сон не ради ожидания — `// not a wait: <почему>`")
HEADER = """
Sleeps in Rust tests (scripts/hygiene.d/test_sleeps.py, #1156): a test that sleeps and then checks
what another thread did by then fails on a loaded machine. Wait for the event, or pause tokio's clock.
"""

THREAD_SLEEP = re.compile(r"\bthread::sleep\(")
TOKIO_SLEEP = re.compile(r"\btime::sleep(_until)?\(|\bsleep_until\(")
PAUSED = re.compile(r"\bstart_paused\b|\btime::pause\(\)")
EXEMPT = "// not a wait:"


def count(root):
    found = {}
    for path in rust_files(root):
        lines = read(root, path)
        if "/tests/" in path:
            start, tests = 0, lines
        else:
            _, tests = split_tests(lines)
            start = len(lines) - len(tests)
        if not tests:
            continue
        paused = any(PAUSED.search(line) for line in tests)
        hits = []
        for i, line in enumerate(tests):
            text = line.strip()
            if text.startswith("//") or EXEMPT in line:
                continue
            if THREAD_SLEEP.search(line) or (not paused and TOKIO_SLEEP.search(line)):
                hits.append((start + i + 1, text))
        if hits:
            found[path] = hits
    return found

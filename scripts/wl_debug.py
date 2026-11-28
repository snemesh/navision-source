# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""An app's Wayland traffic read live from `WAYLAND_DEBUG=1`, stamped on
CLOCK_MONOTONIC as each line arrives (`time.monotonic_ns()`, the clock of
the probes and of wp_presentation), for the response checks
(`docs/TEST-PLAN.md`, «Отклик»): when an app committed its first frame,
when it was done drawing, how fast it answered a configure.

The debug lines' own stamps are not used: libwayland and wayland-rs both
print CLOCK_REALTIME µs cut to 32 bits. An app writes them to stderr
unbuffered, so the read stamp is within a pipe's hop of the event (well
under a ms); the reader thread keeps the pipe drained so the app never
blocks on it.

Both spellings are read: libwayland's `xdg_surface#12.configure(5)` and
wayland-rs's `xdg_surface@12.configure(5)`.
"""

import datetime
import re
import subprocess
import threading
import time

RE = {
    # Not Wayland: a nova-app app's own line at its first frame (resp-launch),
    # `2026-10-27T12:59:45.780272Z  INFO …: first frame shown ms="33.8" …
    # steps=instance 1.2 connect 3.4 … = N ms`: its time (UTC, µs), the
    # app's own ms since its main began, and the steps.
    "steps": re.compile(r'^(?:(\d{4}-\d\d-\d\dT[\d:.]+)Z\s+)?.*first frame shown(?:.*?\bms="?([\d.]+)"?)?.*steps="?([^"\n]*?)"?\s*$'),
    "role": re.compile(r"get_xdg_surface\(new id xdg_surface[@#](\d+), wl_surface[@#](\d+)\)"),
    "size": re.compile(r"xdg_toplevel[@#]\d+\.configure\((-?\d+), (-?\d+)"),
    "conf": re.compile(r"xdg_surface[@#](\d+)\.configure\((\d+)\)"),
    "ack": re.compile(r"xdg_surface[@#](\d+)\.ack_configure\((\d+)\)"),
    "attach": re.compile(r"wl_surface[@#](\d+)\.attach\((?:wl_buffer[@#]\d+|nil)"),
    "damage": re.compile(r"wl_surface[@#](\d+)\.damage(?:_buffer)?\((-?\d+), (-?\d+), (-?\d+), (-?\d+)\)"),
    "commit": re.compile(r"wl_surface[@#](\d+)\.commit\(\)"),
}


class Tap:
    """An app started with WAYLAND_DEBUG=1 whose lines are kept as
    (ns, kind, groups). Only the kinds above are kept: a browser prints
    thousands of other lines a second."""

    def __init__(self, argv, env, procs=None, debug=True):
        """`debug`: with WAYLAND_DEBUG=1; without it only the app's own
        lines are read (its first-frame line): printing every message slows
        a start by a few ms (Mesa's dmabuf format table alone is 600 lines)."""
        self.records = []
        self.lock = threading.Lock()
        env = dict(env, WAYLAND_DEBUG="1") if debug else {k: v for k, v in env.items() if k != "WAYLAND_DEBUG"}
        self.start = time.monotonic_ns()
        # The app's log lines carry the wall clock: its start on that clock.
        self.start_real = time.time_ns()
        self.proc = subprocess.Popen(argv, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.PIPE, text=True, errors="replace")
        if procs is not None:
            procs.append(self.proc)
        self.thread = threading.Thread(target=self._read, daemon=True)
        self.thread.start()

    def _read(self):
        for line in self.proc.stderr:
            now = time.monotonic_ns()
            # The log colours its fields even into a pipe.
            line = ANSI.sub("", line)
            for kind, pat in RE.items():
                m = pat.search(line)
                if m:
                    with self.lock:
                        self.records.append((now, kind, m.groups()))
                    break

    def alive(self):
        return self.proc.poll() is None

    def snapshot(self):
        with self.lock:
            return list(self.records)

    def stop(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=5)  # SIGTERM was sent; an app that ignores it is killed
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()


ANSI = re.compile(r"\x1b\[[0-9;]*m")
STEP = re.compile(r"([a-z_]+) ([\d.]+)")
TOTAL = re.compile(r"= ([\d.]+) ms")


def start_steps(recs):
    """{step: ms} of a nova-app app's start, from its first-frame line; {} without one."""
    for _, k, g in recs:
        if k == "steps":
            got = {name: float(v) for name, v in STEP.findall(g[2])}
            m = TOTAL.search(g[2])
            if m:
                got["total"] = float(m.group(1))
            return got
    return {}


def shown(recs, start_real):
    """(ms from `start_real` (wall clock ns, taken as the app was spawned)
    to its first-frame line's own stamp, the app's own ms since its main
    began) of a nova-app app; None without the line. The first is the first
    frame as the user waits for it, exec and the loader included; the line
    is stamped as the frame is handed to the compositor, so a slow pipe
    does not add to it."""
    for _, k, g in recs:
        if k == "steps" and g[0] and g[1]:
            at = datetime.datetime.fromisoformat(g[0]).replace(tzinfo=datetime.timezone.utc)
            ns = int(at.timestamp()) * 1_000_000_000 + at.microsecond * 1000
            return round((ns - start_real) / 1e6, 1), float(g[1])
    return None


def toplevel_surfaces(recs):
    """The wl_surface ids that carry an xdg_surface (windows, not cursors)."""
    return {g[1] for _, k, g in recs if k == "role"}


def first_frame(recs):
    """ns of the first commit of a window's surface after a buffer was attached to it."""
    tops = toplevel_surfaces(recs)
    attached = set()
    for t, k, g in recs:
        if k == "attach" and g[0] in tops:
            attached.add(g[0])
        elif k == "commit" and g[0] in attached:
            return t
    return None


def commits(recs, surfaces=None):
    """[(ns, damaged px)] of the commits of the window surfaces after an attach."""
    tops = surfaces or toplevel_surfaces(recs)
    out, damage, attached = [], {}, set()
    for t, k, g in recs:
        if k == "attach" and g[0] in tops:
            attached.add(g[0])
        elif k == "damage" and g[0] in tops:
            w, h = int(g[3]), int(g[4])
            # Damage of "all of it" comes as INT32_MAX: count it as huge.
            damage[g[0]] = damage.get(g[0], 0) + max(0, min(w, 1 << 16)) * max(0, min(h, 1 << 16))
        elif k == "commit" and g[0] in attached:
            out.append((t, damage.pop(g[0], 0)))
    return out


def ready(recs, quiet_ns, small_px):
    """ns of the last commit that redrew more than `small_px` (a caret or
    a spinner is less) before a pause of `quiet_ns` with no such commit; None
    while the app still draws. What a person calls "the window is there"."""
    big = [t for t, px in commits(recs) if px > small_px]
    for a, b in zip(big, big[1:]):
        if b - a >= quiet_ns:
            return a
    if big and time.monotonic_ns() - big[-1] >= quiet_ns:
        return big[-1]
    return None


def configures(recs, start=None, end=None):
    """[(received ns, w, h, acked ns or None, committed ns or None, superseded)]
    of the sized configures of the window received in [start, end): the
    commit is the first one of the configured surface after the ack."""
    role = {g[0]: g[1] for _, k, g in recs if k == "role"}
    out, size, waiting = [], None, {}
    for t, k, g in recs:
        if k == "size":
            size = (int(g[0]), int(g[1]))
        elif k == "conf" and size and size[0] > 0:
            if (start is None or t >= start) and (end is None or t < end):
                item = [t, size[0], size[1], None, None]
                out.append(item)
                waiting[(g[0], g[1])] = item
            size = None
        elif k == "ack" and (g[0], g[1]) in waiting:
            waiting[(g[0], g[1])][3] = t
        elif k == "commit":
            for key, item in list(waiting.items()):
                if role.get(key[0]) == g[0] and item[3] is not None:
                    item[4] = t
                    del waiting[key]
    # A configure the app never acked was superseded by a newer one before
    # it drew: that size never reached the screen.
    return [tuple(i) + (i[3] is None,) for i in out]

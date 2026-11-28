# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Waits of the headless checks: for an event, never for the wall clock.

A check that sleeps a fixed time and hopes is right on a quiet machine and
wrong on a loaded one: on the CI VM (llvmpipe, five runners and the builds
of other pull requests on 12 vCPUs, docs/CI-VM.md) a first frame took 5 s
where it takes 60 ms here (#1091, #1092). So a check waits for what it
checks, as Playwright's auto-waiting does for an element, and gives up
only when waiting longer cannot help:

- `until(cond, what, waiting_on=procs)` — `cond()`'s first truthy value.
  It raises `Stuck` at once when a process it waits on exits (with its
  code), and when nothing could make `cond` true any more: the check's
  processes neither ran nor waited for a CPU for `quiet` seconds
  ([`Activity`]). A process starved by the load waits in the run queue,
  which counts as work: a slow machine makes the wait longer, never
  wrong. Only work that goes on and on without `cond` coming (an
  animation that never ends, a client spinning) meets `LIVELOCK`.
- `idle()` — until the check's processes went quiet: what an action
  started (a frame, an app's redraw, a fade) is over, and a look at the
  screen sees where it came to. The compositor's own `settle` sees only
  damage, not a client that is still busy and has not committed yet.

The activity is read from /proc only (`/proc/PID/task/TID/schedstat`: the
time each thread ran and waited runnable), of the check's process tree
without the check itself (its polling is not the work it waits for).
"""

import os
import time

# Poll step: short against what a check waits for (a frame is 16 ms on a
# GPU, tenths of a second on llvmpipe), long enough that the nova-ctl
# calls of a condition do not load the compositor.
POLL = 0.1

# How long the check's processes must neither run nor wait for a CPU
# before a wait gives up on its condition: then nothing is going on that
# could still bring it. Longer than the gaps inside real work, which are
# timers of tenths of a second (a settle, a debounce, a double click);
# a scenario that waits for a timer of its own (nova-portal's `--idle 3`)
# passes `quiet=` past it. A starved process waits in the run queue,
# which is work: load never ends a wait by this.
QUIET = 5.0

# How long the processes must stay quiet for `idle()`: a frame and the
# timers between an action and its redraw (a debounce, a settle of 0.3 s)
# are inside it, so a look after it sees where the action came to.
IDLE_WINDOW = 1.0

# Below this share of one CPU (ran + waited runnable, over a poll step) the
# tree counts as quiet: a blinking caret, a top bar clock or the condition's
# own nova-ctl answers cost far less; a frame of llvmpipe, an app starting
# or a starved process far more.
BUSY_SHARE = 0.05

# The guard against a hang that keeps busy: work went on all along and the
# condition never came (an animation that never ends — the wallpaper's
# waves on a desk not made still, a client redrawing in a loop). Not a
# limit on real work: the longest wait the checks were seen to need is
# ~5 s (a first frame on the loaded CI VM, #1092), this is 24 times that,
# and a wait that sees quiet ends long before it. When it fires the check
# fails naming what it waited for, how long, the last value and the
# busiest processes, and goes on to its next step; the processes are left
# to the check's own cleanup.
LIVELOCK = 120.0


class Stuck(Exception):
    """A wait that cannot end well: what was awaited, and why it stopped."""


def _read(path):
    try:
        with open(path) as f:
            return f.read()
    except OSError:
        return None


def _children(pid):
    """Child pids of every thread of `pid` (/proc/PID/task/TID/children)."""
    kids = []
    try:
        tids = os.listdir("/proc/%d/task" % pid)
    except OSError:
        return kids
    for tid in tids:
        text = _read("/proc/%d/task/%s/children" % (pid, tid))
        kids.extend(int(k) for k in (text or "").split())
    return kids


def _comm(pid):
    return (_read("/proc/%d/comm" % pid) or "?").strip()


class Activity:
    """The CPU work of `root`'s descendants (not `root` itself): per thread,
    the time it ran plus the time it waited runnable for a CPU."""

    def __init__(self, root=None):
        self.root = root or os.getpid()

    def tree(self):
        seen, todo = [], _children(self.root)
        while todo:
            pid = todo.pop()
            if pid not in seen:
                seen.append(pid)
                todo.extend(_children(pid))
        return seen

    def sample(self):
        """{(pid, tid): ns run + waited} of every thread of the tree now."""
        got = {}
        for pid in self.tree():
            try:
                tids = os.listdir("/proc/%d/task" % pid)
            except OSError:
                continue
            for tid in tids:
                f = (_read("/proc/%d/task/%s/schedstat" % (pid, tid)) or "").split()
                if len(f) >= 2:
                    got[(pid, int(tid))] = int(f[0]) + int(f[1])
        return got

    @staticmethod
    def work(before, after):
        """ns of work between two samples, and per pid. A thread new in
        `after` counts whole: a process that started is work."""
        per = {}
        for key, ns in after.items():
            d = ns - before.get(key, 0)
            if d > 0:
                per[key[0]] = per.get(key[0], 0) + d
        return sum(per.values()), per


def busiest(per, n=3):
    """The `n` processes that worked most, as «name (pid) ms»."""
    top = sorted(per.items(), key=lambda kv: -kv[1])[:n]
    return ", ".join("%s (%d) %.0f ms" % (_comm(pid), pid, ns / 1e6) for pid, ns in top) or "none"


def _exited(procs, what):
    """Raise `Stuck` when a process of `procs` (Popen objects) has exited."""
    for p in procs:
        code = p.poll()
        if code is not None:
            name = os.path.basename(str(p.args[0] if isinstance(p.args, (list, tuple)) else p.args))
            raise Stuck("%s exited with %s while waiting for %s" % (name, code, what))


class _Watch:
    """The check's processes between two looks: whether they worked (ran or
    waited for a CPU above BUSY_SHARE of the time between), and how much
    each did all along (for the message of a wait that never ends)."""

    def __init__(self, activity):
        self.activity = activity or Activity()
        self.start = self.at = time.monotonic()
        self.before, self.busy = self.activity.sample(), {}

    def step(self):
        """Sleep a poll step, then whether there was work since the last."""
        time.sleep(POLL)
        now, after = time.monotonic(), self.activity.sample()
        ns, per = Activity.work(self.before, after)
        worked = ns > BUSY_SHARE * (now - self.at) * 1e9
        if worked:
            for pid, d in per.items():
                self.busy[pid] = self.busy.get(pid, 0) + d
        self.before, self.at = after, now
        return worked

    def waited(self):
        return self.at - self.start


def until(cond, what, waiting_on=(), quiet=QUIET, activity=None, show=None):
    """`cond()`'s first truthy value. Raises `Stuck` when a process of
    `waiting_on` (Popen objects) exits first, when the check's processes
    stay quiet for `quiet` seconds without it, or after LIVELOCK seconds of
    work that never brings it. `show()` describes the state for the
    message (else the last value of `cond`)."""
    watch = _Watch(activity)
    last_work = watch.at
    while True:
        got = cond()
        if got:
            return got
        _exited(waiting_on, what)
        if watch.step():
            last_work = watch.at
        last = show() if show else repr(got)
        if watch.at - last_work > quiet:
            raise Stuck("%s did not come: nothing ran for %.1f s (waited %.1f s); last: %s" % (what, quiet, watch.waited(), last))
        if watch.waited() > LIVELOCK:
            raise Stuck("%s did not come in %.0f s of work; last: %s; busiest: %s" % (what, watch.waited(), last, busiest(watch.busy)))


def idle(what="the screen to settle", waiting_on=(), window=IDLE_WINDOW, activity=None):
    """Until the check's processes did no work for `window` seconds.
    Raises `Stuck` when a process of `waiting_on` exits, or after LIVELOCK
    seconds of work that never stops (the busiest processes named)."""
    watch = _Watch(activity)
    quiet_since = watch.at
    while True:
        _exited(waiting_on, what)
        if watch.step():
            quiet_since = watch.at
        elif watch.at - quiet_since >= window:
            return watch.waited()
        if watch.waited() > LIVELOCK:
            raise Stuck("%s: work went on for %.0f s; busiest: %s" % (what, watch.waited(), busiest(watch.busy)))


def lines(path, prefix):
    """The lines of the text file `path` that start with `prefix` (a
    client's output written there): a condition for `until`."""
    text = _read(path) or ""
    return [line for line in text.splitlines() if line.startswith(prefix)]


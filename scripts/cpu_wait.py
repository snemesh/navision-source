# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""How much of a stretch a process's main thread wanted a CPU and did not
get one: the machine's pace, not the process's code. Read from /proc only.

- The run queue: `/proc/PID/task/PID/schedstat` keeps the time the thread
  ran and the time it waited runnable for a CPU (the scheduler's run
  delay). Code that does more work runs longer and waits a smaller share;
  a frame clock that waits a vblank more sleeps, which is neither. So the
  share measures the neighbours, not the code.
- Steal: in a VM, `/proc/stat` counts the time the host gave the guest's
  CPUs to someone else (the host's own load, a CPU quota on the VM). The
  guest then counts a thread as running while it does not move, so of its
  running time a steal share is lost too.

`hungry` puts both together: of the time the thread was runnable, the
share it did not progress, 0..1. A latency measured while it is high
times the CPU (#1025: llvmpipe and the response probe on a loaded CI VM).

`Timeline` does the same over every thread of the processes, in slices of
20 ms, with the steal of the slice's busy time: a burst the run's average
hides (#1508), and the threads a main thread sleeps on (llvmpipe's).
"""


import os


def _read(path):
    try:
        with open(path) as f:
            return f.read()
    except OSError:
        return None


def main_thread(pid):
    """(ran, waited) in ns of the main thread of `pid`, (0, 0) once it is gone."""
    s = _read("/proc/%d/task/%d/schedstat" % (pid, pid))
    f = s.split() if s else []
    return (int(f[0]), int(f[1])) if len(f) >= 2 else (0, 0)


def steal_ticks(stat):
    """(steal, all) ticks of every CPU since boot, from /proc/stat's `cpu` line."""
    for line in stat.splitlines():
        f = line.split()
        if f and f[0] == "cpu":
            # user nice system idle iowait irq softirq steal (guest time is
            # in user already).
            ticks = [int(x) for x in f[1:9]]
            return (ticks[7] if len(ticks) > 7 else 0), sum(ticks)
    return 0, 0


def snapshot(pids):
    """What `hungry` compares: each process's main thread and the machine's steal."""
    return {"threads": {pid: main_thread(pid) for pid in pids}, "steal": steal_ticks(_read("/proc/stat") or "")}


def hungry(a, b):
    """Between snapshots `a` and `b`: per process, the share of its main
    thread's runnable time it did not progress (waited in the run queue,
    or ran while the host stole the CPU), and the steal share itself."""
    stole, ticks = (y - x for x, y in zip(a["steal"], b["steal"]))
    steal = stole / ticks if ticks > 0 else 0.0
    got = {}
    for pid, (ran0, wait0) in a["threads"].items():
        ran1, wait1 = b["threads"].get(pid, (ran0, wait0))
        ran, waited = ran1 - ran0, wait1 - wait0
        wait = waited / (ran + waited) if ran + waited > 0 and ran >= 0 and waited >= 0 else 0.0
        got[pid] = wait + (1 - wait) * steal
    return got, steal


def threads(pid):
    """{tid: (name, ran, waited)} of every thread of `pid` now; {} once it is gone."""
    got = {}
    try:
        tids = os.listdir("/proc/%d/task" % pid)
    except OSError:
        return got
    for tid in tids:
        s = _read("/proc/%d/task/%s/schedstat" % (pid, tid))
        name = (_read("/proc/%d/task/%s/comm" % (pid, tid)) or "?").strip()
        f = s.split() if s else []
        if len(f) >= 2:
            got[int(tid)] = (group(name), int(f[0]), int(f[1]))
    return got


def group(name):
    """A thread's kind from its name: llvmpipe's rasterizers are `llvmpipe-0`..`-N`."""
    return name.rstrip("0123456789").rstrip("-:") or name


def by_kind(a, b):
    """Between two `threads` readings: {kind: (ran, waited)} in ns, summed over the
    threads of that kind (a thread born between them counts from zero)."""
    out = {}
    for tid, (kind, ran1, wait1) in b.items():
        _, ran0, wait0 = a.get(tid, (kind, 0, 0))
        r, w = out.get(kind, (0, 0))
        out[kind] = (r + max(ran1 - ran0, 0), w + max(wait1 - wait0, 0))
    return out


class Timeline:
    """Every thread of some processes, read every `every` s on a thread of its
    own while a scenario runs (a test's sampler, never NovaOS's): what slices
    of the run a latency tail fell in, and which kind of thread waited then.
    An average over the whole run hides a burst: 100 ms of a 10 s run that
    waited for a CPU is 1 % of it."""

    def __init__(self, pids, every=0.02):
        import threading
        self.pids, self.every = dict(pids), every
        self.slices = []
        self._ends = None
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)

    def __enter__(self):
        self._thread.start()
        return self

    def __exit__(self, *exc):
        self._stop.set()
        self._thread.join()

    def _read(self):
        import time
        return time.monotonic_ns(), {n: threads(p) for n, p in self.pids.items()}, cpu_ticks(_read("/proc/stat") or "")

    def overall(self):
        """Over the whole run: {process: {kind: hunger}}, each kind's threads summed."""
        if not self._ends:
            return {}
        return slice_of(*self._ends)["hunger"]

    def _run(self):
        prev = self._read()
        self._ends = [prev, prev]
        while not self._stop.wait(self.every):
            now = self._read()
            s = slice_of(prev, now)
            # This thread's own sleep woke this late: the machine's wake-up
            # latency, which neither the run queue nor steal counts (a VM's
            # idle vCPU the host runs late, a timer fired late).
            s["woke_late_ms"] = round(max((now[0] - prev[0]) / 1e6 - self.every * 1e3, 0.0), 2)
            self.slices.append(s)
            prev = self._ends[1] = now

    def worst(self, start, end):
        """Of the slices overlapping [start, end) ns: {process: {kind: hunger}} at
        their worst, the worst steal share and the latest wake-up (ms)."""
        procs, steal, late = {}, 0.0, 0.0
        for s in self.slices:
            if s["end"] <= start or s["start"] >= end:
                continue
            steal = max(steal, s["steal"])
            late = max(late, s.get("woke_late_ms", 0.0))
            for name, kinds in s["hunger"].items():
                p = procs.setdefault(name, {})
                for kind, h in kinds.items():
                    p[kind] = max(p.get(kind, 0.0), h)
        return procs, steal, late


def slice_of(a, b):
    """One slice of a `Timeline` between readings `a` and `b`: per process, per
    kind of thread and for all its threads together ("all"), the share of
    runnable time it did not progress."""
    (t0, th0, st0), (t1, th1, st1) = a, b
    steal = busy_steal(st0, st1)
    hunger = {}
    for name in th1:
        kinds = by_kind(th0.get(name, {}), th1[name])
        kinds["all"] = tuple(sum(v[i] for v in kinds.values()) for i in (0, 1))
        hunger[name] = {}
        for kind, (ran, waited) in kinds.items():
            if ran + waited > 0:
                wait = waited / (ran + waited)
                hunger[name][kind] = wait + (1 - wait) * steal
    return {"start": t0, "end": t1, "steal": steal, "hunger": hunger}


def busy_steal(a, b):
    """Between two `cpu_ticks` readings: of the time the CPUs wanted to run (not
    idle), the share the VM's host gave to someone else. Over all ticks an
    idle VM's steal reads small while its busy CPUs lose much of their time."""
    d = [y - x for x, y in zip(a, b)]
    if len(d) < 8:
        return 0.0
    want = sum(d[:8]) - d[3] - d[4]
    return d[7] / want if want > 0 else 0.0


def cpu_ticks(stat):
    """user nice system idle iowait irq softirq steal ticks of all CPUs, from /proc/stat."""
    for line in stat.splitlines():
        f = line.split()
        if f and f[0] == "cpu":
            return tuple(int(x) for x in (f[1:9] + ["0"] * 8)[:8])
    return (0,) * 8


def starved_share(slices, start, end, bound):
    """Of [start, end) ns, the share that fell in slices where some process, all
    its threads together, did not progress over `bound` of its runnable time."""
    if end <= start:
        return 0.0
    got = 0
    for s in slices:
        lo, hi = max(s["start"], start), min(s["end"], end)
        if hi > lo and any(k.get("all", 0.0) > bound for k in s["hunger"].values()):
            got += hi - lo
    return got / (end - start)

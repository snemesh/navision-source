# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What a running program costs the machine, read from /proc only, so it
measures any compositor the same way (`scripts/bench-compare`,
`scripts/benchmark`, `docs/BENCHMARK.md`): a process and every process it
started (its tree), their CPU time, memory (PSS: shared pages split
between the processes that map them, so a tree's sum is what it adds to
the machine), context switches (how often it wakes) and GPU time from the
DRM fdinfo the kernel keeps per client (`drm-engine-*`, amdgpu, i915, xe;
the same source as `scripts/gpu-who`).

Nothing here is NovaOS's own: a compositor is measured from outside, as a
user's `top` would see it.
"""

import os
import time

TICK = os.sysconf("SC_CLK_TCK")
# Processes a run starts around the compositor and that are not it: the
# private session bus every compositor gets alike.
# (/proc/PID/comm keeps 15 characters: dbus-run-session is "dbus-run-sessio".)
NOT_THEIRS = {"dbus-daemon", "dbus-run-session", "dbus-run-sessio", "dbus-launch"}


def _read(path):
    try:
        with open(path) as f:
            return f.read()
    except OSError:
        return None


def comm(pid):
    return (_read("/proc/%d/comm" % pid) or "?").strip()


def children():
    """{ppid: [pid]} of every process on the machine, now."""
    got = {}
    for name in os.listdir("/proc"):
        if not name.isdigit():
            continue
        stat = _read("/proc/%s/stat" % name)
        if not stat:
            continue
        try:
            ppid = int(stat.rsplit(")", 1)[1].split()[1])
        except (IndexError, ValueError):
            continue
        got.setdefault(ppid, []).append(int(name))
    return got


def tree(root, skip=NOT_THEIRS):
    """`root` and its descendants that are alive, without the `skip` names
    (their own children are still walked: a compositor under
    dbus-run-session is found)."""
    kids = children()
    out, todo = [], [root]
    while todo:
        pid = todo.pop()
        if not os.path.exists("/proc/%d" % pid):
            continue
        if comm(pid) not in skip:
            out.append(pid)
        todo.extend(kids.get(pid, []))
    return sorted(out)


def cgroup(pid):
    """The cgroup v2 folder of a process, or None."""
    for line in (_read("/proc/%d/cgroup" % pid) or "").splitlines():
        if line.startswith("0::"):
            return "/sys/fs/cgroup" + line[3:]
    return None


def members(root, skip=NOT_THEIRS):
    """Every process of the unit or scope `root` runs in (its cgroup and
    the ones below it), without the `skip` names: what a desktop started
    counts even when it left `root`'s tree — services the session bus
    starts (it forks twice) and apps KWin starts detached are reparented
    to the user's systemd. `root`'s tree when it shares this program's
    cgroup (no unit of its own)."""
    group = cgroup(root)
    if not group or group == cgroup(os.getpid()) or not os.path.isdir(group):
        return tree(root, skip)
    out = []
    for folder, _, _ in os.walk(group):
        for line in (_read(os.path.join(folder, "cgroup.procs")) or "").split():
            pid = int(line)
            if comm(pid) not in skip:
                out.append(pid)
    return sorted(out)


def cpu_ticks(pid):
    """utime + stime of a process (all its threads), in clock ticks."""
    stat = _read("/proc/%d/stat" % pid)
    if not stat:
        return 0
    f = stat.rsplit(")", 1)[1].split()
    try:
        return int(f[11]) + int(f[12])
    except (IndexError, ValueError):
        return 0


def memory_kb(pid):
    """(PSS, RSS) in kB; PSS from smaps_rollup, which a process of another
    user hides (then RSS stands in for both)."""
    rss = pss = None
    status = _read("/proc/%d/status" % pid) or ""
    for line in status.splitlines():
        if line.startswith("VmRSS:"):
            rss = int(line.split()[1])
    roll = _read("/proc/%d/smaps_rollup" % pid) or ""
    for line in roll.splitlines():
        if line.startswith("Pss:"):
            pss = int(line.split()[1])
    return (pss if pss is not None else rss or 0), (rss or 0)


def switches(pid):
    """Context switches of each thread of a process, {tid: n}: each is a
    wake. Per thread, because a thread that ends takes its count with it
    (a process's sum can go down)."""
    got = {}
    tasks = "/proc/%d/task" % pid
    try:
        tids = os.listdir(tasks)
    except OSError:
        return got
    for tid in tids:
        for line in (_read("%s/%s/status" % (tasks, tid)) or "").splitlines():
            if line.startswith(("voluntary_ctxt_switches:", "nonvoluntary_ctxt_switches:")):
                got[tid] = got.get(tid, 0) + int(line.split()[1])
    return got


def gpu_ns(pid):
    """{client id: engine ns summed over engines} of a process's DRM
    clients; an fd dup'ed counts once per client id."""
    got = {}
    fdinfo = "/proc/%d/fdinfo" % pid
    try:
        fds = os.listdir(fdinfo)
    except OSError:
        return got
    for fd in fds:
        text = _read(os.path.join(fdinfo, fd))
        if not text or "drm-client-id" not in text:
            continue
        fields = dict(line.split(":", 1) for line in text.splitlines() if ":" in line)
        ns = 0
        for k, v in fields.items():
            if k.startswith("drm-engine-") and not k.startswith("drm-engine-capacity"):
                try:
                    ns += int(v.split()[0])
                except (ValueError, IndexError):
                    pass
        got[fields["drm-client-id"].strip()] = ns
    return got


def snapshot(pids):
    """Counters of a set of processes at one moment."""
    snap = {"t": time.monotonic(), "procs": {}}
    for pid in pids:
        pss, rss = memory_kb(pid)
        snap["procs"][pid] = {"comm": comm(pid), "ticks": cpu_ticks(pid), "switches": switches(pid),
                              "gpu": gpu_ns(pid), "pss_kb": pss, "rss_kb": rss}
    return snap


def rates(a, b):
    """Per-second costs between two snapshots, over the processes in both,
    and memory at the second: {cpu_ms_s, gpu_ms_s, wakeups_s, pss_mb,
    rss_mb, gpu: bool (any DRM client), procs: [{comm, pss_mb, cpu_ms_s}]}."""
    dt = b["t"] - a["t"]
    out = {"secs": round(dt, 2), "cpu_ms_s": 0.0, "gpu_ms_s": 0.0, "wakeups_s": 0.0, "pss_mb": 0.0, "rss_mb": 0.0,
           "gpu": False, "procs": []}
    for pid, pb in b["procs"].items():
        pa = a["procs"].get(pid)
        out["pss_mb"] += pb["pss_kb"] / 1024
        out["rss_mb"] += pb["rss_kb"] / 1024
        out["gpu"] = out["gpu"] or bool(pb["gpu"])
        cpu = 0.0
        if pa and dt > 0:
            cpu = (pb["ticks"] - pa["ticks"]) * 1000.0 / TICK / dt
            out["cpu_ms_s"] += cpu
            # A thread started meanwhile counts from 0; one that ended is lost.
            out["wakeups_s"] += sum(max(0, n - pa["switches"].get(tid, 0)) for tid, n in pb["switches"].items()) / dt
            for cid, ns in pb["gpu"].items():
                out["gpu_ms_s"] += max(0, ns - pa["gpu"].get(cid, ns)) / 1e6 / dt
        out["procs"].append({"comm": pb["comm"], "pss_mb": round(pb["pss_kb"] / 1024, 1), "cpu_ms_s": round(cpu, 2)})
    for k in ("cpu_ms_s", "gpu_ms_s", "wakeups_s", "pss_mb", "rss_mb"):
        out[k] = round(out[k], 2)
    out["procs"].sort(key=lambda p: -p["pss_mb"])
    return out


def measure(root, secs):
    """Costs of `root`'s processes (`members`) over `secs` seconds (they
    are taken at the start; a process started meanwhile is counted from
    the end)."""
    a = snapshot(members(root))
    time.sleep(secs)
    b = snapshot(members(root))
    return rates(a, b)

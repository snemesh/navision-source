# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Reading `crates/nova-comp/examples/frame_probe.rs`: what its lines say
about the compositor's frames (`docs/TEST-PLAN.md`, «Плавность»). Shared by
`scripts/frame-probe` and the checks that run the probe.

A probe line is `P COMMIT_NS PRESENT_NS SEQ REFRESH_NS FLAGS` (shown) or
`D COMMIT_NS` (discarded), CLOCK_MONOTONIC. Marks are `NS NAME` lines, the
same clock (`time.monotonic_ns()`): each mark starts a slice of the run that
ends at the next one, and frames are put in a slice by their commit.

Per slice: frames per second; missed vblanks; the worst gap; the time from
commit to the screen (p50, p95, max) in ms and in refresh periods; the
hitch time ratio — milliseconds of lateness per second of motion, the
measure Apple's XCTest gives scrolls and animations ("Eliminate animation
hitches with XCTest", WWDC 2020: under 5 ms/s is good, 5–10 worth a look,
over 10 a user feels it). A frame is late by the vblanks it missed, each a
refresh period (jitter of a virtual vblank's timer is not a hitch).

Held frames: a commit shown more than HELD_PERIODS periods after it was
made — ready, yet kept back a whole frame. That is the compositor's doing;
a missed vblank may as well be the client's (on a loaded machine the
probe itself is scheduled late and commits after the vblank).

Missed vblanks: with the vsync flag (a real monitor, `backend/udev`) SEQ
counts vblanks and a jump of more than one is a miss, as in Weston's
`presentation-shm`. Without it (headless, nested) SEQ counts frames, and
misses are read from the gaps between presentation times instead.
"""

import statistics
import time

VSYNC = 0x1
CLOCK_MONOTONIC = 1
# Weston stamps presentation on CLOCK_MONOTONIC_RAW. The two clocks run at
# the same rate but for NTP's slew (parts per million), so its times are
# moved onto CLOCK_MONOTONIC by the offset between them read when the file
# is read, right after the probe: off by microseconds over a run.
CLOCK_MONOTONIC_RAW = 4
# One period of waiting for the vblank plus the draw is the normal path; a
# frame past 1.5 periods missed the vblank its commit was in time for.
HELD_PERIODS = 1.5
# Refresh of 0 means the compositor did not say (the protocol allows it):
# then the median gap between frames stands in for it.


def read_probe(path):
    """(shown, discarded): shown as (commit, present, seq, refresh, flags)
    tuples by presentation time, discarded as commit times."""
    shown, discarded = [], []
    shift = 0
    with open(path) as f:
        for line in f:
            parts = line.split()
            if parts[:2] == ["#", "clock_id"] and len(parts) == 3 and parts[2] == str(CLOCK_MONOTONIC_RAW):
                shift = time.monotonic_ns() - time.clock_gettime_ns(time.CLOCK_MONOTONIC_RAW)
            elif parts[:2] == ["#", "clock_id"] and len(parts) == 3 and parts[2] != str(CLOCK_MONOTONIC):
                # Commits are stamped on CLOCK_MONOTONIC: another clock makes
                # every latency meaningless.
                raise SystemExit("%s: presentation clock %s, not CLOCK_MONOTONIC" % (path, parts[2]))
            if not parts or parts[0].startswith("#"):
                continue
            try:
                if parts[0] == "P" and len(parts) == 6:
                    c, t, seq, refresh, flags = (int(v) for v in parts[1:])
                    shown.append((c, t + shift, seq, refresh, flags))
                elif parts[0] == "D" and len(parts) == 2:
                    discarded.append(int(parts[1]))
            except ValueError:
                continue  # a line cut short by a kill
    shown.sort(key=lambda p: p[1])
    return shown, discarded


def read_marks(path):
    marks = []
    with open(path) as f:
        for line in f:
            t, _, name = line.strip().partition(" ")
            if t.isdigit():
                marks.append((int(t), name.strip() or "mark"))
    return sorted(marks)


def pct(sorted_vals, q):
    return sorted_vals[min(len(sorted_vals) - 1, int(len(sorted_vals) * q))]


def summary(frames, discarded=()):
    """Numbers of one run or slice; None with fewer than 3 frames."""
    if len(frames) < 3:
        return None
    gaps_ns = [b[1] - a[1] for a, b in zip(frames, frames[1:])]
    refresh = statistics.median([p[3] for p in frames]) or statistics.median(gaps_ns)
    vsync = all(p[4] & VSYNC for p in frames)
    if vsync:
        steps = [b[2] - a[2] for a, b in zip(frames, frames[1:])]
    else:
        steps = [max(1, round(g / refresh)) for g in gaps_ns]
    missed = sum(s - 1 for s in steps if s > 1)
    late_ms = missed * refresh / 1e6
    secs = (frames[-1][1] - frames[0][1]) / 1e9
    lat = sorted((p[1] - p[0]) / 1e6 for p in frames)
    period = refresh / 1e6
    held = sum(1 for v in lat if v > HELD_PERIODS * period)
    return {
        "frames": len(frames),
        "secs": round(secs, 3),
        "fps": round((len(frames) - 1) / secs, 1) if secs else None,
        "refresh_ms": round(period, 3),
        "vsync": vsync,
        "missed_vblanks": missed,
        "missed_percent": round(100.0 * missed / (missed + len(frames)), 2),
        "worst_gap_vblanks": max(steps),
        "worst_gap_ms": round(max(gaps_ns) / 1e6, 2),
        "hitch_ms_per_s": round(late_ms / secs, 2) if secs else None,
        "held": held,
        "held_percent": round(100.0 * held / len(frames), 2),
        "latency_p50_ms": round(pct(lat, 0.5), 2),
        "latency_p95_ms": round(pct(lat, 0.95), 2),
        "latency_max_ms": round(lat[-1], 2),
        "latency_p50_periods": round(pct(lat, 0.5) / period, 2),
        "latency_p95_periods": round(pct(lat, 0.95) / period, 2),
        "discarded": len(discarded),
        "flags": sorted(set(p[4] for p in frames)),
    }


def slices(frames, discarded, marks):
    """{mark name: summary} of the run cut at each mark (by commit time)."""
    if not marks or not frames:
        return {}
    ends = [t for t, _ in marks[1:]] + [max(p[0] for p in frames) + 1]
    got = {}
    for (start, name), end in zip(marks, ends):
        part = [p for p in frames if start <= p[0] < end]
        gone = [d for d in discarded if start <= d < end]
        key, n = name, 2
        while key in got:  # a scenario may repeat a step
            key, n = "%s#%d" % (name, n), n + 1
        got[key] = summary(part, gone) or {"frames": len(part), "note": "too few frames"}
    return got


def line(name, s):
    if not s or "fps" not in s:
        return "%s: %s frames, too few to measure" % (name, (s or {}).get("frames", 0))
    return ("%s: %d frames in %.2f s = %.1f fps (refresh %.3f ms%s); missed vblanks %d (%.1f%%), worst gap %d (%.1f ms); "
            "hitches %.1f ms/s; held %d; commit→screen p50 %.1f p95 %.1f max %.1f ms (%.2f / %.2f periods); discarded %d") % (
        name, s["frames"], s["secs"], s["fps"], s["refresh_ms"], "" if s["vsync"] else ", no vsync: gaps by time",
        s["missed_vblanks"], s["missed_percent"], s["worst_gap_vblanks"], s["worst_gap_ms"], s["hitch_ms_per_s"], s["held"],
        s["latency_p50_ms"], s["latency_p95_ms"], s["latency_max_ms"], s["latency_p50_periods"], s["latency_p95_periods"], s["discarded"])

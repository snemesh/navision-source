# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Reading `crates/nova-comp/examples/response_probe.rs`: how fast NovaOS
answers a person (`docs/TEST-PLAN.md`, «Отклик»). Shared by
`scripts/check-input-latency`, `scripts/check-resize-response` and
`scripts/check-response`.

Probe lines (CLOCK_MONOTONIC ns, the presentation clock):

    E IDX KIND TIME_MS RECV_NS
    C IDX SERIAL W H RECV_NS
    P COMMIT PRESENT SEQ REFRESH FLAGS E_FROM E_TO C_FROM C_TO W H
    D COMMIT E_FROM E_TO C_FROM C_TO W H

Input → screen is measured two ways for each event the probe answered
with a frame that was shown:

- **read → screen** (`recv`): from the moment the probe read the event to
  the frame's presentation; nanoseconds, no clock question. What the app
  and the compositor's frame add.
- **event → screen** (`event`): from the event's own stamp (`time`, ms) to
  the presentation; adds the way through the compositor to the app. A
  real device's stamp is libinput's, CLOCK_MONOTONIC (the evdev time the
  kernel took): then this is the whole way from the hand. The agent's hands
  stamp NovaOS's own clock since its start (`agent_input/apply.rs`); the
  offset is then estimated as the smallest read − stamp seen, so the time
  the compositor took to pass the fastest event on is lost (said in
  `clock`). Stamps are whole ms: up to 1 ms more than the truth.

The `input-timestamps-unstable-v1` protocol would give ns stamps; neither
Smithay nor NovaOS has it, hence the read stamp.

Resize: each configure with a size is answered by the first frame whose
configure range covers it; configure → commit is the app's part (the
probe's is ~0 unless `--draw-ms`), commit → screen the compositor's.
"""

import statistics

CLOCK_MONOTONIC = 1
# An event stamp within this of the read time is on the read's clock
# (CLOCK_MONOTONIC, a real device); NovaOS's own clock counts from its start,
# minutes or hours behind the boot clock, never within a second of it.
SAME_CLOCK_MS = 1000


def read(path):
    """{events: {idx: (kind, time_ms, recv)}, configures: {idx: (w, h, recv)},
    frames: [dict]} of one probe run."""
    events, configures, frames = {}, {}, []
    with open(path) as f:
        for line in f:
            p = line.split()
            if p[:2] == ["#", "clock_id"] and len(p) == 3 and p[2] != str(CLOCK_MONOTONIC):
                raise SystemExit("%s: presentation clock %s, not CLOCK_MONOTONIC" % (path, p[2]))
            if not p or p[0].startswith("#"):
                continue
            try:
                if p[0] == "E" and len(p) == 5:
                    events[int(p[1])] = (p[2], int(p[3]), int(p[4]))
                elif p[0] == "C" and len(p) == 6:
                    configures[int(p[1])] = (int(p[3]), int(p[4]), int(p[5]))
                elif p[0] == "P" and len(p) == 12:
                    v = [int(x) for x in p[1:]]
                    frames.append({"commit": v[0], "present": v[1], "seq": v[2], "refresh": v[3], "flags": v[4],
                                   "e": (v[5], v[6]), "c": (v[7], v[8]), "size": (v[9], v[10]), "shown": True})
                elif p[0] == "D" and len(p) == 8:
                    v = [int(x) for x in p[1:]]
                    frames.append({"commit": v[0], "e": (v[1], v[2]), "c": (v[3], v[4]), "size": (v[5], v[6]), "shown": False})
            except ValueError:
                continue  # a line cut short by a kill
    frames.sort(key=lambda fr: fr["commit"])
    return {"events": events, "configures": configures, "frames": frames}


def event_clock(events):
    """(clock, offset_ms): what the events' stamps are on, and what to add
    to a stamp to put it on CLOCK_MONOTONIC."""
    diffs = [recv / 1e6 - t for _, t, recv in events.values() if t > 0]
    if not diffs:
        return "none", 0.0
    if statistics.median(abs(d) for d in diffs) < SAME_CLOCK_MS:
        return "monotonic", 0.0
    return "estimated", min(diffs)


def pct(vals, q):
    vals = sorted(vals)
    return vals[min(len(vals) - 1, int(len(vals) * q))]


def stats(vals, prefix):
    if not vals:
        return {}
    return {prefix + "_n": len(vals), prefix + "_p50_ms": round(pct(vals, 0.5), 2),
            prefix + "_p95_ms": round(pct(vals, 0.95), 2), prefix + "_max_ms": round(max(vals), 2)}


def refresh_ms(frames):
    shown = [f for f in frames if f["shown"]]
    r = statistics.median([f["refresh"] for f in shown]) if shown else 0
    if not r and len(shown) > 2:
        r = statistics.median(b["present"] - a["present"] for a, b in zip(shown, shown[1:]))
    return r / 1e6 if r else None


def answering(frames, key):
    """{index: frame} for each event (key "e") or configure ("c") a frame answered."""
    got = {}
    for fr in frames:
        for i in range(*fr[key]):
            got[i] = fr
    return got


def input_summary(run, kinds=("motion", "key", "button"), start=None, end=None):
    """Input → screen of the events of `kinds` read in [start, end)."""
    events, frames = run["events"], run["frames"]
    clock, offset = event_clock(events)
    by = answering(frames, "e")
    period = refresh_ms(frames)
    res = {"clock": clock, "clock_offset_ms": round(offset, 1), "refresh_ms": round(period, 3) if period else None}
    for kind in kinds:
        recv, event, lost = [], [], 0
        firsts = {}
        for i, (k, t, r) in sorted(events.items()):
            if k != kind or (start is not None and r < start) or (end is not None and r >= end):
                continue
            fr = by.get(i)
            if fr is None or not fr["shown"]:
                lost += 1
                continue
            recv.append((fr["present"] - r) / 1e6)
            if t > 0:
                event.append(fr["present"] / 1e6 - (t + offset))
            firsts.setdefault(id(fr), (fr["present"] - r) / 1e6)
        if not recv and not lost:
            continue
        part = {"events": len(recv) + lost, "unanswered": lost, "frames": len(firsts)}
        part.update(stats(recv, "recv"))
        part.update(stats(event, "event"))
        # The oldest event a frame answers waited longest: what a person
        # feels when they start to move.
        part.update(stats(list(firsts.values()), "oldest"))
        if period and recv:
            part["recv_p50_periods"] = round(pct(recv, 0.5) / period, 2)
            part["recv_p95_periods"] = round(pct(recv, 0.95) / period, 2)
        res[kind] = part
    return res


def resize_summary(run, start=None, end=None):
    """Configure → commit → screen of the configures with a size in [start, end)."""
    confs, frames = run["configures"], run["frames"]
    by = answering(frames, "c")
    picked = [(i, c) for i, c in sorted(confs.items()) if c[0] > 0 and (start is None or c[2] >= start) and (end is None or c[2] < end)]
    if not picked:
        return {"configures": 0}
    to_commit, to_screen, commit_screen, lost, stale = [], [], [], 0, 0
    for i, (w, h, r) in picked:
        fr = by.get(i)
        if fr is None or not fr["shown"]:
            lost += 1
            continue
        if fr["c"][1] - 1 != i:
            stale += 1  # a newer configure came before the frame: this size was never shown
            continue
        to_commit.append((fr["commit"] - r) / 1e6)
        to_screen.append((fr["present"] - r) / 1e6)
        commit_screen.append((fr["present"] - fr["commit"]) / 1e6)
    secs = (picked[-1][1][2] - picked[0][1][2]) / 1e9
    res = {"configures": len(picked), "configures_per_s": round((len(picked) - 1) / secs, 1) if secs > 0 else None,
           "superseded": stale, "unanswered": lost}
    res.update(stats(to_commit, "configure_commit"))
    res.update(stats(commit_screen, "commit_screen"))
    res.update(stats(to_screen, "configure_screen"))
    return res


def line(name, s):
    """One printed line of an input or resize summary."""
    parts = []
    if "configures" in s:
        if not s["configures"]:
            return "%s: no configures" % name
        parts.append("%d configures (%s/s, superseded %d, unanswered %d)" % (s["configures"], s["configures_per_s"], s["superseded"], s["unanswered"]))
        for k in ("configure_commit", "commit_screen", "configure_screen"):
            if k + "_p50_ms" in s:
                parts.append("%s p50 %.1f p95 %.1f max %.1f ms" % (k.replace("_", "→"), s[k + "_p50_ms"], s[k + "_p95_ms"], s[k + "_max_ms"]))
        return "%s: %s" % (name, "; ".join(parts))
    for kind in ("motion", "key", "button"):
        k = s.get(kind)
        if not k:
            continue
        txt = "%s %d (%d frames, unanswered %d)" % (kind, k["events"], k["frames"], k["unanswered"])
        if "recv_p50_ms" in k:
            txt += ": read→screen p50 %.1f p95 %.1f ms" % (k["recv_p50_ms"], k["recv_p95_ms"])
        if "event_p50_ms" in k:
            txt += ", event→screen p50 %.1f p95 %.1f ms" % (k["event_p50_ms"], k["event_p95_ms"])
        if "oldest_p50_ms" in k:
            txt += ", oldest in frame p50 %.1f" % k["oldest_p50_ms"]
        parts.append(txt)
    return "%s [clock %s]: %s" % (name, s.get("clock"), "; ".join(parts) or "no input")

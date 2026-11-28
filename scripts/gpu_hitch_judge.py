# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Judge of `scripts/gpu-hitch`: whether a release's runs of `check-hitch`
on the build server's GPU are worse than the release before, told apart
from the noise of a shared machine (docs/AUTO-INSTALL.md, «Плавность на GPU»).

A number is worse only when every run of the new release is worse than
every run of the old one, by MARGIN and by its unit's FLOOR beyond the old
runs' worst — two bars, each to pass, not their sum (as check-hitch judges
against its base): `min(new) > max(old) * (1 + MARGIN)` and
`min(new) > max(old) + FLOOR`. That needs no model of the noise. Where both releases cost the same, the runs of the two
are draws of one distribution, and all N new above all N old comes by
chance once in C(2N, N) (N = 3: 1 in 20), before the margin; a number that
was worse is measured once more (`confirm`), and only the same number
worse both times is reported. Both compare with the same three base runs:
if all nine draws are independent and identically distributed without ties,
all six new above those three occurs in 1 of C(9, 3) = 84 splits before
the margin and floor. Shared load can correlate runs. A real regression wider than
the old runs' spread and the margin is caught every time.

Pure: runs in, verdict out; reading the GPU and running checks are the
script's.
"""

import importlib.machinery
import importlib.util
import os
import statistics

SCRIPTS = os.path.dirname(os.path.abspath(__file__))


def load_script(name):
    """A script without the .py suffix as a module (its functions, not its main)."""
    loader = importlib.machinery.SourceFileLoader(name.replace("-", "_"), os.path.join(SCRIPTS, name))
    spec = importlib.util.spec_from_loader(loader.name, loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


hitch = load_script("check-hitch")

# Beyond the old runs' worst, a share of it: a shared machine's load moves
# a number by more than the spread of three runs at one moment (render
# times by tens of percent, check-hitch's KEY). Measured on the build
# server (docs/test-baseline/hitch/gpu-noise.md): the A/A runs of one commit stay
# inside it.
MARGIN = 0.25
# And by at least this, per unit (check-hitch's FLOOR: one missed vblank in
# a 5 s period is 3.4 ms/s, the grain of the hitch number; near zero a
# share means nothing).
FLOOR = dict(hitch.FLOOR)
# Elapsed render time on the compositor thread, including the GPU fence
# wait with NOVA_PROFILE_GPU. The GPU timer query is separate context.
JUDGED = ("render_avg_ms",)


def judged(key):
    return bool(hitch.KEY.search(key)) or key.rsplit(".", 1)[-1] in JUDGED


def unit(key):
    return hitch.unit(key)


def values(runs):
    """{metric: [value of each run]} of the judged numbers of check-hitch's
    runs (each its results.json)."""
    got = {}
    for r in runs:
        for k, v in hitch.flat(r).items():
            if judged(k):
                got.setdefault(k, []).append(v)
    return got


def worse(old, new):
    """Metrics whose every new run is worse than every old one beyond the
    margin and the floor: {metric: (old values, new values)}."""
    bad = {}
    for k in sorted(set(old) & set(new)):
        o, n = old[k], new[k]
        if len(o) < 2 or len(n) < 2:
            continue  # one run tells no spread
        top = max(o)
        if min(n) > top * (1 + MARGIN) and min(n) - top > FLOOR[unit(k)]:
            bad[k] = (o, n)
    return bad


def scenarios(metrics):
    """check-hitch's scenarios (or `input`) of the metrics, for `--only`."""
    return sorted({k.split(".", 1)[0] for k in metrics})


def incomplete(metrics, first, again, runs):
    """Suspect metrics without a value in every run of both measurements."""
    return {k for k in metrics if min(len(first[k]), len(again.get(k, []))) < (runs or len(first[k]))}


def verdict(old, first, again=None, runs=None):
    """`(kind, metrics)`: `same` — nothing worse; `noise` — worse in the
    first runs and not again (`again`: the runs of the second measure);
    `incomplete` — missing samples prevented confirmation; `worse` — at
    least one metric worse both times; `confirm` — the second measure still
    to take. Missing suspects remain visible beside confirmed ones."""
    bad = worse(old, first)
    if not bad:
        return "same", {}
    if again is None:
        return "confirm", bad
    missing = incomplete(bad, first, again, runs)
    still = {k: (old[k], first[k] + again[k]) for k in worse(old, again) if k in bad and k not in missing}
    if still:
        return "worse", {**still, **{k: bad[k] for k in missing}}
    return ("incomplete", {k: bad[k] for k in missing}) if missing else ("noise", bad)


def table(old, new, again, metrics):
    """The two series that went into the verdict, each against the pinned base."""
    rows = ["| число | база | первый замер | повтор | изменение медианы (первый / повтор) |", "|---|---|---|---|---|"]
    for k in metrics:
        o, n, repeat = old[k], new[k], again.get(k, [])
        base = statistics.median(o)
        changes = []
        for series in (n, repeat):
            if not series:
                changes.append("—")
                continue
            delta = statistics.median(series) - base
            changes.append("%+.0f %%" % (delta / base * 100) if base else "%+g %s" % (delta, unit(k)))
        rows.append("| `%s` | %s | %s | %s | %s |" % (k, _vals(o), _vals(n), _vals(repeat), " / ".join(changes)))
    return rows


def _vals(v):
    return ", ".join("%g" % x for x in v) or "—"


if __name__ == "__main__":
    raise SystemExit("a module of scripts/gpu-hitch")

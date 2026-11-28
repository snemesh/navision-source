# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""check-ci's scheduler: the checks of one run JOBS at a time, the longest
first, and those that must have the machine to themselves alone after them.

Each check already brings up a NovaOS of its own — its runtime folder,
config and state homes, session bus (`scripts/own-bus`), Wayland socket;
X displays and Remote Navision's UDP port are taken as the first free one —
so two of them side by side share nothing but the CPU. What a shared CPU
changes is time, and a few checks judge time or catch frames as they go by:
those (`alone`) never run beside another. A check that fails beside others
is run once more alone, as check-rework runs a failure again: it counts as
red only if it fails there too.

Longest first (LPT): with the long ones started early, the short ones fill
the slots as they free up, and the run ends close to its longest check or
to its total over JOBS, whichever is longer.
"""

import os
import threading
from concurrent.futures import ThreadPoolExecutor

# A check with no known duration: about the median of the quick set, so a new
# one neither holds the start nor ends the run.
UNKNOWN_SECS = 30
# Checks side by side at most, and the CPUs each wants. Each headless NovaOS
# draws on llvmpipe with LP_NUM_THREADS threads (4 in CI) while it draws and
# sleeps between; its clients draw on the CPU too. The CI VM's 12 threads
# carry three parts of a train's batch at once (docs/CI-VM.md): three checks
# in each of the two halves beside the lane's check-hitch.
#
# "Alone" is alone in its part only: in a train's batch the other half and
# the lane share the VM. With three side by side in each half (run
# 42959091586, 2026-11-11) a half's checks took 201–206 s instead of
# 296–301, but the load rose from 2–15 to 35–40, check-input-latency failed
# twice (its retry ran while the other half's checks still did), check-motion
# and check-capture passed only on their retry. So CI runs one at a time
# unless NOVA_CI_JOBS says otherwise (headless.yml).
MAX_JOBS = 3
CPUS_PER_JOB = 4


def cpus():
    """CPUs this process may run on (a container's or a cgroup's share)."""
    try:
        return len(os.sched_getaffinity(0))
    except AttributeError:
        return os.cpu_count() or 1


def default_jobs(n=None):
    """Checks side by side on `n` CPUs (this machine's when None): one per
    CPUS_PER_JOB, MAX_JOBS at most, one at least."""
    n = cpus() if n is None else n
    return max(1, min(MAX_JOBS, n // CPUS_PER_JOB))


def longest_first(names, secs):
    return sorted(names, key=lambda n: (-secs.get(n, UNKNOWN_SECS), n))


def plan(names, alone, secs):
    """(the checks that run side by side, those that run alone after them), each longest first."""
    return longest_first([n for n in names if n not in alone], secs), longest_first([n for n in names if n in alone], secs)


def run(names, alone, secs, jobs, attempt, say=print):
    """Run every check of `names`; {name: (status, seconds of all its runs,
    its last run's output, why its first run failed or None)}.

    `attempt(name, retry)` runs a check once → (status, seconds, output);
    `retry` tells it to keep the first run's log. Status as check-rework
    says it: pass, skip, fail, hung."""
    beside, solo = plan(names, alone, secs)
    if jobs <= 1:
        solo, beside = longest_first(names, secs), []
    lock = threading.Lock()
    got, again = {}, []

    def one(name):
        st, took, text = attempt(name, False)
        with lock:
            got[name] = (st, took, text, None)
            if st in ("fail", "hung"):
                again.append(name)
            say("  %s … %s (%.0f s)%s" % (name, st, took, ", alone again at the end" if st in ("fail", "hung") else ""))

    if beside:
        say("  side by side, %d at a time: %s" % (jobs, " ".join(beside)))
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            # list(): an exception in a check's thread is raised here, not lost.
            list(pool.map(one, beside))
    if solo:
        say("  alone: %s" % " ".join(solo))
    for name in solo:
        st, took, text = attempt(name, False)
        first = None
        if st in ("fail", "hung"):
            first = text
            st, more, text = attempt(name, True)
            took += more
            st = "flaky" if st == "pass" else st
        got[name] = (st, took, text, first)
        say("  %s … %s (%.0f s)" % (name, st, took))
    for name in sorted(again):
        _, took, first, _ = got[name]
        st, more, text = attempt(name, True)
        got[name] = ("flaky" if st == "pass" else st, took + more, text, first)
        say("  %s again, alone … %s (%.0f s)" % (name, got[name][0], more))
    return got


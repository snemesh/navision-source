# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Which Python checks would refuse the OUT_DIR `scripts/check-ci` gives every check (`scripts/check-ci --lint`).

`check-ci` and `check-rework` run a check as `scripts/check-NAME OUT_DIR` (`check_argv`), unless it is in `NO_OUT`.
A check that parses its arguments strictly and names no positional ends at once with «unrecognized arguments» — on
the runner only, since by hand it is run without arguments. Seven phone checks were red in the nightly run that way
(#1897). Read from the source, not by running the check: an `argparse` parser needs an optional positional
(`add_argument("out", nargs="?")`), and `unittest.main()` needs its `argv` (it would take the path for a test's
name). A check that only hands its arguments to `NAME/check.py` beside it is judged by that file.
"""

import os
import re

# `add_argument("out", …)`: a name that does not begin with a dash is a positional.
POSITIONAL = re.compile(r"""add_argument\(\s*["'][^-"']""")
# `Path(__file__).resolve().parent / "phone_relay_fixture" / "check.py"`: the check's real body.
BODY = re.compile(r"""/\s*["'](\w+)["']\s*/\s*["']check\.py["']""")
BARE_UNITTEST = re.compile(r"unittest\.main\((?![^)]*argv)")


def refusal(text):
    """Why a check with this source refuses a path as its argument, or None."""
    if "ArgumentParser(" in text and not POSITIONAL.search(text):
        return "its argparse parser names no positional: add_argument(\"out\", nargs=\"?\")"
    if BARE_UNITTEST.search(text):
        return "unittest.main() takes the path for a test's name: give it argv"
    return None


def sources(scripts, name):
    """The check's own file and the `check.py` it hands its arguments to, if it does."""
    path = os.path.join(scripts, name)
    with open(path, errors="replace") as f:
        text = f.read()
    if not text.startswith("#!/usr/bin/env python3"):
        return []
    found = [(name, text)]
    for folder in BODY.findall(text):
        body = os.path.join(scripts, folder, "check.py")
        if os.path.isfile(body):
            with open(body, errors="replace") as f:
                found.append((os.path.join(folder, "check.py"), f.read()))
    return found


def problems(scripts, names, no_out):
    """One line for each check of `names` (outside `no_out`) that would refuse OUT_DIR."""
    lines = []
    for name in sorted(set(names) - set(no_out)):
        for where, text in sources(scripts, name):
            why = refusal(text)
            if why:
                lines.append("%s: check-ci runs it with OUT_DIR, and scripts/%s refuses it — %s" % (name, where, why))
    return lines

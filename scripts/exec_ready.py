# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Start a program for a check and return once it runs as that program.

`subprocess.Popen` returning does not mean the child is the program yet:
for a moment `/proc/PID/exe` (and the child's maps and open files) may
still be those of the starter — the Python that spawned it, or a wrapper
script before its `exec` (#2463: six of 40 000 starts on the CI VM read
`/usr/bin/python3.12` there). A check that looks at /proc right after the
start is then wrong, more often the busier the machine.

So the program says itself that it runs: it prints one line first, and
`start` waits for that line. The wait is for the event, with no time limit:
it ends when the line comes or when the program is gone (every writer of
the pipe closed — `NotStarted`), so load makes it longer, never wrong.
"""

import subprocess


class NotStarted(Exception):
    """The program ended (or closed its output) before saying it runs."""


def start(argv):
    """Start `argv`, which prints a line as its first act, and wait for it.

    The line is taken and the pipe closed: the program must print nothing
    more. Its stdin and stderr are /dev/null."""
    p = subprocess.Popen(list(argv), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    line = p.stdout.readline()
    p.stdout.close()
    if not line:
        raise NotStarted("%s ended before it ran (exit %s)" % (argv[0], p.wait()))
    return p

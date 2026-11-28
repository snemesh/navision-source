# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Who broke a red batch (scripts/ci-train, docs/TRAIN.md): the places the
errors in its failed jobs' logs name, and the pull request that wrote each.

A pull request is not built on its own, so one that does not compile is first
seen in a batch of a hundred; halving would find it in seven checks of ~15
minutes each, its error usually names it in the first.
"""

import re
import shutil
import tempfile

ANSI = re.compile(r"\x1b\[[0-9;]*m")
# The time stamp GitHub puts before each line of a job's log.
STAMP = re.compile(r"^\d{4}-\d\d-\d\dT[\d:.]+Z ")
# rustc, clippy and rustdoc: `error…`, and a few lines down `--> file:line:col`.
ERROR = re.compile(r"^error(\[\w+\])?:")
AT = re.compile(r"^\s*--> ([^\s:]+):(\d+):\d+")
# A match left without a variant (E0004): its note shows the enum and underlines
# the new variant. The error is on the match, which main may have written; who
# added the variant is who wrote that line of the declaration.
DEFINED = re.compile(r"^note: .* defined here")
SOURCE = re.compile(r"^\s*(\d+) \|")
UNCOVERED = re.compile(r"^\s*\|\s+-+ not covered")
# cargo test prints a failed test's output under `---- name stdout ----`.
OUTPUT = re.compile(r"^---- \S+ stdout ----")
PANIC = re.compile(r"panicked at ([^\s:]+):(\d+):\d+")
# scripts/check-hygiene: `file:line: why`, `file: why`, or the copies it found
# (`file:from-to, file:from-to`). Read only when its step is the one that failed.
HYGIENE_STEP = "No copies of shared helpers"
HYGIENE = re.compile(r"^((?:crates|scripts)/[^\s:]+):(?:(\d+):)? ")
COPY = re.compile(r"((?:crates|scripts)/[^\s:,]+):(\d+)-\d+")
BATCH_MERGE = re.compile(r"^Train: #(\d+)$")


def named(log, failed_steps):
    """The places (path, line or None, by the file too) the errors of one failed
    job name. Only paths of the repository: an absolute one is a dependency's.
    The last is False for a test's panic: only who wrote that very line is held
    for it, since a flaky test panics in a file its flake has nothing to do with."""
    places, error, output = [], False, False
    note, declared, source = False, None, None
    hygiene = any(s.startswith(HYGIENE_STEP) for s in failed_steps)

    def add(path, line, by_file=True):
        place = (path, int(line) if line else None, by_file)
        if not path.startswith("/") and place not in places:
            places.append(place)

    for raw in log.splitlines():
        line = ANSI.sub("", STAMP.sub("", raw))
        if ERROR.match(line):
            error = True
        elif line.startswith("warning"):
            error = False
        if OUTPUT.match(line):
            output = True
        elif line.startswith("failures:") or line.startswith("test result:"):
            output = False
        at = AT.match(line)
        if DEFINED.match(line):
            note = True
        elif ERROR.match(line):
            note, declared = False, None
        if at and note:
            note, declared = False, at.group(1)
        row = SOURCE.match(line)
        if row:
            source = row.group(1)
        if declared and source and UNCOVERED.match(line):
            add(declared, source, by_file=False)
        if at and error:
            # The first `-->` of an error is where it is; later ones are notes.
            add(*at.groups())
            error = False
        panic = PANIC.search(line)
        if panic and output:
            add(*panic.groups(), by_file=False)
        if hygiene:
            m = HYGIENE.match(line)
            if m:
                add(*m.groups())
            if line.startswith("копия кода"):
                for found in COPY.findall(line):
                    add(*found)
    return places


def wrote(run, url, head, base, places):
    """{pull request: [places]} for the batch HEAD made on BASE: the pull request
    whose commit last wrote the named line. A compiler's or a check's error on a
    line none of them wrote goes to the only one that changed the file, if it
    took something out of it there (what breaks a line left as it was: a name
    removed or renamed); without a line, to the only one that changed the file.
    Anything else blames nobody, and the batch is halved. `run` runs git
    (scripts/ci-train)."""
    if not places:
        return {}
    work = tempfile.mkdtemp(prefix="nova-train-blame-")

    def git(*args, check=True):
        return run("git", *args, check=check, cwd=work)

    try:
        run("git", "init", "-q", work)
        git("fetch", "-q", url, head, base)
        commits, files, merges = {}, {}, {}
        for row in git("log", "--first-parent", "--format=%H %s", "%s..%s" % (base, head)).stdout.splitlines():
            sha, subject = row.split(" ", 1)
            m = BATCH_MERGE.match(subject)
            if m:
                n = int(m.group(1))
                merges[n] = sha
                commits[n] = set(git("rev-list", sha, "^%s^1" % sha).stdout.split())
                files[n] = set(git("diff", "--name-only", sha + "^1", sha).stdout.splitlines())
        def took_out(n, path):
            row = git("diff", "--numstat", "%s^1" % merges[n], merges[n], "--", path).stdout.split()
            return len(row) > 1 and row[1] not in ("0", "-")

        found = {}
        for path, line, by_file in places:
            who = None
            if line:
                r = git("blame", "--porcelain", "-L", "%d,%d" % (line, line), head, "--", path, check=False)
                last = r.stdout.split(" ", 1)[0] if r.returncode == 0 else None
                who = next((n for n in commits if last in commits[n]), None)
            if who is None and by_file:
                changed = [n for n in files if path in files[n]]
                if len(changed) == 1 and (not line or took_out(changed[0], path)):
                    who = changed[0]
            if who is not None:
                said, at = found.setdefault(who, []), "%s:%d" % (path, line) if line else path
                if at not in said:  # each of the batch's jobs named it
                    said.append(at)
        return found
    finally:
        shutil.rmtree(work, ignore_errors=True)

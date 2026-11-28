# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Tests of a window wait for its threads by their jobs, not by a clock (#990, #1087).

A window's thread counts the job it does for the window (`nova_jobs::Job`,
taken before the request goes, let go after the answer is sent and the
window woken); a test's `nova_app::prints::Frames::quiet` waits until no job
of the window is in flight. A test that gives its window an empty waker
(`Arc::new(|| {})`) cannot wait so, and a test that loops until a deadline
(`Instant::now() + Duration…`) checks a stale state when a loaded machine
outlasts it: both were behind the flaky tests of the Помощник.

Counted in the tests of the crates whose threads count jobs (those on
`nova-app` or `nova-jobs`): the test module at a file's end, and whole files
that a parent declares under `#[cfg(test)]`.
"""

import os
import re

from _files import read, rust_files, split_tests

NAME = "waits"
WHAT = "пустой waker окна или ожидание до срока в тесте"
INSTEAD = ("окно теста — на waker своих `Frames` (`nova_app::prints`), ждать — `Frames::quiet`/`quiet_until`; "
           "поток окна берёт `nova_jobs::Job` (`nova_jobs::spawn`)")
HEADER = """
Tests that give a window an empty waker or wait until a deadline (scripts/hygiene.d/waits.py):
they wait for the window's threads with Frames::quiet instead (#990, #1087).
"""

EMPTY_WAKER = re.compile(r"Arc::new\(\|\|\s*\{\s*\}\)")
# A deadline kept to loop against: `let until = Instant::now() + SETTLE`.
DEADLINE = re.compile(r"=\s*(std::time::)?Instant::now\(\)\s*\+")
CFG_TEST = re.compile(r"^\s*#\[cfg\(test\)\]\s*$")
MOD_DECL = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
DEPENDS = re.compile(r"^\s*(nova-app|nova-jobs)\s*[.=]", re.M)


def counting_crates(root):
    """Crate folders (crates/NAME) whose threads count jobs, and nova-app's own."""
    crates = os.path.join(root, "crates")
    for name in sorted(os.listdir(crates)):
        manifest = os.path.join(crates, name, "Cargo.toml")
        if not os.path.isfile(manifest):
            continue
        with open(manifest, encoding="utf-8") as f:
            text = f.read()
        if name in ("nova-app", "nova-jobs") or DEPENDS.search(text):
            yield os.path.join("crates", name) + os.sep


def child(path, name):
    """The file of module `name` declared in `path`, if there is one."""
    base, file = os.path.split(path)
    stem = file[:-3]
    folder = base if stem in ("mod", "lib", "main") else os.path.join(base, stem)
    for candidate in (os.path.join(folder, name + ".rs"), os.path.join(folder, name, "mod.rs")):
        yield candidate


def test_files(root, paths):
    """Files that are wholly tests: declared by their parent under `#[cfg(test)]`."""
    known = set(paths)
    whole = set()
    for path in paths:
        lines = read(root, path)
        for i, line in enumerate(lines[1:], 1):
            m = MOD_DECL.match(line)
            if m and CFG_TEST.match(lines[i - 1]):
                whole.update(c for c in child(path, m.group(3)) if c in known)
    return whole


def count(root):
    crates = tuple(counting_crates(root))
    paths = [p for p in rust_files(root) if p.startswith(crates)]
    whole = test_files(root, paths)
    found = {}
    for path in paths:
        lines = read(root, path)
        if path in whole:
            start, tests = 0, lines
        else:
            _, tests = split_tests(lines)
            start = len(lines) - len(tests)
        hits = [(start + i + 1, line.strip()) for i, line in enumerate(tests) if EMPTY_WAKER.search(line) or DEADLINE.search(line)]
        if hits:
            found[path] = hits
    return found

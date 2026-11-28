# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Tests do not see the machine they run on (#1059, #1017, #913, #679).

check: `.cargo/config.toml` sends every test binary through
scripts/test-runner, which gives it a fresh HOME, XDG folders and runtime
folder, a session bus that leads nowhere and no display. Without it a test
reads the user's ~/.config/nova, keyring and live session, and passes or
fails by the machine.

count: code that reads the home folder itself (`var("HOME")`,
`var_os("HOME")`, `home_dir(`) instead of nova_paths::xdg::home: a ratchet,
the numbers only go down (scripts/hygiene-home-reads). One place reads it,
so one place knows what an unset or relative HOME means and where a sandbox
copy's home is (nova_paths::xdg::agents_home).
"""

import os
import re

from _files import read, rust_files, split_tests

NAME = "home-reads"
WHAT = "домашняя папка в обход nova_paths"
INSTEAD = "nova_paths::xdg::home (или agents_home, config_home…)"
HEADER = """
Code that reads the home folder itself instead of nova_paths::xdg (scripts/hygiene.d/test_isolation.py).
"""

HOME_READ = re.compile(r'\bvar(_os)?\(\s*"HOME"\s*\)|\bhome_dir\(')
# nova-paths is where the home folder is read; tests and examples are not shipped.
SKIP = ("crates/nova-paths/",)
SKIP_PARTS = ("/tests/", "/examples/", "/benches/")

CONFIG = os.path.join(".cargo", "config.toml")
RUNNER = "scripts/test-runner"
RUNNER_LINE = re.compile(r'^\s*runner\s*=\s*"' + re.escape(RUNNER) + r'"\s*$', re.M)
TARGET = re.compile(r"^\s*\[target\.'cfg\(unix\)'\]\s*$", re.M)


def count(root):
    found = {}
    for path in rust_files(root):
        if path.startswith(SKIP) or any(part in path for part in SKIP_PARTS):
            continue
        code, _tests = split_tests(read(root, path))
        hits = [(i + 1, line.strip()) for i, line in enumerate(code)
                if HOME_READ.search(line) and not line.lstrip().startswith("//")]
        if hits:
            found[path] = hits
    return found


def check(root):
    bad = []
    try:
        with open(os.path.join(root, CONFIG), encoding="utf-8") as f:
            text = f.read()
    except FileNotFoundError:
        text = ""
    if not (TARGET.search(text) and RUNNER_LINE.search(text)):
        bad.append(f"{CONFIG}: нет запускателя тестов — [target.'cfg(unix)'] runner = \"{RUNNER}\" "
                   "(тесты увидят HOME, шину и дисплей машины, #1059)")
    runner = os.path.join(root, RUNNER)
    if not os.access(runner, os.X_OK):
        bad.append(f"{RUNNER}: нет или не исполняемый — им cargo запускает тесты (.cargo/config.toml)")
    return bad

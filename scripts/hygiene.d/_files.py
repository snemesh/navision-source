# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Walkers shared by the rules of scripts/hygiene.d/ (scripts/check-hygiene, rule 9)."""

import os
import re

# Not code of the workspace: build output and vendored crates.
SKIP = {"target", "vendor", ".git", "node_modules"}


def rust_files(root):
    """Relative paths of every .rs file under crates/."""
    for base, dirs, files in os.walk(os.path.join(root, "crates")):
        dirs[:] = [d for d in dirs if d not in SKIP]
        for name in files:
            if name.endswith(".rs"):
                yield os.path.relpath(os.path.join(base, name), root)


def check_scripts(root):
    """Relative paths of the headless scenarios (scripts/check-*) and their
    Python helpers (scripts/*.py), the files a rule about checks reads."""
    scripts = os.path.join(root, "scripts")
    for name in sorted(os.listdir(scripts)):
        path = os.path.join(scripts, name)
        if os.path.isfile(path) and (name.startswith("check-") or name.endswith(".py")):
            yield os.path.relpath(path, root)


TEST_ATTR = "#[cfg(test)]"
MOD = re.compile(r"(pub(\([^)]*\))?\s+)?mod\s")
# What braces in a line do not count: a comment's tail, strings, chars.
NOT_BRACES = re.compile(r'//.*|"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])\'')


def walk(lines):
    """A Rust file's `lines` told apart: ([(number, line)] of its code, the
    index its test module starts at). The code is what stands before the
    #[cfg(test)] module written in the file, without the other
    #[cfg(test)] items (a `use`, a helper fn, a test module kept in another
    file) on the way; the index is the module's attribute line, or the
    number of lines when the file has no such module."""
    lines = list(lines)
    code = []
    k = 0
    while k < len(lines):
        if not lines[k].strip().startswith(TEST_ATTR):
            code.append((k + 1, lines[k]))
            k += 1
            continue
        attr = k
        # The item under the attribute: on the same line or the next
        # ones, past further attributes and blank lines.
        rest = lines[k].strip()[len(TEST_ATTR):].strip()
        if rest:
            lines[k] = rest
        else:
            k += 1
            while k < len(lines) and (not lines[k].strip() or lines[k].strip().startswith("#[")):
                k += 1
        # A test module written here ends the code; one named here and kept
        # in a file of its own (`mod scale;`) is an item like the others,
        # and the code goes on after it.
        if k < len(lines) and MOD.match(lines[k].strip()) and not lines[k].split("//")[0].rstrip().endswith(";"):
            return code, attr
        # The item ends at its `;`, or where its braces close.
        depth = 0
        while k < len(lines):
            text = NOT_BRACES.sub("", lines[k]).rstrip()
            depth += text.count("{") - text.count("}")
            k += 1
            if depth <= 0 and ("{" in text or "}" in text or text.endswith((";", ","))):
                break
    return code, len(lines)


def code_lines(lines):
    """(number, line) of the code of a Rust file's `lines` ([`walk`])."""
    return walk(lines)[0]


def split_tests(lines):
    """(code, tests) of a Rust file's lines, each with the other's lines
    blank, so a line keeps its place: `code` runs from the file's start to
    the `#[cfg(test)]` module written in it (the test module is written last
    in NovaOS's files), `tests` from the first `#[cfg(test)]` item to the
    file's end, so its first line is line `len(lines) - len(tests) + 1`. A
    `#[cfg(test)]` item on the way (a `use`, a helper fn, `mod tests;` kept
    in a file of its own) is the tests' and does not end the code."""
    numbered, end = walk(lines)
    kept = {n for n, _ in numbered}
    code = [line if n in kept else "" for n, line in enumerate(lines[:end], 1)]
    first = next((n for n in range(1, len(lines) + 1) if n not in kept), None)
    if first is None:
        return code, []
    return code, ["" if n in kept else line for n, line in enumerate(lines[first - 1:], first)]


def read(root, path):
    with open(os.path.join(root, path), encoding="utf-8", errors="replace") as f:
        return f.read().splitlines()

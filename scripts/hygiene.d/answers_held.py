# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A window's test that looks at a request under way holds its answer (#1348, #1362, #1366).

A test window of Помощник talks to no service (`tests::window`): its
worker's refusal of a request comes at any moment after the press that sent
it — even inside the press, where `BrainWindow::event` takes in what was
already answered. A test that asserts the state between the press and the
answer («удаляется…», `busy`, `listing`) then fails one run in ten on a
loaded machine, and «either picture is fine» checks neither.

Counted, in the tests of `nova-brain-app`: an assertion that a request is
under way — `assert!(….busy…)`, `assert!(….listing…)`, a note that ends
with «…» — in a file whose tests hold no answer: no stand-in service that
answers on the test's word (`window/stand_in.rs`, `Service::holding`), no
port the test answers itself (`Held`, `…_through(`), no tapped requests.
"""

import re

from _files import read, rust_files, split_tests
from waits import test_files

NAME = "answers-held"
WHAT = "тест окна смотрит на запрос в пути, не удержав ответ службы"
INSTEAD = ("окно теста — на подставной службе, которая отвечает по слову теста (`window/stand_in.rs`: `Service::holding`, "
           "потом `answer()` и `Frames::quiet`), или порт, на который тест отвечает сам (`Held`)")
HEADER = """
Tests of nova-brain-app that assert a request under way without holding its answer
(scripts/hygiene.d/answers_held.py): the refusal of a missing service lands inside the press (#1348, #1362, #1366).
"""

CRATE = "crates/nova-brain-app/"
# `assert!(w.app.projects.busy …`, `assert!(w.app.projects.listing, …`: true, not `!….busy`.
FLAG = re.compile(r"\bassert!\(\s*[\w.()]*\.(busy|listing)\b")
# `assert_eq!(w.app.note(), Some("Проект «Сайт» удаляется…")`.
NOTE = re.compile(r"\bassert(_eq)?!\([^;]*\bnote\(\)[^;]*…\"")
HOLDS = re.compile(r"\bService::holding\(|\bHeld\b|\b\w+_through\(|\btap_requests\(|\.tap\(\)")


def count(root):
    paths = [p for p in rust_files(root) if p.startswith(CRATE)]
    whole = test_files(root, paths)
    found = {}
    for path in paths:
        lines = read(root, path)
        if path in whole:
            start, tests = 0, lines
        else:
            _, tests = split_tests(lines)
            start = len(lines) - len(tests)
        if not tests or any(HOLDS.search(line) for line in tests):
            continue
        hits = [(start + i + 1, line.strip()) for i, line in enumerate(tests)
                if not line.strip().startswith("//") and (FLAG.search(line) or NOTE.search(line))]
        if hits:
            found[path] = hits
    return found

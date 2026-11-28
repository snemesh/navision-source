# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Nothing that reads as a key, a token or a password in any file of the
sources (scripts/check-public --source, scripts/secret_shapes.py).

The sources are open, tests, comments, docs and fixtures with them. A made-up
key and a real one look the same, so a reader cannot tell which a file holds,
and a real one written «for a test» is public the day it is merged: none is
written whole. This rule says so in the pull request that brings one.

Instead: a test that needs a sample for a filter builds it from parts, so that
the file's text holds no whole one — `format!("ghp_{}", "0123…")`,
`concat!("AKIA", "QWERTZ…")`, `"sk-ant-" + "x" * 30` — and still checks what
it checked; a doc says `<ключ>` or `$TOKEN`. A third party's own file is a row
of scripts/public-allow with its reason.
"""

import os
import sys


def _shapes(root):
    scripts = os.path.join(root, "scripts")
    if scripts not in sys.path:
        sys.path.insert(0, scripts)
    import secret_shapes
    return secret_shapes


def check(root):
    shapes = _shapes(root)
    # The place and the rule, never the value: the message is a log others read.
    return [f"{f.path}:{line}: {shapes.WHAT[f.rule]} ({f.rule}, {len(f.text)} знаков) написан целиком — в открытых исходниках "
            "ключей нет: образец для теста собрать из частей (scripts/hygiene.d/secret_literals.py), "
            "чужой файл — строка в scripts/public-allow"
            for f, line in shapes.findings(root)]

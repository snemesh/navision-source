# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The worktree, the branch and the build of an open session are never removed
(#1119): whatever destroys in a checkout of nova-agentd does it under a lease
from the hub (crates/nova-agentd/src/hub/worktree/lease.rs). The proof is the
type: the function that removes a worktree (`git worktree remove`), deletes a
branch (`update-ref -d`, `branch -D`) or removes a folder of a checkout
(`remove_dir_all` in hub/worktree/ and hub/reclaim/) takes a `Lease`. A new
path that destroys without one fails here, naming the line."""

import re

from _files import read, rust_files, split_tests

AGENTD = "crates/nova-agentd/src/"
# What destroys in a git checkout, anywhere in nova-agentd.
GIT = re.compile(r'"worktree",\s*"remove"|"update-ref",\s*"-d"|"branch",\s*"-D"')
# Removing a folder: a checkout's, where the worktrees and the sweeps live.
FOLDER = re.compile(r"remove_dir_all\(")
FOLDER_IN = (AGENTD + "hub/worktree/", AGENTD + "hub/reclaim/")
FN = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?fn\s+\w+")


def signature(code, at):
    """The signature of the function line `at` is in: from its `fn` line to
    the `{` that opens it; empty when there is none above."""
    for i in range(at, -1, -1):
        if FN.match(code[i]):
            sig = []
            for line in code[i:at + 1]:
                sig.append(line)
                if "{" in line:
                    break
            return " ".join(sig)
    return ""


def check(root):
    bad = []
    for path in rust_files(root):
        # Test modules (`tests.rs`, `*_tests.rs`) make and drop repositories of their own.
        if not path.startswith(AGENTD) or path.endswith("tests.rs"):
            continue
        code, _ = split_tests(read(root, path))
        folders = path.startswith(FOLDER_IN)
        for i, line in enumerate(code):
            if line.strip().startswith("//"):
                continue
            if not (GIT.search(line) or (folders and FOLDER.search(line))):
                continue
            if "Lease" not in signature(code, i):
                bad.append(
                    "%s:%d: удаление в рабочем дереве без аренды — функция должна брать `&Lease` "
                    "(hub/worktree/lease.rs: дерево, ветка и сборка открытой сессии не удаляются)" % (path, i + 1)
                )
    return bad

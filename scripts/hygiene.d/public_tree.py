# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Nothing personal in what goes public (scripts/check-public --tree).

A release carries scripts/, session/ and design/ as they are, the site is
site/ and public/README.md, and the programs carry the strings of the crates'
code. A LAN address, a machine's or a person's name, a home folder, a key or a
private repository's name written there would reach the public repository at
the next scripts/publish-public, which then refuses to go: this rule says so in
the pull request that brings it, not on the day of the release.

Instead: an example address from 192.0.2.0/24 or localhost, /home/user, a role
(«автор», «сервер сборки»); a finding that is public on purpose — a row of
scripts/public-allow with its reason.
"""

import importlib.machinery
import importlib.util
import os
import sys


def _check_public(root):
    scripts = os.path.join(root, "scripts")
    if scripts not in sys.path:
        sys.path.insert(0, scripts)
    loader = importlib.machinery.SourceFileLoader("check_public", os.path.join(scripts, "check-public"))
    spec = importlib.util.spec_from_loader("check_public", loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


def check(root):
    cp = _check_public(root)
    return [f"{f.path}: {f.rule} «{f.text}» уйдёт в открытый репозиторий (scripts/check-public, docs/INSTALL.md); "
            "пример — 192.0.2.x, localhost, /home/user; нарочно публичное — строка в scripts/public-allow"
            for f in cp.tree_findings(root)]

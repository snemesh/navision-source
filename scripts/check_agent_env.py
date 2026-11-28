# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Environment of local agent fixtures used by the headless checks."""

import os
import shutil


def fixture_path(fixtures=None):
    """Search only explicit fixtures and system utilities, independent of caller PATH."""
    system = "/usr/bin:/bin"
    for cli in ("claude", "codex"):
        if shutil.which(cli, path=system) and not (fixtures and shutil.which(cli, path=fixtures)):
            raise RuntimeError("Offline check would find system %s; provide a fixture for it" % cli)
    return os.pathsep.join((fixtures, system)) if fixtures else system


def agent_env(env, home, fixtures=None):
    """Use the scenario's private home for CLI discovery and settings."""
    return dict(env, HOME=home, PATH=fixture_path(fixtures), CODEX_HOME=os.path.join(home, "codex"),
                CLAUDE_CONFIG_DIR=os.path.join(home, ".claude"))

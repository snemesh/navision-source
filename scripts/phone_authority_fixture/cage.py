# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The one bwrap recipe of the phone's confinement checks (check-phone-authority, check-phone-relay).

Reviewed with the authority prototype; each check adds only its read-only binds (probes, the binary).
"""
from pathlib import Path
import resource

AUTHORITY = Path(__file__).resolve().parent

RECIPE = ["bwrap", "--unshare-user", "--disable-userns", "--assert-userns-disabled", "--unshare-pid",
          "--unshare-net", "--unshare-ipc", "--unshare-uts", "--die-with-parent", "--new-session",
          "--cap-drop", "ALL", "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin",
          "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64", "--proc", "/proc",
          "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run", "--clearenv",
          "--setenv", "PATH", "/usr/bin", "--setenv", "HOME", "/tmp", "--chdir", "/tmp"]


def bwrap(binds):
    """The recipe with `{host path: cage path}` bound read-only."""
    args = list(RECIPE)
    for source, target in binds.items():
        args += ["--ro-bind", source, target]
    return args


def child_limits():
    # Disposable cage process only; never applied to the user or session.
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    resource.setrlimit(resource.RLIMIT_NOFILE, (64, 64))
    resource.setrlimit(resource.RLIMIT_CPU, (10, 10))

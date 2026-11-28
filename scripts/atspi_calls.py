# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Plain calls on the accessibility bus with gdbus, as an assistive client
(or an agent that skips nova-mcp) makes them: the checks' own AT-SPI client."""

import re
import subprocess


def gdbus(*args, address=None, timeout=10):
    bus = ["--address", address] if address else ["--session"]
    r = subprocess.run(["gdbus", "call", *bus, *args], capture_output=True, text=True, timeout=timeout)
    return r.stdout.strip() if r.returncode == 0 else None


class Atspi:
    """Plain calls on the accessibility bus, as an assistive client makes them."""

    def __init__(self):
        out = gdbus("--dest", "org.a11y.Bus", "--object-path", "/org/a11y/bus", "--method", "org.a11y.Bus.GetAddress")
        self.address = re.search(r"'([^']*)'", out).group(1)

    def call(self, dest, path, method, *args):
        return gdbus("--dest", dest, "--object-path", path, "--method", method, *args, address=self.address, timeout=5)

    def children(self, dest, path):
        out = self.call(dest, path, "org.a11y.atspi.Accessible.GetChildren") or ""
        # gdbus says `objectpath` before the first path only.
        return re.findall(r"\('([^']*)', (?:objectpath )?'([^']*)'\)", out)

    def apps_of(self, pid):
        """The registered apps of process `pid`: (bus name, root path)."""
        found = []
        for name, path in self.children("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root"):
            out = gdbus("--dest", "org.freedesktop.DBus", "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.GetConnectionUnixProcessID", name, address=self.address)
            if out and re.search(r"\b%d\b" % pid, out):
                found.append((name, path))
        return found

    def name(self, dest, path):
        out = self.call(dest, path, "org.freedesktop.DBus.Properties.Get", "org.a11y.atspi.Accessible", "Name") or ""
        m = re.search(r"<'(.*)'>", out)
        return m.group(1) if m else ""

    def find(self, dest, root, label, depth=6):
        """The first element named `label` under `root`."""
        todo = [(root, 0)]
        while todo:
            path, d = todo.pop(0)
            if self.name(dest, path) == label:
                return path
            if d < depth:
                todo.extend((p, d + 1) for _, p in self.children(dest, path))
        return None

# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The Помощник window on a headless NovaOS of a check's own, for
`check-brain-layout` and `check-brain` (`docs/TEST-PLAN.md`, «Помощник как
Claude Code»): `fake_agentd` (nova-brain-app's stand-in for `nova-agentd`,
canned sessions) on the desk's private runtime folder, `nova-brain` showing
one of its sessions, the window's accessibility tree read with nova-mcp's
`ui_tree` (what is on screen, by name, in desktop px), and the Wayland
traffic of the window (`WAYLAND_DEBUG`) for its frames.

fake_agentd's sessions (`crates/nova-brain-app/examples/fake_agentd`):
1 waits for a permission after a markdown answer, 3 for a dangerous one
(`rm -rf`), 4 fixes a test with a plan, diffs and an edit waiting for a
permission, 5 has a rich Markdown answer; with `--dispatcher`, 6 is the
Диспетчер with tasks 7 and 8 under it; `extra=["--terminal"]` adds 12,
the «Терминал» scene.

Nothing reaches the user's own service or desktop: `NOVA_AGENT_SOCKET` is
dropped and the desk has its own `XDG_RUNTIME_DIR`.
"""

import json
import os
import re
import socket
import subprocess
import threading
import time

from headless_desk import RELEASE, UI_WAIT, Desk, Mcp, need, wait_for

FAKE = os.path.join(RELEASE, "examples", "fake_agentd")
BRAIN = os.path.join(RELEASE, "nova-brain")
MCP = os.path.join(RELEASE, "nova-mcp")
BUILD = "cargo build --release -p nova-comp -p nova-ctl -p nova-brain-app -p nova-mcp --bins --example fake_agentd"

# The user's service must never answer a check's window.
os.environ.pop("NOVA_AGENT_SOCKET", None)

# A line of ui_tree: `#id role "name" (description) [states] = "value" · x,y w×h`.
NODE = re.compile(r'#(\w+) ([^"\[·]+?)(?: "((?:[^"\\]|\\.)*)")?(?: \(([^)]*)\))?(?: \[([^\]]*)\])?(?: = "((?:[^"\\]|\\.)*)")? · (-?\d+),(-?\d+) (\d+)×(\d+)')


class Node:
    def __init__(self, m):
        self.role, self.name = m.group(2).strip(), (m.group(3) or "").replace('\\"', '"')
        # What it says besides its name: a chat's state, a chip's choice.
        self.description = m.group(4) or ""
        self.states = {s.strip() for s in (m.group(5) or "").split(",") if s.strip()}
        # The value as the tree prints it: a field's text, newlines as \n.
        self.value = (m.group(6) or "").replace('\\"', '"').replace("\\n", "\n")
        self.x, self.y, self.w, self.h = (int(m.group(i)) for i in range(7, 11))

    @property
    def centre(self):
        return (self.x + self.w / 2, self.y + self.h / 2)

    @property
    def checked(self):
        return "checked" in self.states or "pressed" in self.states

    def __repr__(self):
        return "%s «%s» %d,%d %d×%d%s" % (self.role, self.name, self.x, self.y, self.w, self.h, " [on]" if self.checked else "")


def parse_tree(text):
    return [Node(m) for m in (NODE.search(line) for line in (text or "").splitlines()) if m]


class Wire:
    """The Wayland traffic of one client (WAYLAND_DEBUG on its stderr),
    read on a thread so the client never blocks on a full pipe: the times
    of its commits and of the configures it was sent, in seconds of
    `time.monotonic()` (the debug stamps are the client's own clock, so
    they are mapped by the time each line is read)."""

    STAMP = re.compile(r"^\[\s*(\d+\.\d+)\]")

    def __init__(self, p, log_path):
        self.commits, self.configures, self.first_commit = [], [], None
        self._attached = False
        self._log = open(log_path, "w")
        self._t = threading.Thread(target=self._read, args=(p,), daemon=True)
        self._t.start()

    def _read(self, p):
        for line in p.stderr:
            now = time.monotonic()
            if " -> " in line and "wl_surface" in line:
                if ".attach(wl_buffer" in line:
                    self._attached = True
                elif ".commit()" in line and self._attached:
                    self.commits.append(now)
                    if self.first_commit is None:
                        self.first_commit = now
            elif "xdg_toplevel" in line and ".configure(" in line and " -> " not in line:
                self.configures.append(now)
            # Only the lines that matter are kept: a streamed reply is
            # thousands of requests.
            if ".commit()" in line or ".configure(" in line:
                self._log.write(line)
        self._log.close()

    def commits_between(self, t0, t1):
        return sum(1 for t in self.commits if t0 <= t < t1)


def listening(path):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as probe:
        try:
            probe.connect(path)
        except (FileNotFoundError, ConnectionRefusedError):
            return False
        return True


class Brain:
    """fake_agentd on `desk`'s runtime folder and nova-brain windows on it."""

    def __init__(self, desk, dispatcher=False, piece_ms=40, extra=()):
        for path, what in ((FAKE, "fake_agentd"), (BRAIN, "nova-brain"), (MCP, "nova-mcp")):
            need(path, "%s (%s)" % (what, BUILD))
        self.desk = desk
        os.makedirs(os.path.join(desk.runtime, "nova"), mode=0o700, exist_ok=True)
        self.sock = os.path.join(desk.runtime, "nova", "agent.sock")
        argv = [FAKE, self.sock, "--piece-ms", str(piece_ms)] + (["--dispatcher"] if dispatcher else []) + list(extra)
        self.agentd = desk.spawn(argv, log="fake_agentd.log")
        if not wait_for(lambda: listening(self.sock), alive=lambda: self.agentd.poll() is None):
            raise SystemExit("fake_agentd did not listen on %s, see %s" % (self.sock, os.path.join(desk.out, "fake_agentd.log")))
        self.p, self.wire, self.mcp = None, None, None

    def open(self, args, wire=False):
        """nova-brain with `args` (`--session 4`, `--new`); its window.
        `wire`: read its Wayland traffic (`self.wire`)."""
        env = dict(self.desk.env, WAYLAND_DEBUG="client") if wire else self.desk.env
        log = open(os.path.join(self.desk.out, "nova-brain.log"), "a")
        self.p = subprocess.Popen([BRAIN, *args], env=env, stdout=log, stderr=subprocess.PIPE if wire else log, text=True, errors="replace")
        self.desk.procs.append(self.p)
        if wire:
            self.wire = Wire(self.p, os.path.join(self.desk.out, "nova-brain.wayland.txt"))
        w = self.desk.wait_window(lambda w: w.get("app_id") == "nova-brain", alive=lambda: self.desk.alive() and self.p.poll() is None)
        # Past its opening animation (the frame grows into place).
        self.desk.settle()
        return w and self.window()

    def window(self):
        return self.desk.window(lambda w: w.get("app_id") == "nova-brain")

    def place(self, x, y, w, h):
        """Move and size the window (`nova-ctl move`: x, y, w, h of the
        whole frame, the compositor's title bar counted, though this window
        draws its own title row in the strip), then wait until it has drawn
        that width. Returns its frame."""
        win = self.window()
        self.desk.ctl("move", win["id"], x, y, w, h)

        def sized():
            f = (self.window() or {}).get("surface") or {}
            return f if f and abs(f["w"] - w) <= 1 else None
        got = wait_for(sized, alive=self.desk.alive)
        self.desk.settle()
        return got

    def nodes(self):
        if self.mcp is None:
            self.mcp = Mcp(self.desk, MCP)
        return parse_tree(self.mcp.call("ui_tree", window_id=self.window()["id"]))

    def wait_nodes(self, cond, limit=UI_WAIT):
        """The tree once `cond(nodes)` holds (it follows a click a frame
        later), else the last one read and False."""
        last = []

        def look():
            last[:] = self.nodes()
            return cond(last)
        ok = wait_for(look, limit, alive=lambda: self.desk.alive() and self.p.poll() is None)
        return list(last), bool(ok)

    def close(self):
        if self.mcp:
            self.mcp.close()
            self.mcp = None


def journal(sock, of):
    """Session `of`'s journal items, from fake_agentd."""
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(30)
    s.connect(sock)
    s.sendall(json.dumps({"op": "attach", "id": of, "after": 0}).encode() + b"\n")
    items, buf = [], b""
    while True:
        while b"\n" not in buf:
            chunk = s.recv(1 << 20)
            if not chunk:
                return items
            buf += chunk
        line, buf = buf.split(b"\n", 1)
        m = json.loads(line)
        if m.get("kind") != "entry":
            s.close()
            return items
        items.append(m["entry"]["item"])


def answers(sock, of):
    return [(i["approval"], i["decision"]) for i in journal(sock, of) if i.get("type") == "answered"]


def frame(win):
    f = win["surface"]
    return f["x"], f["y"], f["w"], f["h"]

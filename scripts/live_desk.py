# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The desktop this session runs on, for the `--live` runs of the response
checks (`docs/TEST-PLAN.md`, «Отклик»): the same calls as
`headless_desk.Desk`, but nothing is started or restarted — the
compositor is the one of `WAYLAND_DISPLAY` (the installed NovaOS after
`scripts/promote`), and only the windows a check opens are closed again.
Under `scripts/nova-sandbox run` it is the sandbox (`docs/SANDBOX.md`).

The agent's hands move the user's pointer here: the user sees the halo,
and any real input stops a gesture («the user took over»), which the
checks report instead of measuring on.
"""

import json
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from headless_desk import CTL, UI_WAIT, Desk, wait_for  # noqa: E402


# The Wayland socket of the session on the monitor (its default name, as
# `scripts/nova-portals` has it).
SESSION_SOCKET = "wayland-nova"
# The installed NovaOS (`scripts/promote`): its apps are what a live run
# measures. In a sandbox (`scripts/nova-sandbox run`) the sandbox's build.
INSTALLED = os.environ.get("NOVA_SANDBOX_BUILD") or "/usr/lib/novaos/current/target/release"


class LiveDesk:
    def __init__(self, out):
        self.out = out
        os.makedirs(out, exist_ok=True)
        self.env = dict(os.environ)
        if not self.env.get("WAYLAND_DISPLAY"):
            # A shell outside the desktop (ssh to localhost): the
            # session's socket by its default name.
            if not os.path.exists(os.path.join(os.environ.get("XDG_RUNTIME_DIR", ""), SESSION_SOCKET)):
                raise SystemExit("--live needs the session's WAYLAND_DISPLAY (no %s either)" % SESSION_SOCKET)
            self.env["WAYLAND_DISPLAY"] = SESSION_SOCKET
        self.procs = []
        if self.ctl("version").returncode != 0:
            raise SystemExit("no NovaOS answers on this session's control socket")
        sandbox = self.env.get("NOVA_SANDBOX")
        print("  --live on %s" % ("sandbox «%s» (headless, not the monitor)" % sandbox if sandbox else "the desktop on the monitor"), flush=True)

    def alive(self):
        return True

    def ctl(self, *args):
        return subprocess.run([CTL, *map(str, args)], env=self.env, capture_output=True, text=True)

    def ctl_json(self, *args):
        try:
            return json.loads(self.ctl(*args, "--json").stdout)
        except json.JSONDecodeError:
            return None

    def spawn(self, argv, env=None, log=None):
        dest = open(os.path.join(self.out, log), "w") if log else subprocess.DEVNULL
        p = subprocess.Popen(list(argv), env=dict(self.env, **(env or {})), stdout=dest, stderr=subprocess.STDOUT if log else subprocess.DEVNULL)
        self.procs.append(p)
        return p

    def gesture(self, g, pace="instant"):
        return self.ctl("gesture", json.dumps(g), "--pace", pace)

    def settle(self):
        self.ctl("settle")

    # A screenshot as the headless desk takes one (same calls, same checks).
    shot = Desk.shot

    def windows(self):
        return self.ctl_json("windows") or []

    def window(self, pred):
        return next((w for w in self.windows() if pred(w)), None)

    def wait_window(self, pred, limit=UI_WAIT, alive=None):
        return wait_for(lambda: self.window(pred), limit, alive or self.alive)

    def close(self):
        for p in self.procs:
            if p.poll() is None:
                p.terminate()
        for p in self.procs:
            try:
                p.wait(timeout=5)  # SIGTERM was sent; a client that ignores it is killed
            except subprocess.TimeoutExpired:
                p.kill()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

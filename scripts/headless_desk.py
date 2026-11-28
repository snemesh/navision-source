# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A headless NovaOS of a check's own, for the `check-*` scripts of the
rework test plan (`docs/TEST-PLAN.md`): a private, short runtime folder and
config home, so the desktop on the monitor and the session's services
(nova-agentd, nova-voxd, nova-sysd) never see it; `nova-ctl` against its
socket; the hands (`gesture`) at instant pace; screenshots as `Png`.

A check that needs a function not merged yet calls `skip(reason)`: it exits
with SKIP_CODE, and `scripts/check-rework` counts it as skipped, not failed.

Waits never sleep a fixed time and hope (`headless_wait.py`):
`Desk.until` waits for what the check needs, `Desk.expect` for exactly
what it checks, `Desk.idle` until what an action started is over; each
gives up at once when a process it waits on exits, and when nothing in the
check's processes runs any more — never after a guessed time. The
compositor's own frame is read back on request (`Desk.frame`), never by
stopping it at a deadline (`--after`, which is for the benches).
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from headless_png import Png  # noqa: E402,F401  (re-exported for the checks)
from headless_wait import Stuck, idle, lines, until  # noqa: E402,F401  (re-exported for the checks)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
RELEASE = os.path.join(TARGET, "release")
COMP = os.environ.get("NOVA_COMP") or os.path.join(RELEASE, "nova-comp")
CTL = os.environ.get("NOVA_CTL") or os.path.join(RELEASE, "nova-ctl")

# automake's "skipped" exit code: the orchestrator tells a skip from a failure.
SKIP_CODE = 77

# How long a desktop or a window may take to show up. A cold nova-comp is up
# in ~0.3 s and a NovaOS app draws its first frame in ~60 ms on a quiet
# machine; this one builds 13 branches at once (load 90 on 24 cores was
# seen), where a start took several seconds. A wait also ends at once when
# the process behind it exits, so the limit only matters for a hang: then
# the check fails saying what it waited for and how long.
UI_WAIT = 30.0
# Poll step of `wait_for`: short against UI_WAIT, long enough not to load
# the compositor with nova-ctl calls.
POLL = 0.1


# Settings of a desk that goes quiet when nothing happens ([`Desk.idle`]):
# no wallpaper motion or dust, light at any hour (the default theme
# follows the clock).
STILL = {"theme": "light", "dust": False, "motion": False}


# How many times slower a check that catches a motion midway runs every
# animation (NOVA_SLOW_MOTION, crates/nova-anim/src/clock.rs): the
# compositor's and its apps', as macOS's slow animations do. On Mesa's
# llvmpipe (NOVA_SOFTWARE_RENDER=1, the CI runner) a frame of 1600×1000
# takes tens of milliseconds and a screenshot about a hundred, so a spring
# of 0.3 s gets a handful of frames and a burst of screenshots catches it
# once or not at all; slowed SLOW times it gets SLOW times more of both. On
# a GPU motion runs at its own speed. NOVA_CHECK_SLOW sets it by hand.
SLOW = 6


def slow_motion():
    """The slowdown for a check that catches motion midway: SLOW on the
    software renderer, 1 (real time) on a GPU, or NOVA_CHECK_SLOW."""
    asked = os.environ.get("NOVA_CHECK_SLOW")
    if asked:
        return max(1.0, float(asked))
    return float(SLOW) if os.environ.get("NOVA_SOFTWARE_RENDER") == "1" else 1.0


def judges_time():
    """Whether a check may fail on how long frames or work take: not on
    the software renderer, where llvmpipe draws on the runner's own CPU,
    next to the clients and the check, and the times measure that CPU,
    not NovaOS (CI compares no times there: docs/test-baseline/ci/). The
    numbers are printed all the same; a GPU judges them."""
    return os.environ.get("NOVA_SOFTWARE_RENDER") != "1"


def timed_check(checks, ok, what):
    """`checks.check(ok, what)` where times are judged ([`judges_time`]),
    else the line is printed as information and passes."""
    if judges_time():
        return checks.check(ok, what)
    print("  info  %s — software render, not judged" % what)
    return True


# Frames a second motion moves by on a desk whose check reads its motion
# frame by frame (NOVA_MOTION_FRAMES, crates/nova-anim/src/clock.rs): each
# frame nova-comp draws moves every animation by one 60th of a second,
# however long the frame took, so the frames of a motion are the same
# steps on a quiet machine and on a runner whose frame took half a second
# (#1151). Wall time no longer decides which moments of a motion are drawn.
MOTION_FRAMES = 60


class RawFrame:
    """A frame nova-comp wrote (`--frames DIR`: raw RGBA, `…-WxH.rgba`), read
    as a Png is (`w`, `h`, `rgba(x, y)`), a row at a time from the file: a
    frame is megabytes, a motion dozens of them."""

    def __init__(self, path):
        self.path = path
        self.w, self.h = map(int, os.path.basename(path)[:-5].rsplit("-", 1)[1].split("x"))
        self.row, self.at = b"", None

    def rgba(self, x, y):
        if self.at != y:
            with open(self.path, "rb") as f:
                f.seek(y * self.w * 4)
                self.row, self.at = f.read(self.w * 4), y
        return tuple(self.row[x * 4:x * 4 + 4])

    def raw(self):
        with open(self.path, "rb") as f:
            return f.read()


def written(folder):
    """The frames written to `folder`, in the order drawn."""
    import glob
    return [RawFrame(p) for p in sorted(glob.glob(os.path.join(folder, "*.rgba")))]


def drop_written(folder):
    """Forget the frames written so far: what comes next is the motion."""
    import glob
    for p in glob.glob(os.path.join(folder, "*.rgba")):
        os.remove(p)


def frames_env():
    """The environment that moves a desktop's motion by frames drawn."""
    return {"NOVA_MOTION_FRAMES": str(MOTION_FRAMES)}


def slow_env(slow):
    """The environment that slows a desktop's motion `slow` times: for
    nova-comp and every app it starts (they inherit it)."""
    return {"NOVA_SLOW_MOTION": "%g" % slow} if slow != 1 else {}


def skip(reason):
    print("SKIP: " + reason)
    sys.exit(SKIP_CODE)


def need(path, what):
    """Skip unless the binary `path` is built."""
    if not os.path.exists(path):
        skip("%s is not built (%s); cargo build --release --workspace --bins --examples" % (what, path))


def has_gpu():
    """A render node to draw on, or NOVA_SOFTWARE_RENDER=1: nova-comp then
    draws with Mesa's llvmpipe (CI runners have no GPU)."""
    if os.environ.get("NOVA_SOFTWARE_RENDER") == "1":
        return True
    return any(n.startswith("renderD") for n in os.listdir("/dev/dri")) if os.path.isdir("/dev/dri") else False


class Checks:
    """`ok` / `FAIL` lines and the exit code."""

    def __init__(self):
        self.failures = []

    def check(self, ok, what):
        print(("  ok    " if ok else "  FAIL  ") + what)
        if not ok:
            self.failures.append(what)
        return ok

    def finish(self, out=None):
        if out:
            print("output in " + out)
        if self.failures:
            print("%d failed" % len(self.failures))
            sys.exit(1)
        print("all passed")
        sys.exit(0)


def load_png(path, what=None):
    """The PNG at `path`, or None with the reason printed: a capture that
    was not taken fails its check, not the script with a traceback."""
    what = what or os.path.basename(path)
    if not os.path.exists(path):
        print("  png   %s was not written" % what)
        return None
    try:
        return Png(path)
    except (OSError, zlib.error, ValueError, IndexError) as e:
        print("  png   %s is not a whole PNG (%s, %d bytes)" % (what, e, os.path.getsize(path)))
        return None


def expect(checks, cond, what, **kw):
    """Wait for exactly what is checked ([`until`]) and record it: `cond`'s
    value, or None with a FAIL line saying why it did not come."""
    try:
        got = until(cond, what, **kw)
    except Stuck as e:
        checks.check(False, "%s — %s" % (what, e))
        return None
    checks.check(True, what)
    return got


def wait_for(cond, limit=UI_WAIT, alive=None):
    """`cond()`'s first truthy value within `limit` seconds, else None;
    None at once when `alive()` says the awaited process is gone."""
    until = time.time() + limit
    while True:
        got = cond()
        if got:
            return got
        if time.time() > until or (alive is not None and not alive()):
            return None
        time.sleep(POLL)


class Desk:
    """One headless NovaOS. `settings` is written as its settings.json;
    `args` go to nova-comp after the backend and size."""

    def __init__(self, name, out, size=(1600, 1000), scale=1, settings=None, args=(), env=None, drm=None, slow=False, by_frames=False, pass_fds=()):
        """`drm`: a test monitor instead of a headless output — the udev
        backend on that KMS device of the check's own (vkms, `check-kms`),
        opened without a seat; `size` is then the device's mode.
        `slow`: the check catches motion midway — every animation runs
        `self.slow` times slower where frames are slow ([`slow_motion`]);
        the check stretches its own waits for a motion by it.
        `by_frames`: the check reads the frames of a motion (`--frames`):
        motion moves by frames drawn, not by the wall clock ([`MOTION_FRAMES`])."""
        if drm is None and not has_gpu():
            skip("no GPU render node in /dev/dri")
        need(COMP, "nova-comp")
        need(CTL, "nova-ctl")
        self.name, self.out = name, out
        os.makedirs(out, exist_ok=True)
        # Socket paths have 108 bytes at most: a short folder under /tmp.
        self.runtime = tempfile.mkdtemp(prefix="nd.", dir="/tmp")
        os.chmod(self.runtime, 0o700)
        self.home = tempfile.mkdtemp(prefix="desk-%s-" % name)
        self.config = os.path.join(self.home, "config")
        os.makedirs(os.path.join(self.config, "nova"))
        os.makedirs(os.path.join(self.home, "state"))
        os.makedirs(os.path.join(self.home, "data"))
        with open(os.path.join(self.config, "nova", "settings.json"), "w") as f:
            json.dump(settings if settings is not None else {"theme": "light", "dust": False}, f)
        self.socket = "wayland-%s" % name
        base = dict(os.environ)
        # NOVA_MACHINE_SESSION: a copy is never the machine's session (#1645).
        for var in ("NOVA_COMP_SOCKET", "WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY", "NO_AT_BRIDGE", "NOVA_MACHINE_SESSION"):
            base.pop(var, None)
        base.update(NOVA_WAYLAND_SOCKET=self.socket, XDG_RUNTIME_DIR=self.runtime,
                    XDG_CONFIG_HOME=self.config, XDG_STATE_HOME=os.path.join(self.home, "state"),
                    XDG_DATA_HOME=os.path.join(self.home, "data"))
        self.slow = slow_motion() if slow else 1.0
        base.update(slow_env(self.slow))
        if by_frames:
            base.update(frames_env())
        base.update(env or {})
        self.log_path = os.path.join(out, "nova-comp.log")
        self.log = open(self.log_path, "w")
        if drm is None:
            argv = [COMP, "--backend", "headless", "--size", "%dx%d" % size, "--scale", str(scale), *args]
        else:
            # libseat opens the device as it is: never logind's seat of the user.
            base["LIBSEAT_BACKEND"] = "noop"
            argv = [COMP, "--drm", drm, "--scale", str(scale), *args]
        self.comp = subprocess.Popen(argv, env=base, stdout=self.log, stderr=subprocess.STDOUT, pass_fds=pass_fds)
        self.env = dict(base, WAYLAND_DISPLAY=self.socket)
        self.procs = []
        sock = os.path.join(self.runtime, self.socket)
        # The control socket comes up after the Wayland one: a `nova-ctl
        # spawn` sent in between is lost, so wait for nova-ctl to answer.
        if not wait_for(lambda: os.path.exists(sock) and self.ctl("version").returncode == 0, alive=self.alive):
            self.close()
            raise SystemExit("nova-comp did not start, see " + self.log_path)

    def alive(self):
        return self.comp.poll() is None

    def until(self, cond, what, waiting_on=(), **kw):
        """`cond()`'s first truthy value ([`until`]): the wait ends at once
        when nova-comp or a process of `waiting_on` exits, and when the
        check's processes stay quiet without it. Raises `Stuck`."""
        return until(cond, what, waiting_on=[self.comp, *waiting_on], **kw)

    def expect(self, checks, cond, what, waiting_on=(), **kw):
        """[`expect`] with nova-comp waited on too."""
        return expect(checks, cond, what, waiting_on=[self.comp, *waiting_on], **kw)

    def idle(self, what="the screen to settle", waiting_on=()):
        """Until what the last action started is over: the check's
        processes did no work for a while ([`idle`]). Raises `Stuck`.
        Needs a still wallpaper (settings `"motion": false`, `STILL`):
        its waves start after a second and a half of quiet and keep
        nova-comp drawing."""
        return idle(what, waiting_on=[self.comp, *waiting_on])

    def drawn(self, pred, what, waiting_on=()):
        """The window `pred` picks, once its app drew it (`drawn`): listed is
        not enough, its first buffer may come seconds later on a loaded
        machine. Raises `Stuck`."""
        return self.until(lambda: next((w for w in self.windows() if pred(w) and w.get("drawn")), None), what, waiting_on)

    def frame(self, name, output=None):
        """The frame the monitor shows now, as it composed it, read back
        after its next frame (`nova-ctl scanout`), as the PNG `name` in
        out; None when it was not read back (the reason is printed)."""
        path = os.path.join(self.out, name + ".png")
        done = self.ctl("scanout", path, *(("--output", output) if output else ()))
        if done.returncode != 0:
            print("  frame %s not read back: %s" % (name, (done.stderr or done.stdout).strip()[:300]))
            return None
        return load_png(path, name)

    def ctl(self, *args):
        return subprocess.run([CTL, *map(str, args)], env=self.env, capture_output=True, text=True)

    def ctl_json(self, *args):
        try:
            return json.loads(self.ctl(*args, "--json").stdout)
        except json.JSONDecodeError:
            return None

    def x11_env(self, display):
        """What NovaOS gives the X11 apps it starts on X display `display`
        (":N"): it and the file with the cookie it lets in (nova-comp's
        xwayland/auth.rs)."""
        return {"DISPLAY": display, "XAUTHORITY": os.path.join(self.runtime, "nova", "xauth", "X" + display.lstrip(":"))}

    def spawn(self, argv, env=None, log=None):
        """A program of this desktop; its output to `log` (a name in out)."""
        dest = open(os.path.join(self.out, log), "w") if log else subprocess.DEVNULL
        p = subprocess.Popen(list(argv), env=dict(self.env, **(env or {})), stdout=dest, stderr=subprocess.STDOUT if log else subprocess.DEVNULL)
        self.procs.append(p)
        return p

    def client(self, argv, name, env=None):
        """A program of this desktop whose output the check reads
        ([`Client`]), written to `name`.txt in out."""
        return Client(self, self.spawn(argv, env=env, log=name + ".txt"), os.path.join(self.out, name + ".txt"), name)

    def finish(self, argv, name, env=None):
        """Run `argv` to its end: (exit code, its output). A program that
        hangs while nothing else works is killed: (None, why)."""
        c = self.client(argv, name, env)
        try:
            return c.finish(), c.text()
        except Stuck as e:
            c.p.kill()
            c.p.wait()
            return None, str(e)

    def gesture(self, g):
        return self.ctl("gesture", json.dumps(g), "--pace", "instant")

    def keys(self, combo):
        r = self.gesture({"kind": "keys", "combo": combo})
        self.settle()
        return r

    def type(self, text):
        r = self.gesture({"kind": "type", "text": text})
        self.settle()
        return r

    def click(self, x, y):
        r = self.ctl("pointer", int(x), int(y), "--click")
        self.settle()
        return r

    def settle(self):
        """Until the screen stops changing (nova-ctl settle), so the next
        look sees what the last action did."""
        self.ctl("settle")

    def windows(self):
        return self.ctl_json("windows") or []

    def window(self, pred):
        return next((w for w in self.windows() if pred(w)), None)

    def wait_window(self, pred, limit=UI_WAIT, alive=None):
        return wait_for(lambda: self.window(pred), limit, alive or self.alive)

    def shot(self, name, *args):
        """The screenshot `name` in out, or None when it was not taken: the
        compositor refused it or could not write it whole (the file left
        behind is then cut short — /tmp is a tmpfs with a quota). The
        reason is printed; the check fails on the missing picture, not on
        a zlib error deep in the PNG reader."""
        path = os.path.join(self.out, name + ".png")
        done = self.ctl("screenshot", path, *args)
        if done.returncode != 0:
            print("  shot  %s not taken: %s" % (name, (done.stderr or done.stdout).strip()[:300]))
            return None
        if not os.path.exists(path):
            return None
        try:
            return Png(path)
        except (zlib.error, ValueError, IndexError) as e:
            print("  shot  %s is not a whole PNG (%s, %d bytes)" % (name, e, os.path.getsize(path)))
            return None

    def close(self):
        for p in self.procs:
            if p.poll() is None:
                p.terminate()
        for p in self.procs:
            try:
                p.wait(timeout=5)  # SIGTERM was sent; a client that ignores it is killed
            except subprocess.TimeoutExpired:
                p.kill()
        if self.comp.poll() is None:
            self.comp.terminate()
            try:
                self.comp.wait(timeout=10)  # nova-comp saves state on SIGTERM; a hang is killed
            except subprocess.TimeoutExpired:
                self.comp.kill()
        self.log.close()
        shutil.rmtree(self.runtime, True)
        shutil.rmtree(self.home, True)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


class Client:
    """A program of a desk and the output it wrote to a file."""

    def __init__(self, desk, p, path, name):
        self.desk, self.p, self.path, self.name = desk, p, path, name

    def text(self):
        with open(self.path, errors="replace") as f:
            return f.read()

    def said(self, prefix):
        """Its first line that starts with `prefix`, else None."""
        return next(iter(lines(self.path, prefix)), None)

    def wait_said(self, prefix):
        """Until it says a line starting with `prefix`; Stuck when it exits
        first or the desk goes quiet without it."""
        return self.desk.until(lambda: self.said(prefix), "%s to say «%s»" % (self.name, prefix), waiting_on=[self.p])

    def finish(self):
        """Its exit code, once it exits; Stuck when the desk goes quiet
        and it still runs."""
        return self.desk.until(lambda: self.p.poll() is not None and (self.p.returncode,), "%s to exit" % self.name)[0]


# --- Shared by check-files-large and check-watcher -------------------------

# How long one nova-mcp call may take: ui_tree walks only the rows on
# screen, a few ms on a quiet machine; under a load of 90 a call was seen to
# take seconds. A call is waited for while nova-mcp lives; this limit only
# ends a hang, and the check then fails naming the call.
MCP_WAIT = 60.0
OWN_BUS = "NOVA_CHECK_OWN_BUS"


def own_session_bus():
    """Run this script again inside a session bus and runtime folder of its
    own (dbus-run-session), as check-own-a11y does: the accessibility bus
    it starts, and the setting nova-mcp turns on, never reach the user's
    session. Call first thing; returns in the inner run only."""
    if os.environ.get(OWN_BUS) == "1":
        return
    for tool in ("dbus-run-session", "gdbus"):
        if not shutil.which(tool):
            skip("%s is missing (accessibility checks need a session bus of their own)" % tool)
    env = {k: v for k, v in os.environ.items() if k not in ("AT_SPI_BUS_ADDRESS", "DBUS_SESSION_BUS_ADDRESS")}
    runtime = tempfile.mkdtemp(prefix="nb.", dir="/tmp")
    env.update({OWN_BUS: "1", "GSETTINGS_BACKEND": "memory", "XDG_RUNTIME_DIR": runtime})
    try:
        code = subprocess.run(["dbus-run-session", "--", sys.executable, os.path.abspath(sys.argv[0]), *sys.argv[1:]], env=env).returncode
    finally:
        shutil.rmtree(runtime, True)
    sys.exit(code)


class Mcp:
    """One nova-mcp of a desk, kept running between calls (each call of a
    fresh one would turn the accessibility of the apps off and on again)."""

    def __init__(self, desk, path):
        need(path, "nova-mcp")
        self.p = subprocess.Popen([path], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=desk.env)
        self.n, self.buf = 0, b""
        self.log = open(os.path.join(desk.out, "mcp.txt"), "a")
        self._send("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "check", "version": "1"}})
        # The desk is the check's own NovaOS: its GUI tools act on it, not on
        # a testing desktop they would open inside it (an agent's default
        # since the routing of 817caf84; ui_tree then knew no window of the
        # check's, and every check-brain-* skipped, run 43140948447).
        self.call("desk_use", target="user", why="this check tests its own headless desktop")

    def _send(self, method, params):
        """The answer to one request, read line by line off the pipe (no
        buffered reader: select would not see lines it holds)."""
        import select
        self.n += 1
        self.p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n").encode())
        self.p.stdin.flush()
        fd = self.p.stdout.fileno()
        until = time.time() + MCP_WAIT
        while True:
            while b"\n" in self.buf:
                line, self.buf = self.buf.split(b"\n", 1)
                try:
                    r = json.loads(line)
                except ValueError:
                    continue
                if r.get("id") == self.n:
                    return r
            if time.time() > until or self.p.poll() is not None:
                return None
            if select.select([fd], [], [], 1.0)[0]:
                chunk = os.read(fd, 1 << 16)
                if not chunk:
                    return None
                self.buf += chunk

    def call(self, tool, **args):
        """The text of `tool`'s answer; None when nova-mcp did not answer
        within MCP_WAIT or said it failed."""
        r = self._send("tools/call", {"name": tool, "arguments": args})
        res = (r or {}).get("result") or {}
        text = "".join(c.get("text", "") for c in res.get("content", []))
        self.log.write("=== %s %s error=%s\n%s\n" % (tool, json.dumps(args, ensure_ascii=False), res.get("isError"), text))
        self.log.flush()
        return None if r is None or res.get("isError") else text

    def close(self):
        if self.p.poll() is None:
            self.p.stdin.close()
            try:
                self.p.wait(timeout=5)  # it ends on EOF, turning accessibility off; a hang is killed
            except subprocess.TimeoutExpired:
                self.p.kill()
        self.log.close()


def a11y_items(text, role="list item"):
    """(name, (x, y, w, h)) of every `role` line of a ui_tree / ui_find answer."""
    import re
    found = []
    for line in (text or "").splitlines():
        m = re.search(r'%s "((?:[^"\\]|\\.)*)"' % role, line)
        if m:
            b = re.search(r" · (-?\d+),(-?\d+) (\d+)×(\d+)", line)
            found.append((m.group(1), tuple(map(int, b.groups())) if b else None))
    return found


def proc_cpu_ticks(pid):
    """utime + stime of process `pid`, in clock ticks (/proc/PID/stat)."""
    with open("/proc/%d/stat" % pid) as f:
        rest = f.read().rsplit(")", 1)[1].split()
    return int(rest[11]) + int(rest[12])


def proc_wakeups(pid):
    """Context switches of every thread of `pid` so far."""
    total = 0
    for t in os.listdir("/proc/%d/task" % pid):
        try:
            with open("/proc/%d/task/%s/status" % (pid, t)) as f:
                for line in f:
                    if line.startswith(("voluntary_ctxt_switches", "nonvoluntary_ctxt_switches")):
                        total += int(line.split()[1])
        except FileNotFoundError:
            pass
    return total


def proc_rss_kb(pid):
    with open("/proc/%d/status" % pid) as f:
        for line in f:
            if line.startswith("VmRSS:"):
                return int(line.split()[1])
    return None


def metric(name, value, unit):
    """A measurement for the orchestrator: `METRIC name=value unit`."""
    print("METRIC %s=%s %s" % (name, value, unit))

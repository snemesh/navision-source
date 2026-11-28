#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A synthetic mouse at the kernel's level: a uinput device with REL_X,
REL_Y and the buttons, reporting at 1 kHz like the user's G502, moved along
a person's paths — circles, flicks, slow drags, clicks — that each come back
where they started, so the pointer stays over what it was put on. Its events
go through libinput with the kernel's stamps, as a real mouse's do, and the
agent's hands (and their halo) take no part: what the live checks measure
of the pointer is the way from the device to the screen
(`docs/FRAME-PACING.md`, 5e; `scripts/check-input-latency --live --uinput`).

It moves the pointer of the session that reads input — on this machine the
user's NovaOS: only for live checks the coordinator runs. Headless NovaOS and
the «Стенд» read no libinput and never see it.

/dev/uinput must be writable: on this machine the seat's ACL gives it to the
user at the console; else `sudo scripts/install-uinput` (one udev rule,
`TAG+="uaccess"`), no root at run time.

The device goes away when the run ends, on SIGTERM, SIGINT or SIGHUP after
letting go of every button; if the process is killed outright the kernel
closes the descriptor, removes the device and releases what was held.

    scripts/uinput_mouse.py SECS [--pattern mix|circle|flick|slow|click] [--rate HZ]
    scripts/uinput_mouse.py --self-test     the paths and the event bytes, no device
    scripts/uinput_mouse.py --create-only   make the device and remove it, no event
"""

import fcntl
import math
import os
import signal
import struct
import sys
import time

# linux/input-event-codes.h
EV_SYN, EV_KEY, EV_REL = 0x00, 0x01, 0x02
SYN_REPORT = 0
REL_X, REL_Y = 0x00, 0x01
BTN_LEFT, BTN_RIGHT, BTN_MIDDLE = 0x110, 0x111, 0x112
INPUT_PROP_POINTER = 0x00
BUS_USB = 0x03


def _ioc(direction, nr, size):
    """linux/ioctl.h's _IOC for uinput's type 'U'."""
    return (direction << 30) | (size << 16) | (ord("U") << 8) | nr


_W = 1
UI_DEV_CREATE = _ioc(0, 1, 0)
UI_DEV_DESTROY = _ioc(0, 2, 0)
# struct uinput_setup: struct input_id (4 × u16), char name[80], u32 ff_effects_max.
SETUP = struct.Struct("HHHH80sI")
UI_DEV_SETUP = _ioc(_W, 3, SETUP.size)
UI_SET_EVBIT = _ioc(_W, 100, 4)
UI_SET_KEYBIT = _ioc(_W, 101, 4)
UI_SET_RELBIT = _ioc(_W, 102, 4)
UI_SET_PROPBIT = _ioc(_W, 110, 4)
# struct input_event on 64-bit: struct timeval (two longs), u16 type, u16 code, s32 value.
# uinput ignores the time: the kernel stamps the event as it comes in.
EVENT = struct.Struct("llHHi")

NAME = b"NovaOS synthetic mouse"
# pid.codes' test vendor and product: no real device has them.
VENDOR, PRODUCT = 0x1209, 0x0001
RATE = 1000

# A click as a person's: held this long, then a rest before the next path.
CLICK_HOLD = 0.08
CLICK_REST = 0.25


def ease(t):
    """Smoothstep: a hand speeds up and slows down."""
    t = min(max(t, 0.0), 1.0)
    return t * t * (3.0 - 2.0 * t)


def circle(radius, period):
    """One turn round a circle through the start, at a steady speed."""
    def at(t):
        a = 2.0 * math.pi * t / period
        return (radius * (math.cos(a) - 1.0), radius * math.sin(a))
    return [("path", period, at)]


def flick(dist, angle, out=0.08, hold=0.15):
    """A quick move out and, after a moment, back."""
    dx, dy = dist * math.cos(angle), dist * math.sin(angle)
    return [("path", out, lambda t: (dx * ease(t / out), dy * ease(t / out))),
            ("rest", hold, None),
            ("path", out, lambda t: (dx * (1.0 - ease(t / out)), dy * (1.0 - ease(t / out))))]


def slow(dist, speed, angle):
    """A slow, steady drag out and back, as when lining something up."""
    secs = dist / speed
    dx, dy = math.cos(angle) * speed, math.sin(angle) * speed
    return [("path", secs, lambda t: (dx * t, dy * t)),
            ("path", secs, lambda t: (dx * (secs - t), dy * (secs - t)))]


def click():
    return [("button", CLICK_HOLD, True), ("button", CLICK_REST, False)]


def rest(secs):
    return [("rest", secs, None)]


# Sized for a window of 640×420 with the pointer in its middle, with room
# for the pointer's acceleration (twice the distance at a flick's speed).
PATTERNS = {
    "circle": lambda: circle(80, 0.8) + rest(0.2),
    "flick": lambda: flick(120, 0.0) + rest(0.3) + flick(120, math.pi) + rest(0.3),
    "slow": lambda: slow(90, 60, math.pi / 6) + rest(0.3),
    "click": lambda: click() + rest(0.3),
}
PATTERNS["mix"] = lambda: (circle(80, 0.8) + rest(0.3) + flick(120, 0.0) + flick(120, math.pi) + rest(0.3)
                          + slow(90, 60, math.pi / 6) + click() + rest(0.3) + circle(60, 0.5) + click())


def reports(pattern, secs, rate=RATE):
    """What the mouse reports, one entry per report tick: (dx, dy, button)
    with whole-pixel deltas (the fractions carried on) and the left button's
    new state or None. Only ticks with something to say are reported, as a
    mouse does; a path's ticks all are."""
    step = 1.0 / rate
    out = []
    total = 0.0
    carry = [0.0, 0.0]
    while total < secs:
        for kind, length, arg in PATTERNS[pattern]():
            ticks = max(1, int(round(length * rate)))
            if kind == "path":
                prev = arg(0.0)
                for k in range(1, ticks + 1):
                    cur = arg(min(k * step, length))
                    want = [cur[0] - prev[0] + carry[0], cur[1] - prev[1] + carry[1]]
                    whole = [int(round(want[0])), int(round(want[1]))]
                    carry = [want[0] - whole[0], want[1] - whole[1]]
                    out.append((whole[0], whole[1], None))
                    prev = cur
            elif kind == "button":
                out.append((0, 0, arg))
                out.extend([None] * (ticks - 1))
            else:
                out.extend([None] * ticks)
            total += ticks * step
            if total >= secs:
                break
    return out[: int(secs * rate)]


def encode(dx, dy, button):
    """The event bytes of one report: the motion, the button, a SYN."""
    events = []
    if dx:
        events.append((EV_REL, REL_X, dx))
    if dy:
        events.append((EV_REL, REL_Y, dy))
    if button is not None:
        events.append((EV_KEY, BTN_LEFT, 1 if button else 0))
    if not events:
        return b""
    events.append((EV_SYN, SYN_REPORT, 0))
    return b"".join(EVENT.pack(0, 0, t, c, v) for t, c, v in events)


class Mouse:
    """The uinput device; `with Mouse() as m:` removes it on the way out,
    every button let go first."""

    def __init__(self, name=NAME):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        self.held = False
        try:
            for bit, value in [(UI_SET_EVBIT, EV_SYN), (UI_SET_EVBIT, EV_KEY), (UI_SET_EVBIT, EV_REL),
                               (UI_SET_KEYBIT, BTN_LEFT), (UI_SET_KEYBIT, BTN_RIGHT), (UI_SET_KEYBIT, BTN_MIDDLE),
                               (UI_SET_RELBIT, REL_X), (UI_SET_RELBIT, REL_Y), (UI_SET_PROPBIT, INPUT_PROP_POINTER)]:
                fcntl.ioctl(self.fd, bit, value)
            fcntl.ioctl(self.fd, UI_DEV_SETUP, SETUP.pack(BUS_USB, VENDOR, PRODUCT, 1, name, 0))
            fcntl.ioctl(self.fd, UI_DEV_CREATE)
        except OSError:
            os.close(self.fd)
            raise

    def send(self, dx, dy, button):
        data = encode(dx, dy, button)
        if data:
            os.write(self.fd, data)
        if button is not None:
            self.held = button

    def close(self):
        if self.fd is None:
            return
        try:
            if self.held:
                self.send(0, 0, False)
            fcntl.ioctl(self.fd, UI_DEV_DESTROY)
        finally:
            os.close(self.fd)
            self.fd = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


# How long a new input device takes to reach the compositor (udev, libinput's
# device added, its settings applied): its first motions would be lost before.
# Seen within 50 ms here; a loaded machine gets four times that.
DEVICE_SETTLE = 0.2


def _stop(signum, _frame):
    raise SystemExit(128 + signum)


def run(secs, pattern="mix", rate=RATE):
    """Move a new synthetic mouse along `pattern` for `secs` seconds at
    `rate` reports a second, on an absolute schedule (a late tick does not
    shift the ones after it). Returns how many reports were sent and the
    worst lateness of a tick, in ms."""
    if os.environ.get("NOVA_SANDBOX"):
        # The kernel's device reaches the desktop on the monitor (libinput
        # on seat0), never a headless sandbox: the user's pointer would move.
        raise SystemExit("the synthetic mouse moves the monitor's pointer, not the sandbox's: leave --uinput out in a sandbox")
    plan = reports(pattern, secs, rate)
    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, _stop)
    with Mouse() as m:
        # libinput and the compositor add the device as it appears.
        time.sleep(DEVICE_SETTLE)
        return pace(plan, rate, m.send)


def pace(plan, rate, send):
    """Send `plan` at `rate` ticks a second on an absolute schedule: how many
    reports went out and how late the latest tick was, in ms."""
    sent, worst = 0, 0.0
    t0 = time.monotonic()
    for k, r in enumerate(plan):
        wait = t0 + k / rate - time.monotonic()
        if wait > 0:
            time.sleep(wait)
        else:
            worst = max(worst, -wait * 1000.0)
        if r is not None:
            send(*r)
            sent += 1
    return sent, worst


def self_test():
    ok = True

    def check(cond, what):
        nonlocal ok
        print(("  ok    " if cond else "  FAIL  ") + what)
        ok &= bool(cond)

    check(EVENT.size == 24, "struct input_event is 24 bytes on 64-bit")
    check(SETUP.size == 92 and UI_DEV_SETUP == 0x405C5503, "UI_DEV_SETUP is _IOW('U', 3, struct uinput_setup)")
    check(UI_SET_EVBIT == 0x40045564 and UI_DEV_CREATE == 0x5501 and UI_DEV_DESTROY == 0x5502, "the other ioctls")
    check(encode(0, 0, None) == b"", "nothing to say, no report")
    b = encode(3, -2, True)
    check(len(b) == 4 * 24 and EVENT.unpack(b[-24:])[2:] == (EV_SYN, SYN_REPORT, 0), "a report ends with SYN_REPORT")
    for name in PATTERNS:
        steps = len(PATTERNS[name]())
        secs = sum(length for _, length, _ in PATTERNS[name]())
        plan = reports(name, secs, RATE)
        moves = [r for r in plan if r]
        x = sum(r[0] for r in moves)
        y = sum(r[1] for r in moves)
        presses = [r[2] for r in moves if r[2] is not None]
        check(abs(x) <= 1 and abs(y) <= 1, "%s comes back where it started (%+d, %+d)" % (name, x, y))
        check(presses.count(True) == presses.count(False), "%s lets go of every press" % name)
        check(len(plan) == int(secs * RATE) or len(plan) == int(secs * RATE) - 1, "%s: %d ticks in %.2f s (%d steps)" % (name, len(plan), secs, steps))
    mix = reports("mix", 10.0)
    check(len(mix) == 10000, "1 kHz: 10 000 ticks in 10 s")
    turn = [r for r in reports("circle", 0.8) if r and (r[0] or r[1])]
    check(len(turn) > 0.5 * 800, "a circle is a stream: %d motion reports in its 800 ticks" % len(turn))
    t0 = time.monotonic()
    sent, worst = pace(reports("circle", 1.0), RATE, lambda *_: None)
    took = time.monotonic() - t0
    check(abs(took - 1.0) < 0.02, "1000 ticks paced in %.3f s, the latest %.2f ms late (load %.1f)" % (took, worst, os.getloadavg()[0]))
    burst = [r for r in mix if r and (r[0] or r[1])]
    check(max(max(abs(r[0]), abs(r[1])) for r in burst) <= 6, "no jump a mouse would not make in a millisecond")
    return ok


def create_only():
    """The device appears among the input devices and goes; nothing moves."""
    with Mouse():
        time.sleep(DEVICE_SETTLE)
        with open("/proc/bus/input/devices") as f:
            seen = NAME.decode() in f.read()
    with open("/proc/bus/input/devices") as f:
        gone = NAME.decode() not in f.read()
    print("  %s  made (%s), removed (%s)" % ("ok  " if seen and gone else "FAIL", seen, gone))
    return seen and gone


def main():
    args = sys.argv[1:]
    if args == ["--self-test"]:
        sys.exit(0 if self_test() else 1)
    if args == ["--create-only"]:
        sys.exit(0 if create_only() else 1)
    pattern, rate = "mix", RATE
    if "--pattern" in args:
        i = args.index("--pattern")
        pattern = args[i + 1]
        del args[i:i + 2]
    if "--rate" in args:
        i = args.index("--rate")
        rate = int(args[i + 1])
        del args[i:i + 2]
    if len(args) != 1 or pattern not in PATTERNS:
        raise SystemExit(__doc__)
    sent, worst = run(float(args[0]), pattern, rate)
    print("sent %d reports, latest tick %.2f ms late" % (sent, worst))


if __name__ == "__main__":
    main()

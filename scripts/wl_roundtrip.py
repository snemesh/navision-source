# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""How long the compositor's main loop takes to answer a client: a
`wl_display.sync` sent, its `wl_callback.done` read, again and again
(`scripts/check-gpu-wait`). nova-comp answers a sync from its event loop
(calloop), so a round trip is as long as whatever holds that loop when it
comes: a frame's GPU wait, a CPU copy, anything blocking on the main
thread. Input and every other client wait behind the same loop.

Pure Python on the Wayland wire format, no library: a client of its own,
two requests and three events (wl_display.sync, wl_callback.done,
wl_display.delete_id, wl_display.error).

    rtts = sample(socket_path, count=2000, every=0.005)  # [(sent_ns, rtt_ms)]
    summary(rtts)                                      # p50/p99/max, ms

Not a busy loop: it sleeps `every` between two round trips (its pace,
not a wait for anything) and blocks on the socket while one is out —
for good, if the compositor never answers: the caller's own limit (a
check's alarm) ends that.
"""

import os
import select
import socket
import struct
import time

DISPLAY = 1
SYNC = 0          # wl_display.sync(new_id wl_callback)
ERROR = 0         # wl_display.error event
DELETE_ID = 1     # wl_display.delete_id event
DONE = 0          # wl_callback.done event

def _send_sync(sock, new_id):
    sock.sendall(struct.pack("=III", DISPLAY, (12 << 16) | SYNC, new_id))


def _events(buf):
    """(object, opcode, body) of each whole message in `buf`, and the rest."""
    out = []
    while len(buf) >= 8:
        obj, word = struct.unpack_from("=II", buf)
        size = word >> 16
        if size < 8 or len(buf) < size:
            break
        out.append((obj, word & 0xFFFF, buf[8:size]))
        buf = buf[size:]
    return out, buf


def connect(path):
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.connect(path)
    return sock


def roundtrip(sock, new_id, state):
    """One sync: (sent, its round trip in ms). Raises on a protocol error
    or a closed socket; blocks while the compositor does not answer."""
    sent = time.monotonic_ns()
    _send_sync(sock, new_id)
    while True:
        select.select([sock], [], [])
        data = sock.recv(4096)
        if not data:
            raise ConnectionError("the compositor closed the socket")
        events, state["buf"] = _events(state["buf"] + data)
        for obj, op, body in events:
            if obj == DISPLAY and op == ERROR:
                raise RuntimeError("wl_display.error %r" % body[:64])
            if obj == new_id and op == DONE:
                return sent, (time.monotonic_ns() - sent) / 1e6


def sample(path, count, every=0.005):
    """`count` round trips, `every` seconds apart: [(sent_ns, rtt_ms)] on
    CLOCK_MONOTONIC."""
    sock = connect(path)
    state = {"buf": b""}
    out = []
    # New ids from 2 up; the server deletes each callback once done.
    new_id = 2
    try:
        for _ in range(count):
            out.append(roundtrip(sock, new_id, state))
            new_id += 1
            time.sleep(every)
    finally:
        sock.close()
    return out


def summary(rtts):
    """p50, p99 and the worst round trip in ms, how many over one 60 Hz
    period (16.7 ms): None with no samples."""
    if not rtts:
        return None
    ms = sorted(r for _, r in rtts)
    at = lambda q: ms[min(len(ms) - 1, int(len(ms) * q))]  # noqa: E731
    return {
        "samples": len(ms),
        "p50_ms": round(at(0.5), 3),
        "p99_ms": round(at(0.99), 3),
        "max_ms": round(ms[-1], 3),
        "over_16ms": sum(1 for v in ms if v > 16.7),
    }


if __name__ == "__main__":
    import json
    import sys

    runtime = os.environ.get("XDG_RUNTIME_DIR", "")
    name = os.environ.get("WAYLAND_DISPLAY", "")
    target = sys.argv[1] if len(sys.argv) > 1 else os.path.join(runtime, name)
    print(json.dumps(summary(sample(target, int(sys.argv[2]) if len(sys.argv) > 2 else 1000))))

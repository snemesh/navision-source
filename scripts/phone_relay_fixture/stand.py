# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What every relay scenario needs: verdicts, the owner's side of the door, and
one real nova-phoned in the shared bwrap cage with its /proc entry.

Only this check's own processes and fixtures are touched; the relay is found by
the inode of its executable among bwrap's descendants and killed by its PID.
"""
import json
import os
from pathlib import Path
import queue
import select
import socket
import subprocess
import sys
import threading
import time

sys.path.insert(1, str(Path(__file__).resolve().parent.parent / "phone_authority_fixture"))
import cage  # noqa: E402

HERE = Path(__file__).resolve().parent
# Every wait is on a local socket or process that answers at once; the limit
# turns a hang into a failure under a loaded build, and the relay is killed.
STEP = 30
# «At once» means well under a second: the relay closes a refused connection
# in microseconds; a second leaves room for a loaded machine.
AT_ONCE = 1.0
RECORD = 9

failures = []


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f" — {detail}" if detail and not ok else ""), flush=True)
    if not ok:
        failures.append(name)


def closed_after(sock, wait=STEP):
    """(closed, seconds): EOF or reset within `wait`; a timeout is not a close."""
    sock.settimeout(wait)
    started = time.monotonic()
    try:
        ok = sock.recv(1) == b""
    except (ConnectionResetError, BrokenPipeError):
        ok = True
    except (socket.timeout, BlockingIOError):
        ok = False
    return ok, time.monotonic() - started


def closed(sock, wait=STEP):
    return closed_after(sock, wait)[0]


def read_all(sock):
    chunks = []
    while chunk := sock.recv(65536):
        chunks.append(chunk)
    return b"".join(chunks)


class Owner:
    """The owner's side of the door. Records may arrive split or merged; the
    descriptors that came with them are counted apart and paired in order."""

    def __init__(self, door, reads=True):
        self.door = door
        self.got = queue.Queue()
        self.errors = []
        self.buffer, self.fds = b"", []
        if reads:
            threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        while True:
            try:
                data, fds, flags, _ = socket.recv_fds(self.door, 16, 8)
            except OSError:
                return
            if not data:
                return
            if flags & socket.MSG_CTRUNC:
                self.errors.append("descriptors truncated")
            self.buffer += data
            self.fds += fds
            while len(self.buffer) >= RECORD:
                record, self.buffer = self.buffer[:RECORD], self.buffer[RECORD:]
                if record[:1] != b"C" or not self.fds:
                    self.errors.append(f"bad record {record!r} with {len(self.fds)} descriptors")
                    return
                end = socket.socket(fileno=self.fds.pop(0))
                end.settimeout(STEP)
                self.got.put((int.from_bytes(record[1:], "big"), end))

    def next(self, wait=STEP):
        return self.got.get(timeout=wait)

    def admit(self, conn_id, attach=None):
        record = b"A" + conn_id.to_bytes(8, "big")
        if attach is None:
            self.door.sendall(record)
        else:
            socket.send_fds(self.door, [record], [attach])


def descendants(pid):
    found, todo = [], [pid]
    while todo:
        current = todo.pop()
        for task in Path(f"/proc/{current}/task").glob("*"):
            try:
                children = (task / "children").read_text().split()
            except OSError:
                continue
            for child in map(int, children):
                found.append(child)
                todo.append(child)
    return found


def readline(stream, deadline):
    line = b""
    while not line.endswith(b"\n"):
        left = deadline - time.monotonic()
        if left <= 0 or not select.select([stream], [], [], left)[0]:
            raise AssertionError("relay cage did not report in time")
        part = os.read(stream.fileno(), 1)
        if not part:
            raise AssertionError("relay cage closed its output: " + line.decode(errors="replace"))
        line += part
    return line.decode()


class Relay:
    """One real relay in the cage, started through the probe."""

    def __init__(self, binary, fixture, limits, door_sndbuf=None, reads=True):
        self.binary = binary
        listener = socket.socket(); listener.bind(("127.0.0.1", 0)); listener.listen(16)
        owner_door, relay_door = socket.socketpair()
        if door_sndbuf:
            relay_door.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, door_sndbuf)
        self.port = listener.getsockname()[1]
        link = lambda fd: os.readlink(f"/proc/self/fd/{fd}")
        self.declared = {listener.fileno(): link(listener.fileno()), relay_door.fileno(): link(relay_door.fileno())}
        self.config = fixture.config(listener, relay_door, owner_door, link, limits)
        binds = {binary: "/nova-phoned", str(HERE / "probe.py"): "/probe.py",
                 str(cage.AUTHORITY / "probe.py"): "/authority_probe.py"}
        args = cage.bwrap(binds) + ["/usr/bin/python3", "-I", "/probe.py", json.dumps(self.config)]
        self.process = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                        pass_fds=(listener.fileno(), relay_door.fileno()), preexec_fn=cage.child_limits)
        listener.close(); relay_door.close()
        self.owner_door = owner_door
        self.owner = Owner(owner_door, reads)
        deadline = time.monotonic() + STEP
        self.probe = json.loads(readline(self.process.stdout, deadline))
        self.ready = readline(self.process.stdout, deadline).strip()
        self.pid = self.find_pid()

    def find_pid(self):
        target = os.stat(self.binary)
        for pid in descendants(self.process.pid):
            try:
                exe = os.stat(f"/proc/{pid}/exe")
            except OSError:
                continue
            if (exe.st_dev, exe.st_ino) == (target.st_dev, target.st_ino):
                return pid
        return None

    def client(self):
        sock = socket.create_connection(("127.0.0.1", self.port), timeout=STEP)
        sock.settimeout(STEP)
        return sock

    def tasks(self):
        return len(os.listdir(f"/proc/{self.pid}/task"))

    def fds(self):
        links = {}
        for entry in Path(f"/proc/{self.pid}/fd").iterdir():
            try:
                links[int(entry.name)] = os.readlink(entry)
            except FileNotFoundError:
                pass
        return links

    def settles_at(self, tasks, fds):
        """Threads and descriptors come back to these counts (bounded wait)."""
        deadline = time.monotonic() + STEP
        while time.monotonic() < deadline:
            if self.tasks() == tasks and len(self.fds()) == fds:
                return True
            time.sleep(0.05)  # Test-side sampling of /proc, not the relay's.
        return False

    def finish(self, wait=STEP):
        """Exit code and stderr once it ends on its own; killed if it does not."""
        try:
            code = self.process.wait(timeout=wait)
        except subprocess.TimeoutExpired:
            self.kill()
            return None, b""
        return code, self.process.stderr.read()

    def kill(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        self.owner_door.close()

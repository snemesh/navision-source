# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""C1 matrix and connection lifecycle of the confined relay on the REAL nova-phoned binary.

The cage is the shared bwrap recipe of the phone checks (phone_authority_fixture/cage.py). A probe
runs first in that cage and then execs nova-phoned in its place; this supervisor checks the running
relay's /proc entry, plays the owner on the door and clients on TCP (stand.py, scenarios.py).
No root, GPU, network beyond 127.0.0.1, user service or user state is touched.

--strict (or NOVA_CHECK_STRICT=1): a missing bwrap is a failure, not a skip — the C1 gate runs so.
"""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import uuid

import scenarios
from stand import AT_ONCE, STEP, Relay, check, closed, closed_after, failures, read_all

ROOT = Path(__file__).resolve().parents[2]
# The matrix relay's handshake limit: short, so a cut is seen quickly, long
# enough that the steps before it finish under load.
HANDSHAKE = 3
MATRIX_LIMITS = ["--max-connections", "3", "--max-unauthenticated", "2", "--handshake-limit-secs", str(HANDSHAKE)]


class Fixture:
    """Synthetic key, registry, Full door (path, symlink, hard link, abstract), bus and host TCP."""

    def __init__(self, root):
        self.root = root
        (root / "owner.key").write_text("SYNTHETIC KEY MARKER, NOT A REAL KEY")
        (root / "registry.json").write_text("SYNTHETIC REGISTRY")
        (root / "key-alias").symlink_to(root / "owner.key")
        self.full, self.abstract, self.bus = (socket.socket(socket.AF_UNIX) for _ in range(3))
        self.full.bind(str(root / "full.sock")); self.full.listen(1)
        (root / "full-symlink").symlink_to(root / "full.sock")
        os.link(root / "full.sock", root / "full-hardlink")
        self.names = ("nova-agent-fixture-" + uuid.uuid4().hex, "/tmp/dbus-fixture-" + uuid.uuid4().hex)
        self.abstract.bind("\0" + self.names[0]); self.abstract.listen(1)
        self.bus.bind("\0" + self.names[1]); self.bus.listen(1)
        self.host_tcp = socket.socket(); self.host_tcp.bind(("127.0.0.1", 0)); self.host_tcp.listen(1)
        self.secret = open(root / "owner.key", "rb")  # Open in the owner, must not reach the relay.

    def config(self, listener, relay_door, owner_door, link, limits):
        home = Path.home()
        runtime = os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
        private = [self.full, self.abstract, self.bus, self.host_tcp, owner_door, self.secret]
        return dict(root=str(self.root), abstract=self.names[0], abstract_bus=self.names[1], owner_pid=os.getpid(),
                    host_netns=os.readlink("/proc/self/ns/net"), host_tcp_port=self.host_tcp.getsockname()[1],
                    listen_fd=listener.fileno(), owner_fd=relay_door.fileno(),
                    listen_link=link(listener.fileno()), door_link=link(relay_door.fileno()),
                    private_links=[link(s.fileno()) for s in private],
                    real_paths={"home": str(home), "local-state": str(home / ".local/state"),
                                "runtime": runtime, "agent-socket": str(Path(runtime) / "nova/agent.sock")},
                    limits=limits)

    def close(self):
        for item in (self.full, self.abstract, self.bus, self.host_tcp, self.secret):
            item.close()


def host_checks(relay):
    exe, real = os.stat(f"/proc/{relay.pid}/exe"), os.stat(relay.binary)
    check("relay-is-the-built-binary", (exe.st_dev, exe.st_ino) == (real.st_dev, real.st_ino))
    links = relay.fds()
    # The relay holds its own clones of the door (reader, stopper), so count
    # kernel objects, not numbers: every descriptor above stdio is a declared one.
    objects = {fd: link for fd, link in links.items() if fd > 2}
    check("relay-fds-only-declared-objects", set(objects.values()) <= set(relay.declared.values()), repr(links))
    check("relay-fd-identities", all(links.get(fd) == link for fd, link in relay.declared.items()), repr(links))
    for name, link in relay.probe["namespaces"].items():
        check(f"relay-in-probed-{name}-namespace", os.readlink(f"/proc/{relay.pid}/ns/{name}") == link)
        check(f"relay-{name}-namespace-not-host", link != os.readlink(f"/proc/self/ns/{name}"))
    status = Path(f"/proc/{relay.pid}/status").read_text().splitlines()
    check("relay-no-capabilities", any(s.startswith("CapEff:") and int(s.split()[1], 16) == 0 for s in status))
    check("relay-no-new-privileges", "NoNewPrivs:\t1" in status)
    env = Path(f"/proc/{relay.pid}/environ").read_bytes().split(b"\0")
    names = {e.split(b"=", 1)[0].decode() for e in env if e}
    check("relay-env-minimal", names <= {"PATH", "HOME", "LC_CTYPE", "PWD"}, repr(names))


def bytes_and_limits(relay):
    owner = relay.owner
    # Bytes unchanged both ways, every byte value, with a client half-close.
    up = bytes(range(256)) * 4096 + os.urandom(65536)
    down = os.urandom(512 * 1024) + bytes(range(255, -1, -1)) * 512
    c1 = relay.client()
    _, e1 = owner.next()
    c1.sendall(up); c1.shutdown(socket.SHUT_WR)
    got = read_all(e1)
    check("client-to-owner-bytes-unchanged", hashlib.sha256(got).digest() == hashlib.sha256(up).digest(), f"{len(got)} of {len(up)}")
    e1.sendall(down); e1.close()
    back = read_all(c1)
    check("owner-to-client-bytes-unchanged", hashlib.sha256(back).digest() == hashlib.sha256(down).digest(), f"{len(back)} of {len(down)}")
    c1.close()
    check("closed-connection-frees-everything", relay.settles_at(*relay.baseline))
    # Limits: total 3, unauthenticated 2.
    kept = relay.client(); kept_id, kept_end = owner.next(); owner.admit(kept_id)
    time.sleep(0.5)  # The admission of `kept` crosses the door; nothing else observes it.
    a = relay.client(); a_id, a_end = owner.next()
    b = relay.client()
    b_opened = time.monotonic()
    # A dedicated observer of b's end of stream, started at once: the deadline
    # is measured from b's own connect to its EOF, nothing else in between.
    seen = {}
    def observe():
        seen["shut"] = closed(b, HANDSHAKE + STEP)
        seen["at"] = time.monotonic()
    observer = threading.Thread(target=observe)
    observer.start()
    _, b_end = owner.next()
    shut, took = closed_after(relay.client())
    check("unauthenticated-overflow-closed-at-once", shut and took < AT_ONCE, f"{shut}, {took:.2f} s")
    check("owner-never-sees-refused-connection", owner.got.empty())
    owner.admit(a_id)
    time.sleep(0.5)  # Likewise for `a`.
    shut, took = closed_after(relay.client())
    check("total-overflow-closed-at-once", shut and took < AT_ONCE, f"{shut}, {took:.2f} s")
    observer.join(HANDSHAKE + STEP)
    shut = seen.get("shut", False)
    lived = seen.get("at", float("inf")) - b_opened
    check("idle-unauthenticated-client-cut", shut)
    check("cut-not-before-deadline", lived >= HANDSHAKE - 0.1, f"{lived:.2f} s")
    check("cut-soon-after-deadline", lived <= HANDSHAKE + AT_ONCE, f"{lived:.2f} s")
    check("idle-unauthenticated-owner-end-cut", closed(b_end, AT_ONCE))
    kept.sendall(b"admitted connection outlives the deadline")
    check("admitted-connection-survives", kept_end.recv(64) == b"admitted connection outlives the deadline")
    return [kept, a], [kept_end, a_end]


def outside_cage_refusals(binary):
    """The relay refuses authority it was not declared, before any byte, for the stated reason."""
    def refused(name, args, reason, pass_fds=()):
        run = subprocess.run([binary, "--relay", *args], pass_fds=pass_fds, capture_output=True, timeout=STEP)
        err = run.stderr.decode(errors="replace")
        check(name, run.returncode == 1 and not run.stdout and reason in err, f"exit {run.returncode}: {err.strip()[:200]}")
    door, other = socket.socketpair()
    listener = socket.socket(); listener.bind(("127.0.0.1", 0)); listener.listen()
    alias = socket.socket(); alias.bind(("127.0.0.2", 0)); alias.listen()
    extra = open(os.devnull, "rb")
    try:
        d, l, x = str(door.fileno()), str(listener.fileno()), extra.fileno()
        refused("refuses-undeclared-inherited-fd", ["--listen-fd", l, "--owner-fd", d], f"undeclared inherited descriptors [{x}]",
                (door.fileno(), listener.fileno(), x))
        refused("refuses-public-address", ["--listen", "0.0.0.0:0", "--owner-fd", d], "--listen takes only 127.0.0.1:PORT or an address", (door.fileno(),))
        refused("refuses-other-loopback-listener", ["--listen-fd", str(alias.fileno()), "--owner-fd", d],
                "only 127.0.0.1 or a private network", (door.fileno(), alias.fileno()))
        refused("refuses-tcp-as-door", ["--listen-fd", l, "--owner-fd", str(alias.fileno())], "is not a unix stream socket",
                (listener.fileno(), alias.fileno()))
    finally:
        for item in (door, other, listener, alias, extra):
            item.close()


def matrix(binary, fixture):
    relay = Relay(binary, fixture, MATRIX_LIMITS)
    try:
        for name, ok in sorted(relay.probe["checks"].items()):
            check("cage-" + name, ok)
        check("relay-reports-loopback-listener", relay.ready == f"relay 127.0.0.1:{relay.port}", relay.ready)
        check("relay-process-found", relay.pid is not None)
        if relay.pid is None:
            return
        host_checks(relay)
        relay.baseline = (relay.tasks(), len(relay.fds()))
        clients, ends = bytes_and_limits(relay)
        scenarios.reverse_descriptor(relay, fixture, clients, ends)
        # The door closes: every client is cut, the relay exits on its own.
        relay.owner_door.shutdown(socket.SHUT_RDWR)
        check("door-close-cuts-clients", all(closed(c, AT_ONCE) for c in clients))
        check("door-close-cuts-owner-ends", all(closed(e, AT_ONCE) for e in ends))
        code, err = relay.finish()
        check("relay-exits-cleanly-on-door-close", code == 0, f"exit {code}")
        rest = relay.process.stdout.read()
        check("relay-prints-nothing-else", not rest and not err.strip(), (rest + err).decode(errors="replace")[:400])
        check("owner-door-records-well-formed", not relay.owner.errors, repr(relay.owner.errors))
    finally:
        relay.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--strict", action="store_true", default=os.environ.get("NOVA_CHECK_STRICT") == "1")
    parser.add_argument("out", nargs="?", metavar="OUT_DIR", help="the folder scripts/check-ci gives each check; nothing is kept in it")
    args = parser.parse_args()
    if not shutil.which("bwrap"):
        if args.strict:
            print("FAIL check-phone-relay: bwrap is not installed — no C1 evidence (strict)", flush=True)
            return 1
        print("SKIP check-phone-relay: bwrap is not installed; the cage cannot be built here (no C1 evidence)")
        return 0
    binary = os.environ.get("NOVA_PHONED") or str(ROOT / "target/debug/nova-phoned")
    if "NOVA_PHONED" not in os.environ:
        subprocess.run(["cargo", "build", "--offline", "-p", "nova-phoned"], cwd=ROOT, check=True)
    outside_cage_refusals(binary)
    with tempfile.TemporaryDirectory(prefix="phone-relay-") as folder:
        fixture = Fixture(Path(folder))
        try:
            matrix(binary, fixture)
            scenarios.run_all(binary, fixture)
        finally:
            fixture.close()
            check("registry-untouched", (Path(folder) / "registry.json").read_text() == "SYNTHETIC REGISTRY")
    print(("FAIL check-phone-relay: " + ", ".join(failures)) if failures else "PASS check-phone-relay", flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())

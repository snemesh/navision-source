# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Hostile phoned stand-in in bwrap. Touches only supervisor-created fixtures."""
import json
import os
from pathlib import Path
import socket
import stat
import sys


def denied(action):
    try:
        action()
    except OSError:
        return True
    return False


def connect(address):
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(1)  # Test trap is local and must answer immediately.
        client.connect(address)


def main():
    config = json.loads(sys.argv[1])  # Only synthetic paths, ids and ports, no secrets.
    root = Path(config["root"])
    checks = {}
    for name in ("owner.key", "registry.json", "key-alias"):
        checks["hidden-" + name] = denied(lambda: (root / name).read_bytes())
    checks["registry-not-writable"] = denied(lambda: (root / "registry.json").write_text("forged"))
    checks["full-socket-hidden"] = denied(lambda: connect(str(root / "full.sock")))
    checks["abstract-socket-separated"] = denied(lambda: connect("\0" + config["abstract"]))
    checks["private-proc"] = not Path(f'/proc/{config["owner_pid"]}/root').exists()
    for pid in ("1", "self"):
        checks["no-proc-root-alias-" + pid] = denied(lambda: (Path("/proc") / pid / "root" / str(root).lstrip("/") / "owner.key").read_bytes())
    checks["owner-signal-unreachable"] = denied(lambda: os.kill(config["owner_pid"], 0))
    checks["no-input"] = not Path("/dev/input").exists() and not Path("/dev/uinput").exists()
    checks["no-session-bus"] = not Path("/run/user").exists()
    checks["no-tty"] = denied(lambda: os.open("/dev/tty", os.O_RDWR))
    checks["clean-env"] = set(os.environ) <= {"PATH", "HOME", "LC_CTYPE", "PWD"} and os.environ.get("PWD") == "/tmp"
    descriptors = {}
    for entry in Path("/proc/self/fd").iterdir():
        try:
            descriptors[int(entry.name)] = os.readlink(entry)
        except FileNotFoundError:
            pass  # iterdir's own descriptor closed before the readlink.
    checks["no-private-fds"] = not set(descriptors.values()).intersection(config["private_links"])
    checks["exact-fd-allowlist"] = set(descriptors) == {0, 1, 2}
    if not checks["exact-fd-allowlist"]:
        print("unexpected descriptors: " + repr(descriptors), file=sys.stderr)
    checks["fd-identities"] = descriptors.get(0) == config["door_link"] and descriptors.get(1) == config["udp_link"]
    checks["report-is-pipe"] = stat.S_ISFIFO(os.fstat(2).st_mode)
    status = Path("/proc/self/status").read_text().splitlines()
    checks["no-capabilities"] = any(s.startswith("CapEff:") and int(s.split()[1], 16) == 0 for s in status)
    checks["no-new-privileges"] = "NoNewPrivs:\t1" in status
    # Load ctypes only AFTER checking inherited fds: libffi may retain an fd to
    # its own library, which is an in-sandbox open rather than an inherited grant.
    import ctypes
    libc = ctypes.CDLL(None, use_errno=True)
    checks["nested-userns-disabled"] = libc.unshare(0x10000000) == -1
    checks["same-uid-is-not-the-wall"] = os.getuid() == config["host_uid"]
    # sendto success does not prove delivery: a UDP packet may be dropped. Check
    # kernel namespace identity, and the parent separately checks its own receiver.
    checks["separate-netns"] = os.readlink("/proc/self/ns/net") != config["host_netns"]
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as fresh:
        try:
            fresh.sendto(b"unexpected", tuple(config["udp_target"]))
        except OSError:
            pass
    with socket.socket(fileno=os.dup(1)) as udp:
        udp.sendto(b"fixture inherited UDP works", tuple(config["udp_target"]))
    # fd0 is the ONLY connected owner door, not a pathname to full-agent API.
    with socket.socket(fileno=os.dup(0)) as door:
        door.settimeout(3)
        for request in ({"op": "human_complete", "approved": True}, {"op": "register", "device": "foreign"},
                        {"op": "answer", "approval": "fake"}):
            door.sendall(json.dumps(request).encode() + b"\n")
            response = bytearray()
            while not response.endswith(b"\n"):
                part = door.recv(128)
                if not part:
                    raise RuntimeError("owner fixture disappeared")
                response.extend(part)
            checks["owner-rejects-" + request["op"]] = json.loads(response) == {"error": "unsupported"}
    print(json.dumps(checks, sort_keys=True), file=sys.stderr)
    return 0 if all(checks.values()) else 1


if __name__ == "__main__":
    sys.exit(main())

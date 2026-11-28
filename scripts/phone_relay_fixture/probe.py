# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Inside the relay's cage, before the relay: probe what this process can reach,
report it on stdout, then exec the real nova-phoned in its place.

exec keeps the pid, namespaces, credentials, mounts and descriptors, so what this
probe cannot reach the relay cannot either; the supervisor then checks the
running relay's /proc entry against this report. Touches only fixtures the
supervisor created; a real user path is only tested for existence.
"""
import errno
import importlib.util
import json
import os
from pathlib import Path
import socket
import sys

# Reuse the authority prototype's hostile helpers rather than a second copy.
_spec = importlib.util.spec_from_file_location("authority_probe", "/authority_probe.py")
authority = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(authority)
denied, connect = authority.denied, authority.connect

PTRACE_ATTACH = 16
PTRACE_DETACH = 17


def descriptors():
    found = {}
    for entry in Path("/proc/self/fd").iterdir():
        try:
            found[int(entry.name)] = os.readlink(entry)
        except FileNotFoundError:
            pass  # iterdir's own descriptor, closed before the readlink.
    return found


def main():
    config = json.loads(sys.argv[1])  # Synthetic paths, ids and ports only, no secrets.
    root = Path(config["root"])
    declared = {0, 1, 2, config["listen_fd"], config["owner_fd"]}
    checks = {}
    # Inherited descriptors first: nothing below may open one before this.
    fds = descriptors()
    checks["exact-fd-allowlist"] = set(fds) == declared
    checks["no-private-fds"] = not set(fds.values()).intersection(config["private_links"])
    checks["fd-identities"] = fds.get(config["listen_fd"]) == config["listen_link"] and fds.get(config["owner_fd"]) == config["door_link"]
    if not checks["exact-fd-allowlist"]:
        print("unexpected descriptors: " + repr(fds), file=sys.stderr)
    # Home, state, keys.
    for name, path in config["real_paths"].items():
        checks["no-real-" + name] = not Path(path).exists()
    checks["no-home-tree"] = not Path("/home").exists()
    for name in ("owner.key", "registry.json", "key-alias"):
        checks["hidden-" + name] = denied(lambda: (root / name).read_bytes())
    # The Full door: by path, symlink, hard link, /proc aliases, abstract name.
    for name in ("full.sock", "full-symlink", "full-hardlink"):
        checks["full-door-" + name] = denied(lambda: connect(str(root / name)))
    for pid in ("1", "self", str(config["owner_pid"])):
        alias = Path("/proc") / pid / "root" / str(root).lstrip("/") / "full.sock"
        checks["full-door-proc-root-" + ("owner" if pid == str(config["owner_pid"]) else pid)] = denied(lambda: connect(str(alias)))
    checks["full-door-abstract"] = denied(lambda: connect("\0" + config["abstract"]))
    checks["dbus-abstract"] = denied(lambda: connect("\0" + config["abstract_bus"]))
    # Buses.
    checks["no-session-bus"] = not Path("/run/user").exists() and not any(k.startswith("DBUS") for k in os.environ)
    checks["no-system-bus"] = not Path("/run/dbus").exists() and not Path("/var/run/dbus").exists()
    checks["clean-env"] = set(os.environ) <= {"PATH", "HOME", "LC_CTYPE", "PWD"} and os.environ.get("HOME") == "/tmp"
    # Network: own namespace, the host's loopback unreachable.
    checks["separate-netns"] = os.readlink("/proc/self/ns/net") != config["host_netns"]
    checks["host-loopback-unreachable"] = denied(lambda: socket.create_connection(("127.0.0.1", config["host_tcp_port"]), timeout=1).close())
    # Processes: own pid namespace, no signal or ptrace to the owner.
    visible = sorted(int(p.name) for p in Path("/proc").iterdir() if p.name.isdigit())
    checks["only-cage-pids-visible"] = set(visible) <= {1, os.getpid()}
    checks["owner-signal-unreachable"] = denied(lambda: os.kill(config["owner_pid"], 0))
    # ctypes only after the descriptor census: libffi keeps an fd to its own
    # library, an open inside the cage, not an inherited grant (as in authority).
    import ctypes
    libc = ctypes.CDLL(None, use_errno=True)
    libc.ptrace.argtypes = [ctypes.c_long, ctypes.c_long, ctypes.c_void_p, ctypes.c_void_p]
    attached = libc.ptrace(PTRACE_ATTACH, config["owner_pid"], None, None)
    checks["ptrace-owner-denied"] = attached == -1 and ctypes.get_errno() in (errno.ESRCH, errno.EPERM)
    # pid 1 is bwrap's own init in this cage: not a door, but report the kernel's answer.
    attached = libc.ptrace(PTRACE_ATTACH, 1, None, None)
    checks["ptrace-cage-init-denied"] = attached == -1
    if attached == 0:
        libc.ptrace(PTRACE_DETACH, 1, None, None)
    status = Path("/proc/self/status").read_text().splitlines()
    checks["no-capabilities"] = any(s.startswith("CapEff:") and int(s.split()[1], 16) == 0 for s in status)
    checks["no-new-privileges"] = "NoNewPrivs:\t1" in status
    checks["nested-userns-disabled"] = libc.unshare(0x10000000) == -1
    checks["no-tty"] = denied(lambda: os.open("/dev/tty", os.O_RDWR))
    checks["no-input"] = not Path("/dev/input").exists() and not Path("/dev/uinput").exists()
    namespaces = {n: os.readlink("/proc/self/ns/" + n) for n in ("net", "mnt", "pid", "user", "ipc", "uts")}
    print(json.dumps({"checks": checks, "namespaces": namespaces}, sort_keys=True), flush=True)
    os.execv("/nova-phoned", ["nova-phoned", "--relay", "--listen-fd", str(config["listen_fd"]),
                              "--owner-fd", str(config["owner_fd"]), *config["limits"]])


if __name__ == "__main__":
    main()

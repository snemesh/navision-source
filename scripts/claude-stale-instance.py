#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Release a Claude Desktop profile left on a previous Wayland connection."""
import os
from pathlib import Path
import signal
import socket
import sys


def stale_pid(profile, display, executable, proc=Path('/proc')):
    try:
        host, number = (profile / 'SingletonLock').readlink().name.rsplit('-', 1)
        if host != socket.gethostname() or not number.isdecimal():
            return None
        pid = int(number)
        process = proc / str(pid)
        if process.stat().st_uid != os.getuid() or (process / 'exe').resolve() != executable.resolve():
            return None
        argv = (process / 'cmdline').read_bytes().split(b'\0')
        if any(arg.startswith(b'--type=') for arg in argv):
            return None
        process_stat = (process / 'stat').read_text().rsplit(')', 1)[1].split()
        stopped = process_stat[0] == 'T'
        custom = next((os.fsdecode(arg.split(b'=', 1)[1]) for arg in argv if arg.startswith(b'--user-data-dir=')), None)
        default = Path(os.environ.get('XDG_CONFIG_HOME', Path.home() / '.config')) / 'Claude'
        if custom is not None and Path(custom).resolve() != profile.resolve():
            return None
        if custom is None and not stopped and default.resolve() != profile.resolve():
            return None
        # A local profile lock plus the executable identifies its stopped main
        # process even when Electron has overwritten argv/environment storage.
        if stopped:
            return pid
        env = dict(item.split(b'=', 1) for item in (process / 'environ').read_bytes().split(b'\0') if b'=' in item)
        name = os.fsdecode(env.get(b'WAYLAND_DISPLAY', b''))
        runtime = os.fsdecode(env.get(b'XDG_RUNTIME_DIR', b''))
        old_display = Path(name) if name.startswith('/') else Path(runtime) / name
        if not name or not runtime or old_display != display:
            return None
        boot = next(int(line.split()[1]) for line in (proc / 'stat').read_text().splitlines() if line.startswith('btime '))
        # /proc/PID/stat's command name can itself contain spaces or ')'.
        start_ticks = int(process_stat[19])
        started = boot + start_ticks / os.sysconf('SC_CLK_TCK')
        # A live Electron Wayland connection cannot survive replacement of its
        # compositor socket. Leave recent processes and other displays alone.
        return pid if started + 2 < display.stat().st_mtime else None
    except (OSError, ValueError, StopIteration):
        return None


def main():
    profile, display, executable = map(Path, sys.argv[1:])
    pid = stale_pid(profile, display, executable)
    if pid is None:
        return 0
    print('nova-claude: reopening a stopped or disconnected profile', file=sys.stderr)
    # pidfd prevents signalling an unrelated process if the original exits
    # between checking the profile and delivering SIGTERM.
    try:
        fd = os.pidfd_open(pid)
    except ProcessLookupError:
        return 0
    try:
        if stale_pid(profile, display, executable) != pid:
            return 0
        signal.pidfd_send_signal(fd, signal.SIGTERM)
        # SIGTERM remains pending on a job-control-stopped process. Resume its
        # private group so Electron and its children can finish shutting down.
        try:
            if os.getpgid(pid) == pid:
                os.killpg(pid, signal.SIGCONT)
            else:
                signal.pidfd_send_signal(fd, signal.SIGCONT)
        except ProcessLookupError:
            pass
        import select
        if not select.select([fd], [], [], 8)[0]:
            print('nova-claude: previous window is still closing; try again shortly', file=sys.stderr)
            return 1
    finally:
        os.close(fd)
    return 0


if __name__ == '__main__':
    sys.exit(main())

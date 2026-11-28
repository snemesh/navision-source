# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Synthetic Prompt process. No UI, keys, real person or real enrollment."""
import json
import os
import signal
import sys

request = json.loads(sys.stdin.buffer.readline(1025))
mode = sys.argv[1]
frame = json.dumps(request | {"decision": "allow", "origin": "fixture"}).encode()
if mode == "zero-no-frame":
    sys.exit(0)
if mode == "cancel":
    frame = json.dumps(request | {"decision": "deny", "origin": "fixture"}).encode()
elif mode == "foreign":
    frame = json.dumps(request | {"decision": "allow", "origin": "fixture", "ceremony": "old"}).encode()
elif mode == "oversize":
    frame = b"x" * 1025
elif mode == "extra-frame":
    frame += b"\n" + frame
elif mode == "hold" or mode == "fork-hold":
    if mode == "fork-hold" and os.fork() != 0:
        sys.exit(0)
    signal.pause()  # Supervisor must terminate this exact synthetic process group.
os.write(1, frame)
if mode == "die-after-frame":
    os.kill(os.getpid(), signal.SIGKILL)
if mode == "fail-after-frame":
    sys.exit(1)

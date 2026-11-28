# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Test-only private Prompt port. This module CANNOT authorize production.

The fixture supervisor owns the child, pidfd, completion channel and pending.
There is no exported completion endpoint. The fake prompt is not a human.
"""
from dataclasses import asdict, dataclass
import hashlib
import json
import os
from pathlib import Path
import selectors
import signal
import socket
import subprocess
import sys
import time

from ceremony import Ceremony, MAX_COMPLETION, Pending


@dataclass(frozen=True)
class Transcript:
    computer: str = "fixture-computer"
    device: str = "fixture-device"
    epoch: str = "fixture-epoch"
    revision: int = 1
    nonce: str = "fixture-nonce"
    peer_binding: str = "fixture-peer"
    keys: tuple = (("auth", "fixture-public-a"), ("decision", "fixture-public-b"))
    grants: tuple = (("fixture-project", "read"),)

    def digest(self):
        # THIS IS NOT THE PRODUCTION CODEC. Only a deterministic synthetic
        # transcript for testing whether mutation is bound to completion.
        data = json.dumps(asdict(self), sort_keys=True, separators=(",", ":")).encode()
        return hashlib.sha256(b"nova-phone-fixture-only-transcript\0" + data).hexdigest()


class Supervisor:
    def __init__(self, transcript, ceremony="fixture-ceremony"):
        self.transcript = transcript
        self.pending = Pending(ceremony, transcript.digest(), transcript.computer, transcript.device,
                               transcript.epoch, transcript.revision, 120)
        self.model = Ceremony(self.pending)
        self.pid = None
        self.pidfd_closed = False
        self.channel_closed = False

    def run(self, mode, *, current=None, cancelled=False, wait=2):
        """Run one fake Prompt, consume once, close descriptors and reap its group.

        `wait` bounds a synthetic child, not time given to an actual human.
        Production has no implementation/factory here, including for Udev.
        """
        if self.model.consumed:
            return False
        parent, endpoint = socket.socketpair()
        child = None
        pidfd = None
        frame = bytearray()
        child_exit = -1
        valid = False
        try:
            child = subprocess.Popen([sys.executable, "-I", str(Path(__file__).with_name("fake_prompt.py")), mode],
                                     stdin=endpoint, stdout=endpoint, stderr=subprocess.DEVNULL,
                                     close_fds=True, start_new_session=True)
            self.pid = child.pid
            # Kernel lifetime handle, retained through completion. Never accept
            # a caller's numeric pid or look it up later as an identity.
            pidfd = os.pidfd_open(child.pid)
            endpoint.close()
            request = {"ceremony": self.pending.ceremony, "transcript": self.pending.transcript}
            parent.sendall(json.dumps(request).encode() + b"\n")
            parent.shutdown(socket.SHUT_WR)
            deadline = time.monotonic() + wait
            with selectors.DefaultSelector() as selector:
                selector.register(parent, selectors.EVENT_READ)
                eof = False
                while len(frame) <= MAX_COMPLETION and not cancelled:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0 or not selector.select(remaining):
                        break
                    part = parent.recv(MAX_COMPLETION + 1 - len(frame))
                    if not part:
                        eof = True
                        break
                    frame.extend(part)
                if eof and len(frame) <= MAX_COMPLETION:
                    # Observe exit without reaping: retain the PID until group
                    # cleanup, so it cannot be recycled for an unrelated job.
                    with selectors.DefaultSelector() as exited:
                        exited.register(pidfd, selectors.EVENT_READ)
                        if exited.select(max(0, deadline - time.monotonic())):
                            status = os.waitid(os.P_PIDFD, pidfd, os.WEXITED | os.WNOWAIT)
                            child_exit = status.si_status if status.si_code == os.CLD_EXITED else -1
                            valid = child_exit == 0
        except BaseException:
            self.model.consumed = True
            raise
        finally:
            endpoint.close()
            parent.close()
            self.channel_closed = True
            if child is not None:
                # Also kill a grandchild retaining the completion fd after the
                # direct child exited. This contains our fixed fixture process
                # group, not an arbitrary descendant escaping with setsid().
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                child.wait()
            if pidfd is not None:
                os.close(pidfd)
                self.pidfd_closed = True
        now = 1 if valid and not cancelled else 120
        return self.model.complete(frame, child_exit=child_exit, now=now,
                                   current=current or self.pending, origin="fixture", backend="fixture")

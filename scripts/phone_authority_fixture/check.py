# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Run rootless kernel confinement and fixture-only human adapter negatives.

No production registry, account, approval, compositor or service is used.
Failure to establish namespaces is a FAILURE, never an isolation PASS/skip.
"""
from dataclasses import replace
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch
import uuid

from cage import bwrap, child_limits
from ceremony import Ceremony, Pending
from prompt import Supervisor, Transcript


HERE = Path(__file__).resolve().parent
STEP = 30  # Local hostile probe must terminate; kill it on timeout, not an actual user job.


def pending():
    return Pending("synthetic-ceremony", "synthetic-snapshot", "computer", "device", "epoch", 1, 120)


def completion(p):
    return json.dumps({"ceremony": p.ceremony, "transcript": p.transcript, "decision": "allow", "origin": "fixture"}).encode()


class CompletionTests(unittest.TestCase):
    def apply(self, model, frame=None, **overrides):
        args = dict(child_exit=0, now=1, current=pending(), origin="fixture", backend="fixture")
        args.update(overrides)
        return model.complete(completion(pending()) if frame is None else frame, **args)

    def test_fixture_success_once_and_no_production_enrollment(self):
        model = Ceremony(pending())
        self.assertTrue(self.apply(model))
        self.assertFalse(self.apply(model))
        self.assertEqual(model.enrollments, [pending()])
        for origin in ("fixture", "human", "network"):
            production = Ceremony(pending(), fixture_store=False)
            self.assertFalse(self.apply(production, origin=origin, backend="udev"))
            self.assertEqual(production.enrollments, [])

    def test_exit_zero_alone_eof_cancel_kill_expiry_and_malformed(self):
        for frame in (b"", b"null", b"true", b"{}", b"{", b"\xff", b"x" * 1025,
                      b'{"ceremony":"a","ceremony":"b"}'):
            with self.subTest(frame=frame[:30]):
                self.assertFalse(self.apply(Ceremony(pending()), frame=frame))
        for change in ({"child_exit": 1}, {"child_exit": -9}, {"now": 120}, {"now": 121},
                       {"origin": "network"}, {"origin": "human"}):
            self.assertFalse(self.apply(Ceremony(pending()), **change))

    def test_each_bound_field_change_refuses_completion(self):
        for key in ("ceremony", "transcript", "computer", "device", "epoch", "grant_revision", "deadline"):
            value = getattr(pending(), key)
            modified = replace(pending(), **{key: value + 1 if isinstance(value, (float, int)) else value + "-foreign"})
            with self.subTest(key=key):
                self.assertFalse(self.apply(Ceremony(pending()), current=modified))

    def test_foreign_window_replay_extra_fields_and_reject_are_terminal(self):
        for change in ({"ceremony": "old-window"}, {"transcript": "changed-keys-or-grants"},
                       {"decision": "deny"}, {"origin": "human"}, {"extra": True}):
            frame = json.loads(completion(pending())) | change
            model = Ceremony(pending())
            self.assertFalse(self.apply(model, frame=json.dumps(frame).encode()))
            self.assertFalse(self.apply(model), "a refused ceremony cannot be revived")
            self.assertEqual(model.enrollments, [])

    def test_headless_remote_and_test_override_cannot_attest_human(self):
        for backend in ("headless", "winit", "remote", "udev", "NOVA_ASK_PERSON=1"):
            self.assertFalse(self.apply(Ceremony(pending()), backend=backend))

    def test_network_cannot_answer_or_enroll(self):
        model = Ceremony(pending())
        for op in ("human_complete", "pair_confirm", "register", "answer", "full"):
            self.assertEqual(model.network({"op": op, "approved": True}), {"error": "unsupported"})
        self.assertFalse(model.consumed)
        self.assertEqual(model.enrollments, [])



class SupervisorTests(unittest.TestCase):
    def test_spawn_and_pidfd_errors_are_terminal_and_cleanup(self):
        for name in ("prompt.subprocess.Popen", "prompt.os.pidfd_open"):
            supervisor = Supervisor(Transcript())
            with patch(name, side_effect=OSError("injected fixture launch failure")):
                with self.assertRaises(OSError):
                    supervisor.run("allow")
            self.assertTrue(supervisor.model.consumed)
            self.assertTrue(supervisor.channel_closed)
            self.assertFalse(supervisor.run("allow"))
            if supervisor.pid is not None:
                with self.assertRaises(ProcessLookupError):
                    os.kill(supervisor.pid, 0)

    def test_private_prompt_success_and_one_use(self):
        supervisor = Supervisor(Transcript())
        self.assertTrue(supervisor.run("allow"))
        self.assertTrue(supervisor.channel_closed and supervisor.pidfd_closed)
        self.assertFalse(supervisor.run("allow"))
        self.assertEqual(len(supervisor.model.enrollments), 1)

    def test_no_frame_death_extra_bytes_cancel_and_fd_retaining_fork(self):
        modes = ("zero-no-frame", "cancel", "foreign", "oversize", "extra-frame", "fail-after-frame",
                 "die-after-frame", "hold", "fork-hold")
        for mode in modes:
            with self.subTest(mode=mode):
                supervisor = Supervisor(Transcript())
                self.assertFalse(supervisor.run(mode, wait=0.2 if "hold" in mode else STEP))
                self.assertTrue(supervisor.model.consumed)
                self.assertEqual(supervisor.model.enrollments, [])
                self.assertTrue(supervisor.channel_closed and supervisor.pidfd_closed)
                with self.assertRaises(ProcessLookupError):
                    os.kill(supervisor.pid, 0)

    def test_cancel_and_stale_snapshot_block_enrollment(self):
        supervisor = Supervisor(Transcript())
        self.assertFalse(supervisor.run("allow", cancelled=True))
        supervisor = Supervisor(Transcript())
        self.assertFalse(supervisor.run("allow", current=replace(supervisor.pending, epoch="new")))
        supervisor = Supervisor(Transcript())
        changed = replace(Transcript(), grants=(("foreign", "answer"),))
        self.assertFalse(supervisor.run("allow", current=replace(supervisor.pending, transcript=changed.digest())))

    def test_every_transcript_key_and_scope_changes_digest(self):
        transcript = Transcript()
        for change in ({"computer": "foreign"}, {"device": "foreign"}, {"epoch": "new"}, {"revision": 2},
                       {"nonce": "new"}, {"peer_binding": "foreign"}, {"keys": (("auth", "foreign"),)},
                       {"grants": (("foreign-project", "answer"),)}):
            self.assertNotEqual(transcript.digest(), replace(transcript, **change).digest())


class ConfinementTests(unittest.TestCase):
    def test_hostile_same_uid_bridge_only_has_explicit_descriptors(self):
        with tempfile.TemporaryDirectory(prefix="phone-authority-") as folder:
            root = Path(folder)
            (root / "owner.key").write_text("SYNTHETIC KEY MARKER, NOT A REAL KEY")
            (root / "registry.json").write_text("SYNTHETIC REGISTRY")
            (root / "key-alias").symlink_to(root / "owner.key")
            full = socket.socket(socket.AF_UNIX)
            abstract = socket.socket(socket.AF_UNIX)
            udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            inherited_udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            owner, bridge = socket.socketpair()
            human, prompt = socket.socketpair()
            owner.settimeout(STEP)
            udp.settimeout(STEP)
            failures = []

            def serve():
                try:
                    with owner.makefile("rwb", buffering=0) as stream:
                        for _ in range(3):
                            line = stream.readline(1025)
                            request = json.loads(line)
                            stream.write(json.dumps(Ceremony(pending()).network(request)).encode() + b"\n")
                except Exception as error:
                    failures.append(repr(error))

            try:
                full.bind(str(root / "full.sock")); full.listen(1)
                abstract_name = "nova-phone-fixture-" + uuid.uuid4().hex
                abstract.bind("\0" + abstract_name); abstract.listen(1)
                udp.bind(("127.0.0.1", 0))
                inherited_udp.bind(("127.0.0.1", 0))
                private = [human, prompt, full, abstract, owner]
                config = dict(root=str(root), abstract=abstract_name, owner_pid=os.getpid(), udp_target=udp.getsockname(),
                              host_uid=os.getuid(), host_netns=os.readlink("/proc/self/ns/net"),
                              door_link=os.readlink(f"/proc/self/fd/{bridge.fileno()}"),
                              udp_link=os.readlink(f"/proc/self/fd/{inherited_udp.fileno()}"),
                              private_links=[os.readlink(f"/proc/self/fd/{s.fileno()}") for s in private])
                args = bwrap({str(HERE / "probe.py"): "/probe.py"}) + [
                        "/usr/bin/python3", "-I", "/probe.py", json.dumps(config)]
                # fd0: narrow owner channel; fd1: already-open host UDP capability;
                # fd2: report pipe. Everything else is closed BEFORE bwrap starts.
                result = subprocess.Popen(args, stdin=bridge, stdout=inherited_udp, stderr=subprocess.PIPE,
                                          close_fds=True, preexec_fn=child_limits)
                bridge.close()
                worker = threading.Thread(target=serve, daemon=True)
                worker.start()
                try:
                    _, report = result.communicate(timeout=STEP)
                except subprocess.TimeoutExpired:
                    result.kill(); result.communicate()
                    raise AssertionError("hostile probe timed out and was killed") from None
                self.assertEqual(result.returncode, 0, report.decode(errors="replace"))
                checks = json.loads(report)
                self.assertTrue(all(checks.values()), checks)
                self.assertEqual(udp.recv(128), b"fixture inherited UDP works")
                udp.setblocking(False)
                with self.assertRaises(BlockingIOError):
                    udp.recv(128)
                worker.join(timeout=STEP)
                self.assertFalse(worker.is_alive())
                self.assertFalse(failures, failures)
                self.assertEqual((root / "registry.json").read_text(), "SYNTHETIC REGISTRY")
                print("kernel checks:", json.dumps(checks, sort_keys=True), flush=True)
            finally:
                for item in (full, abstract, udp, inherited_udp, owner, bridge, human, prompt):
                    item.close()


if __name__ == "__main__":
    # scripts/check-ci gives each check its OUT_DIR: a path, which unittest would take for a test's name (#1897).
    # Nothing is kept there. A test's name has no slash, so one test can still be named.
    unittest.main(argv=[sys.argv[0], *(a for a in sys.argv[1:] if os.sep not in a)], verbosity=2)

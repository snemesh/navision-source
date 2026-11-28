# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What `scripts/nova-agentd` hands systemd for the service, with stub
`systemctl` and `systemd-run` in PATH: `python3 -m unittest scripts/tests/test_nova_agentd.py`.

The service listens at `$XDG_RUNTIME_DIR/nova/agent.sock`, where the session
looks for it. The user's systemd hands its units whatever its environment
holds, and that environment is anyone's to change (`dbus-update-activation-environment`
on the session bus reaches it): a test's temporary XDG_RUNTIME_DIR there put the
restarted service on a socket nobody looked at (#2141). The unit names its own."""

import os
import shutil
import subprocess
import tempfile
import unittest

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "nova-agentd")


class Unit(unittest.TestCase):
    def setUp(self):
        self.top = tempfile.mkdtemp(prefix="nova-agentd-test.", dir=os.environ.get("CLAUDE_CODE_TMPDIR") or None)
        self.bin = os.path.join(self.top, "bin")
        self.args = os.path.join(self.top, "args")
        os.makedirs(self.bin)
        # The service is not running; systemd-run writes down its arguments.
        self.stub("systemctl", 'case "$*" in *is-active*) exit 3 ;; esac; exit 0')
        self.stub("systemd-run", f'printf "%s\\n" "$@" > "{self.args}"')
        self.service = self.stub("nova-agentd-bin", "exit 0")

    def tearDown(self):
        shutil.rmtree(self.top)

    def stub(self, name, body):
        path = os.path.join(self.bin, name)
        with open(path, "w") as f:
            f.write("#!/bin/sh\n" + body + "\n")
        os.chmod(path, 0o755)
        return path

    def start(self, runtime):
        env = {
            "PATH": self.bin + os.pathsep + "/usr/bin:/bin",
            "HOME": self.top,
            "NOVA_AGENTD": self.service,
            "XDG_RUNTIME_DIR": runtime,
        }
        run = subprocess.run(["sh", SCRIPT, "start"], env=env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr)
        with open(self.args) as f:
            return f.read().splitlines()

    def test_the_unit_names_the_sessions_runtime_folder(self):
        session = "/run/user/%d" % os.getuid()
        if not os.path.isdir(session):
            self.skipTest("no runtime folder of this user's login (%s)" % session)
        for caller in (session, os.path.join(self.top, "run")):
            args = self.start(caller)
            runtime = [a for a in args if a.startswith("--setenv=XDG_RUNTIME_DIR=")]
            self.assertEqual(runtime, ["--setenv=XDG_RUNTIME_DIR=" + session], "caller's %s: %s" % (caller, args))
            self.assertEqual(args[-1], self.service, "the service binary comes last")


if __name__ == "__main__":
    unittest.main()

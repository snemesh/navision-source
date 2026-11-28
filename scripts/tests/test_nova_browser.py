# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What `scripts/nova-browser` hands Chrome, with a stub Chrome in PATH:
`python3 -m unittest scripts/tests/test_nova_browser.py`.

The user's Chrome keeps its secrets in the user's login keyring; the agent's
(«Стол агента», NOVA_AGENT_DESK=1) never touches that keyring, or a locked one
holds its page behind «Отоприте связку ключей» (#1532)."""

import os
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "nova-browser")


class Flags(unittest.TestCase):
    def setUp(self):
        self.top = tempfile.mkdtemp(prefix="nova-browser-test.", dir=os.environ.get("CLAUDE_CODE_TMPDIR") or None)
        self.bin = os.path.join(self.top, "bin")
        self.config = os.path.join(self.top, "config")
        self.args = os.path.join(self.top, "args")
        os.makedirs(self.bin)
        # The stub Chrome writes its arguments one per line; the stub
        # dbus-update-activation-environment keeps the test off the session bus.
        self.stub("google-chrome-stable", f'printf "%s\\n" "$@" > "{self.args}"')
        self.stub("dbus-update-activation-environment", "exit 0")

    def tearDown(self):
        shutil.rmtree(self.top)

    def stub(self, name, body):
        path = os.path.join(self.bin, name)
        with open(path, "w") as f:
            f.write("#!/bin/sh\n" + body + "\n")
        os.chmod(path, 0o755)

    def run_browser(self, agent):
        env = {
            "PATH": self.bin + os.pathsep + os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": self.top,
            "XDG_CONFIG_HOME": self.config,
            "XDG_RUNTIME_DIR": self.top,
            "WAYLAND_DISPLAY": "wayland-test",
            "NOVA_TEST_SETTINGS": os.path.join(self.top, "no-settings.json"),
        }
        if agent:
            env["NOVA_AGENT_DESK"] = "1"
        run = subprocess.run(["sh", SCRIPT, "https://example.test/"], env=env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr)
        with open(self.args) as f:
            return f.read().splitlines()

    def test_user_keeps_the_login_keyring(self):
        args = self.run_browser(agent=False)
        self.assertIn("--password-store=gnome-libsecret", args)
        self.assertFalse([a for a in args if a.startswith("--user-data-dir")], args)
        self.assertIn("https://example.test/", args)

    def test_agent_desk_never_asks_the_keyring(self):
        args = self.run_browser(agent=True)
        stores = [a for a in args if a.startswith("--password-store")]
        self.assertEqual(stores, ["--password-store=basic"], args)
        profile = os.path.join(self.config, "google-chrome-agent")
        self.assertIn("--user-data-dir=" + profile, args)
        self.assertIn("https://example.test/", args)
        # Its secrets are under the built-in key: only the user opens the folder.
        self.assertEqual(stat.S_IMODE(os.stat(profile).st_mode), 0o700)


if __name__ == "__main__":
    unittest.main()

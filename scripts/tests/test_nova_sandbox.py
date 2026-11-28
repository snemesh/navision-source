# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of `scripts/nova-sandbox`'s pure parts (names, environment,
renderer from the log), no compositor: `python3 -m unittest
scripts/tests/test_nova_sandbox.py`."""

import importlib.machinery
import importlib.util
import os
import shutil
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
_loader = importlib.machinery.SourceFileLoader("nova_sandbox", os.path.join(HERE, "..", "nova-sandbox"))
_spec = importlib.util.spec_from_loader("nova_sandbox", _loader)
sb = importlib.util.module_from_spec(_spec)
_loader.exec_module(sb)


class NameTest(unittest.TestCase):
    def test_short_plain_names_pass(self):
        self.assertEqual(sb.check_name("frame-3b"), "frame-3b")

    def test_names_that_break_a_socket_path_or_a_unit_are_refused(self):
        for bad in ("", "-x", "a b", "a/b", "x" * 25, "дом"):
            with self.assertRaises(SystemExit):
                sb.check_name(bad)


class EnvTest(unittest.TestCase):
    def test_nothing_of_the_users_desktop_is_left(self):
        base = {"WAYLAND_DISPLAY": "wayland-nova", "NOVA_COMP_SOCKET": "/run/user/1000/nova/comp.sock", "DISPLAY": ":0",
                "XAUTHORITY": "/run/user/1000/nova/xauth/X0", "XDG_RUNTIME_DIR": "/run/user/1000", "PATH": "/usr/bin"}
        env = sb.sandbox_env("t1", "/b/release", base=base)
        self.assertNotIn("NOVA_COMP_SOCKET", env)
        self.assertNotIn("DISPLAY", env)
        self.assertNotIn("XAUTHORITY", env)
        self.assertEqual(env["WAYLAND_DISPLAY"], "wayland-sb-t1")
        self.assertEqual(env["NOVA_WAYLAND_SOCKET"], "wayland-sb-t1")
        self.assertEqual(env["XDG_RUNTIME_DIR"], "/tmp/ns.t1")
        self.assertEqual(env["NOVA_SANDBOX"], "t1")
        self.assertEqual(env["NOVA_CTL"], "/b/release/nova-ctl")
        self.assertEqual(env["PATH"], "/usr/bin")

    def test_homes_are_the_sandboxs_own(self):
        env = sb.sandbox_env("t1", "/b", base={})
        for var in ("XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME", "CLAUDE_CONFIG_DIR", "CODEX_HOME"):
            self.assertTrue(env[var].startswith(os.path.join(sb.STATE, "t1")), env[var])

    def test_the_clis_folders_share_only_the_login(self):
        with tempfile.TemporaryDirectory() as root:
            home, box = os.path.join(root, "home"), os.path.join(root, "box")
            os.makedirs(os.path.join(home, ".claude", "projects"))
            with open(os.path.join(home, ".claude", ".credentials.json"), "w") as f:
                f.write("{}")
            p = {"claude": os.path.join(box, "claude"), "codex": os.path.join(box, "codex")}
            old = os.environ.get("HOME")
            os.environ["HOME"] = home
            try:
                sb.cli_folders(p)
                sb.cli_folders(p)
            finally:
                os.environ["HOME"] = old
            self.assertEqual(os.readlink(os.path.join(p["claude"], ".credentials.json")), os.path.join(home, ".claude", ".credentials.json"))
            self.assertFalse(os.path.lexists(os.path.join(p["claude"], "projects")), "chats stay in the sandbox")
            self.assertEqual(os.listdir(p["codex"]), [], "no login: nothing linked")

    def test_its_own_session_bus_unless_asked_for_the_users(self):
        base = {"DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1000/bus", "AT_SPI_BUS_ADDRESS": "unix:path=/run/user/1000/at-spi/bus_0"}
        env = sb.sandbox_env("t1", "/b", base=base)
        self.assertEqual(env["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/tmp/ns.t1/bus")
        self.assertNotIn("AT_SPI_BUS_ADDRESS", env, "the user's accessibility bus is not the copy's")
        self.assertTrue(sb.paths("t1")["bus"].startswith(sb.paths("t1")["runtime"] + "/"), "its at-spi goes under its own runtime (#679)")
        env = sb.sandbox_env("t1", "/b", base=base, user_bus=True)
        self.assertEqual(env["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/run/user/1000/bus")

    def test_units_of_one_sandbox(self):
        self.assertEqual(sb.unit("t1"), "nova-sandbox-t1")
        self.assertEqual(sb.unit("t1", "agents"), "nova-sandbox-t1-agents")
        self.assertEqual(sb.unit("t1", "bus"), "nova-sandbox-t1-bus")

    def test_standard_folders_are_in_its_home(self):
        with tempfile.TemporaryDirectory() as root:
            p = {"home": os.path.join(root, "home"), "config": os.path.join(root, "home", "config")}
            os.makedirs(p["config"])
            with open(os.path.join(p["config"], "user-dirs.dirs"), "w") as f:
                f.write('XDG_PICTURES_DIR="$HOME/Pictures"\n')
            sb.user_dirs(p)
            with open(os.path.join(p["config"], "user-dirs.dirs")) as f:
                text = f.read()
            self.assertIn('XDG_PICTURES_DIR="%s"' % os.path.join(p["home"], "Pictures"), text)
            self.assertNotIn("$HOME", text, "screenshots never go to the user's own Pictures")
            self.assertEqual(text.count("XDG_"), 8)
            self.assertTrue(os.path.isdir(os.path.join(p["home"], "Documents")))

    def test_git_knows_who_commits_in_the_copy(self):
        with tempfile.TemporaryDirectory() as root:
            p = {"home": root}
            sb.git_identity(p, read={"user.name": "Ann", "user.email": "ann@example.org"}.get)
            with open(os.path.join(root, ".gitconfig")) as f:
                self.assertEqual(f.read(), "[user]\n\tname = Ann\n\temail = ann@example.org\n")
            sb.git_identity(p, read={"user.name": "Bob"}.get)
            with open(os.path.join(root, ".gitconfig")) as f:
                self.assertIn("Ann", f.read(), "the copy's own file stays")
        with tempfile.TemporaryDirectory() as root:
            sb.git_identity({"home": root}, read=lambda k: "")
            with open(os.path.join(root, ".gitconfig")) as f:
                self.assertEqual(f.read(), "[user]\n\tname = NovaOS sandbox\n\temail = sandbox@localhost\n",
                                 "no global identity (the build server): the copy's own, never «Author identity unknown»")

    def test_the_longest_name_fits_a_socket_path(self):
        p = sb.paths("x" * 24)
        sock = os.path.join(p["runtime"], "nova", "comp-%s.sock" % sb.socket_name("x" * 24))
        self.assertLess(len(sock.encode()), 108)


class RendererTest(unittest.TestCase):
    def log(self, text):
        f = tempfile.NamedTemporaryFile("w", suffix=".log", delete=False)
        f.write(text)
        f.close()
        self.addCleanup(os.unlink, f.name)
        return f.name

    def test_gpu_node_is_read(self):
        path = self.log('2026 INFO nova_comp::backend::headless::gpu: headless GPU renderer ready node=/dev/dri/renderD128\n')
        self.assertEqual(sb.renderer(path), "GPU /dev/dri/renderD128")

    def test_coloured_log_is_read(self):
        path = self.log("\x1b[32m INFO\x1b[0m headless GPU renderer ready \x1b[3mnode\x1b[0m\x1b[2m=\x1b[0m/dev/dri/renderD128\n")
        self.assertEqual(sb.renderer(path), "GPU /dev/dri/renderD128")

    def test_software_is_told(self):
        self.assertIn("llvmpipe", sb.renderer(self.log("headless software renderer ready (llvmpipe)\n")))

    def test_no_log(self):
        self.assertEqual(sb.renderer("/nonexistent/log"), "renderer unknown")


class GoneBuildTest(unittest.TestCase):
    """A copy whose worktree was removed runs on without its nova-ctl (#884)."""

    def build(self):
        d = tempfile.mkdtemp()
        self.addCleanup(lambda: os.path.isdir(d) and shutil.rmtree(d))
        ctl = os.path.join(d, "nova-ctl")
        with open(ctl, "w") as f:
            f.write("#!/bin/sh\nexit 0\n")
        os.chmod(ctl, 0o755)
        return d

    def test_a_removed_build_is_gone_and_a_built_one_is_not(self):
        d = self.build()
        self.assertFalse(sb.build_gone({"build": d}))
        shutil.rmtree(d)
        self.assertTrue(sb.build_gone({"build": d}))
        self.assertFalse(sb.build_gone({}), "no record of a build: nothing to say")

    def test_status_names_the_gone_build_and_never_runs_its_nova_ctl(self):
        def never():
            raise AssertionError("asked a copy through a build that is gone")
        state = sb.state_of({"build": "/nonexistent/release"}, True, never, lambda: True)
        self.assertEqual(state, "running, build gone")
        state = sb.state_of({"build": "/nonexistent/release"}, True, never, lambda: False)
        self.assertEqual(state, "running, build gone, no Помощник service")

    def test_status_of_copies_with_their_build(self):
        d = self.build()
        self.assertEqual(sb.state_of({"build": d}, True, lambda: True, lambda: True), "running")
        self.assertEqual(sb.state_of({"build": d}, True, lambda: False, lambda: True), "running, not answering")
        self.assertEqual(sb.state_of({"build": d, "no_agents": True}, True, lambda: True, lambda: False), "running")
        self.assertEqual(sb.state_of({"build": "/nonexistent"}, False, None, None), "stopped")

    def test_ctl_of_a_gone_build_is_no_answer_not_a_crash(self):
        self.assertIsNone(sb.ctl("t1", "/nonexistent/release", "version"))
        self.assertFalse(sb.answers("t1", "/nonexistent/release"))

    def test_run_and_env_refuse_a_gone_build_with_the_way_out(self):
        old = sb.read_info, sb.running
        sb.read_info, sb.running = (lambda n: {"build": "/nonexistent/release"}), (lambda n, part="": True)
        try:
            with self.assertRaises(SystemExit) as e:
                sb.need_running("t1")
        finally:
            sb.read_info, sb.running = old
        self.assertIn("scripts/nova-sandbox stop t1", str(e.exception))


if __name__ == "__main__":
    unittest.main()

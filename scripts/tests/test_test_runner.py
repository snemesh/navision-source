# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Unit tests of the test runner (`scripts/test-runner`) with a made-up test
binary, a shell script in a `deps/` folder:
`python3 -m unittest scripts/tests/test_test_runner.py`."""

import os
import pwd
import shutil
import signal
import subprocess
import tempfile
import time
import unittest

RUNNER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "test-runner")
# What the made-up test does: prints its environment, records its home and
# pid, then ends as its first argument says.
FAKE = """#!/bin/sh
echo "HOME=$HOME"
echo "XDG_CONFIG_HOME=$XDG_CONFIG_HOME"
echo "XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR"
echo "TMPDIR=$TMPDIR"
echo "CEILING=$GIT_CEILING_DIRECTORIES"
echo "BUS=$DBUS_SESSION_BUS_ADDRESS"
echo "SYSTEM_BUS=$DBUS_SYSTEM_BUS_ADDRESS"
echo "WAYLAND=${WAYLAND_DISPLAY-unset}"
echo "DISPLAY=${DISPLAY-unset}"
echo "LIVE=${NOVA_COMP_SOCKET-unset}"
echo "INPUT=${NOVA_FAKE_SSH_HOME-unset}"
echo "CARGO_HOME=$CARGO_HOME"
echo "PATH=$PATH"
echo "$HOME" > "$0.home"
echo $$ > "$0.pid"
cat "$(dirname "$HOME")/test.pid" > "$0.marked" 2>/dev/null
mkdir "$TMPDIR/left-by-the-test" && echo x > "$TMPDIR/left-by-the-test/file"
case "$1" in
  code) exit 7 ;;
  abort) kill -ABRT $$ ;;
  kill) kill -KILL $$ ;;
  wait) exec sleep 60 ;;
esac
"""
# How long a made-up test may take to start and write its pid: it is a
# shell script; on a loaded machine that is still well under this.
START = 30.0


def ended(pid):
    """Whether process `pid` has ended: gone, or a zombie nobody reaped yet.
    Read in one go: a check of /proc/PID first and its stat then raced the
    process going in between (FileNotFoundError on main 6e6d88d1, #1864)."""
    try:
        with open("/proc/%d/stat" % pid) as f:
            stat = f.read()
    except (FileNotFoundError, ProcessLookupError):
        return True
    # The state follows the name in parentheses, which may hold spaces.
    return stat.rsplit(")", 1)[1].split()[0] == "Z"


class Ended(unittest.TestCase):
    def test_a_process_that_went_or_is_a_zombie_has_ended(self):
        gone = subprocess.Popen(["true"])
        gone.wait()
        self.assertTrue(ended(gone.pid), "reaped: no /proc entry at all, no error")
        zombie = subprocess.Popen(["true"])
        deadline = time.monotonic() + START
        while not ended(zombie.pid):
            self.assertLess(time.monotonic(), deadline, "true did not end")
            time.sleep(0.02)
        zombie.wait()
        self.assertFalse(ended(os.getpid()), "this one runs")


class Runner(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        os.mkdir(os.path.join(self.dir, "deps"))
        self.test = self.fake(os.path.join(self.dir, "deps", "unit-0123abcd"))
        self.env = dict(os.environ, HOME="/home/someone", XDG_RUNTIME_DIR="/run/user/1",
                        PATH="/run/user/1/nova/sudo:/home/someone/.local/bin:/usr/local/bin:/usr/bin:/bin", WAYLAND_DISPLAY="wayland-1", DISPLAY=":0",
                        NOVA_COMP_SOCKET="/run/user/1/nova.sock", NOVA_FAKE_SSH_HOME="/x",
                        DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/1/bus")
        self.env.pop("CARGO_HOME", None)
        self.env.pop("NOVA_TEST_REAL_HOME", None)
        # The tests' folders in a top of this test's own, not the machine's /tmp.
        self.top = tempfile.mkdtemp(prefix="tr.", dir="/tmp")
        self.env["NOVA_TEST_RUNNER_TOP"] = self.top
        self.root = os.path.join(self.top, "nt-%d" % os.getuid())

    def tearDown(self):
        shutil.rmtree(self.dir)
        shutil.rmtree(self.top)

    def fake(self, path):
        with open(path, "w") as f:
            f.write(FAKE)
        os.chmod(path, 0o755)
        return path

    def run_fake(self, binary, *args, env=None):
        return subprocess.run([RUNNER, binary, *args], env=env or self.env, capture_output=True, text=True)

    def seen(self, out):
        return dict(line.split("=", 1) for line in out.splitlines() if "=" in line)

    def test_a_test_gets_a_home_runtime_and_bus_of_its_own_and_no_display(self):
        r = self.run_fake(self.test)
        self.assertEqual(r.returncode, 0, r.stderr)
        seen = self.seen(r.stdout)
        home = seen["HOME"]
        world = os.path.dirname(home)
        self.assertEqual(os.path.dirname(world), self.root, "one folder per user")
        self.assertTrue(os.path.basename(world).isdigit(), "named by the runner's pid")
        self.assertEqual(os.path.basename(home), "home")
        self.assertEqual(seen["XDG_RUNTIME_DIR"], os.path.join(world, "run"), "short, for sockets")
        self.assertEqual(seen["TMPDIR"], os.path.join(world, "tmp"), "std::env::temp_dir() is the test's own")
        self.assertEqual(seen["CEILING"], world, "git finds no repository above the test's folder")
        self.assertEqual(seen["XDG_CONFIG_HOME"], os.path.join(home, ".config"))
        self.assertNotEqual(seen["XDG_RUNTIME_DIR"], "/run/user/1")
        self.assertEqual(seen["BUS"], "unix:path=" + os.path.join(seen["XDG_RUNTIME_DIR"], "no-bus"))
        self.assertEqual(seen["SYSTEM_BUS"], seen["BUS"], "the machine's services are not the test's either")
        self.assertEqual((seen["WAYLAND"], seen["DISPLAY"], seen["LIVE"]), ("unset", "unset", "unset"))
        self.assertEqual(seen["INPUT"], "/x", "what a script hands its test stays")
        self.assertEqual(seen["CARGO_HOME"], "/home/someone/.cargo", "cargo is still found")
        self.assertEqual(seen["PATH"], "/usr/local/bin:/usr/bin:/bin:/home/someone/.cargo/bin",
                         "no programs of the user's home (their CLIs) or of the session (nova-sudo)")
        self.assertFalse(os.path.exists(world), "the folder is gone when the test ends, with what the test left in TMPDIR")
        self.assertEqual(os.listdir(self.root), [])

    def test_a_sandbox_home_does_not_keep_the_accounts_cli_directory(self):
        try:
            account = pwd.getpwuid(os.getuid()).pw_dir
        except KeyError:
            self.skipTest("no passwd entry for the current UID")
        if os.path.realpath(account) == "/":
            self.skipTest("account has no distinct home")
        alias = os.path.join(self.dir, "account")
        os.symlink(account, alias)
        cli = os.path.join(account, ".local", "bin")
        alias_cli = os.path.join(alias, ".local", "bin")
        env = dict(self.env, PATH=os.pathsep.join((cli, alias_cli, self.env["PATH"])))
        run = self.run_fake(self.test, env=env)
        self.assertEqual(run.returncode, 0, run.stderr)
        path = self.seen(run.stdout)["PATH"].split(os.pathsep)
        self.assertNotIn(cli, path)
        self.assertNotIn(alias_cli, path)

    def test_the_exit_code_and_a_death_by_signal_pass_through(self):
        self.assertEqual(self.run_fake(self.test, "code").returncode, 7)
        self.assertEqual(self.run_fake(self.test, "abort").returncode, -signal.SIGABRT)
        killed = self.run_fake(self.test, "kill")
        self.assertEqual(killed.returncode, -signal.SIGKILL, killed.stderr)

    def test_a_signal_to_the_runner_goes_on_to_the_test_and_the_folder_goes(self):
        runner = subprocess.Popen([RUNNER, self.test, "wait"], env=self.env, stdout=subprocess.DEVNULL)
        pid_file = self.test + ".pid"
        deadline = time.monotonic() + START
        while not os.path.exists(pid_file) or not open(pid_file).read().strip():
            self.assertLess(time.monotonic(), deadline, "the made-up test did not start")
            time.sleep(0.02)
        test_pid = int(open(pid_file).read())
        runner.send_signal(signal.SIGTERM)
        self.assertEqual(runner.wait(START), -signal.SIGTERM)
        with self.assertRaises(ProcessLookupError, msg="the test is not left running"):
            os.kill(test_pid, 0)
        home = open(self.test + ".home").read().strip()
        self.assertFalse(os.path.exists(home))

    def test_the_tests_pid_is_marked_before_the_test_runs(self):
        # #1864: the runner wrote test.pid after the start, and a SIGKILL in
        # between left a running test that the next sweep took for a leftover.
        r = self.run_fake(self.test)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(open(self.test + ".marked").read().strip(), open(self.test + ".pid").read().strip(),
                         "test.pid names the test from its first instruction on")

    def test_what_a_killed_runner_left_goes_when_the_next_test_starts(self):
        # A runner killed by SIGKILL: its folder stays while its test runs on.
        runner = subprocess.Popen([RUNNER, self.test, "wait"], env=self.env, stdout=subprocess.DEVNULL)
        pid_file = self.test + ".pid"
        deadline = time.monotonic() + START
        while not os.path.exists(pid_file) or not open(pid_file).read().strip():
            self.assertLess(time.monotonic(), deadline, "the made-up test did not start")
            time.sleep(0.02)
        test_pid = int(open(pid_file).read())
        world = os.path.dirname(open(self.test + ".home").read().strip())
        runner.kill()
        runner.wait(START)
        # A leftover of a runner long gone: a pid that is no runner now.
        gone = subprocess.Popen(["true"])
        gone.wait()
        leftover = os.path.join(self.root, str(gone.pid))
        os.makedirs(os.path.join(leftover, "tmp", "nova-agentd-test-1"))
        other = self.fake(os.path.join(self.dir, "deps", "other-0123abcd"))
        try:
            self.assertEqual(self.run_fake(other).returncode, 0)
            self.assertFalse(os.path.exists(leftover), "nobody's folder goes")
            self.assertTrue(os.path.isdir(world), "the folder of a test that still runs stays")
        finally:
            os.kill(test_pid, signal.SIGKILL)
        deadline = time.monotonic() + START
        while not ended(test_pid):
            self.assertLess(time.monotonic(), deadline, "the made-up test did not die")
            time.sleep(0.02)
        self.assertEqual(self.run_fake(other).returncode, 0)
        self.assertFalse(os.path.exists(world), "and goes once it has ended")

    def test_programs_and_live_tests_run_as_they_are(self):
        program = self.fake(os.path.join(self.dir, "nova-comp"))
        self.assertEqual(self.seen(self.run_fake(program).stdout)["HOME"], "/home/someone", "cargo run is not a test")
        live = dict(self.env, NOVA_TEST_REAL_HOME="1")
        self.assertEqual(self.seen(self.run_fake(self.test, env=live).stdout)["HOME"], "/home/someone")

    def test_a_doctest_and_an_example_built_as_a_test_are_tests(self):
        os.mkdir(os.path.join(self.dir, "examples"))
        for path in ("rust_out", "examples/fake_agentd-0123456789abcdef"):
            test = self.fake(os.path.join(self.dir, path))
            self.assertNotEqual(self.seen(self.run_fake(test).stdout)["HOME"], "/home/someone", path)
        example = self.fake(os.path.join(self.dir, "examples", "fake_agentd"))
        self.assertEqual(self.seen(self.run_fake(example).stdout)["HOME"], "/home/someone", "cargo run --example")


if __name__ == "__main__":
    unittest.main()

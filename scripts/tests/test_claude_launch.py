#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
import importlib.util
import os
from pathlib import Path
import socket
import signal
import sys
import subprocess
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('stale', ROOT / 'scripts/claude-stale-instance.py')
stale = importlib.util.module_from_spec(spec)
spec.loader.exec_module(stale)


class StaleProfile(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.profile = self.root / 'Claude-2'
        self.profile.mkdir()
        (self.profile / 'SingletonLock').symlink_to(f'{socket.gethostname()}-1234')
        self.proc = self.root / 'proc'
        self.process = self.proc / '1234'
        self.process.mkdir(parents=True)
        (self.proc / 'stat').write_text('btime 1000\n')
        self.executable = self.root / 'claude-desktop'
        self.executable.touch()
        (self.process / 'exe').symlink_to(self.executable)
        self.display = self.root / 'wayland-nova'
        self.display.touch()
        os.utime(self.display, (1100, 1100))
        self.argv = [b'claude-desktop', os.fsencode(f'--user-data-dir={self.profile}')]
        self.write_argv()
        self.env = f'WAYLAND_DISPLAY={self.display.name}\0XDG_RUNTIME_DIR={self.root}\0'
        (self.process / 'environ').write_text(self.env)
        self.set_started(1020)

    def set_started(self, when):
        ticks = int((when - 1000) * os.sysconf('SC_CLK_TCK'))
        (self.process / 'stat').write_text('1234 (claude desktop) ' + ' '.join(['S'] + ['0'] * 18 + [str(ticks)]))

    def write_argv(self):
        (self.process / 'cmdline').write_bytes(b'\0'.join(self.argv) + b'\0')

    def candidate(self):
        return stale.stale_pid(self.profile, self.display, self.executable, self.proc)

    def test_old_wayland_instance_is_identified(self):
        self.assertEqual(self.candidate(), 1234)

    def test_stopped_instance_in_current_session_is_recovered(self):
        self.set_started(1101)
        stat = self.process / 'stat'
        stat.write_text(stat.read_text().replace(') S ', ') T '))
        (self.process / 'environ').write_bytes(b'')
        self.assertEqual(self.candidate(), 1234)

    def test_current_instance_is_left_alone(self):
        self.set_started(1101)
        self.assertIsNone(self.candidate())

    def test_other_profile_and_cli_are_left_alone(self):
        self.argv = [b'claude-desktop', b'--user-data-dir=/another/profile']
        self.write_argv()
        self.assertIsNone(self.candidate())
        (self.process / 'exe').unlink()
        (self.process / 'exe').symlink_to(self.root / 'claude-code')
        self.assertIsNone(self.candidate())

    def test_renderer_and_other_display_are_left_alone(self):
        self.argv.append(b'--type=renderer')
        self.write_argv()
        self.assertIsNone(self.candidate())
        self.argv.pop()
        self.write_argv()
        (self.process / 'environ').write_text(self.env.replace('wayland-nova', 'wayland-other'))
        self.assertIsNone(self.candidate())

    def test_foreign_hostname_or_missing_process_is_left_alone(self):
        lock = self.profile / 'SingletonLock'
        lock.unlink()
        lock.symlink_to('another-host-1234')
        self.assertIsNone(self.candidate())
        lock.unlink()
        lock.symlink_to(f'{socket.gethostname()}-5678')
        self.assertIsNone(self.candidate())


class StopRecovery(unittest.TestCase):
    def test_stopped_private_group_can_finish_shutdown(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            profile = root / 'Claude-2'
            profile.mkdir()
            display = root / 'wayland-test'
            display.touch()
            child = subprocess.Popen(
                [sys.executable, '-c', 'import os, signal; os.kill(os.getpid(), signal.SIGSTOP)',
                 f'--user-data-dir={profile}'], start_new_session=True)
            try:
                _, status = os.waitpid(child.pid, os.WUNTRACED)
                self.assertTrue(os.WIFSTOPPED(status))
                (profile / 'SingletonLock').symlink_to(f'{socket.gethostname()}-{child.pid}')
                with patch.object(sys, 'argv', ['helper', str(profile), str(display), sys.executable]):
                    self.assertEqual(stale.main(), 0)
                self.assertEqual(child.wait(timeout=3), -signal.SIGTERM)
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()


# The session's D-Bus is never a test's: dbus-update-activation-environment
# there reaches the user's systemd too (the bus runs with
# --systemd-activation), and a temporary XDG_RUNTIME_DIR sent from a test
# moved nova-agentd's socket away from the session on its next restart (#2141).
NO_BUS = 'unix:path=/nonexistent/nova-test-no-bus'


def bus_stub(bindir, record):
    """A dbus-update-activation-environment that writes down what it would
    send: the names asked for, each with its value (`NAME=value` as given)."""
    path = bindir / 'dbus-update-activation-environment'
    path.write_text('#!/bin/sh\n'
                    'for a in "$@"; do case "$a" in *=*) echo "$a" ;; *) eval "echo \\"$a=\\${$a-}\\"" ;; esac; done'
                    f' >> "{record}"\n')
    path.chmod(0o700)


class Launcher(unittest.TestCase):
    def test_workspace_profiles_and_nonfatal_bus_update(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bindir = root / 'bin'
            bindir.mkdir()
            for name, body in [('dbus-update-activation-environment', 'exit 1'),
                               ('claude-desktop', 'printf "%s\\n" "$@" > "$CAPTURE"')]:
                path = bindir / name
                path.write_text('#!/bin/sh\n' + body + '\n')
                path.chmod(0o700)
            for desktop in ['1', '2', 'invalid']:
                capture = root / 'args'
                env = dict(os.environ, PATH=f'{bindir}:/usr/bin:/bin', HOME=str(root), DBUS_SESSION_BUS_ADDRESS=NO_BUS,
                           XDG_CONFIG_HOME=str(root / 'config'), XDG_RUNTIME_DIR=str(root),
                           WAYLAND_DISPLAY='wayland-test', NOVA_WORKSPACE=desktop, CAPTURE=str(capture))
                subprocess.run(['sh', str(ROOT / 'scripts/nova-claude')], env=env, check=True)
                args = capture.read_text().splitlines()
                self.assertIn('--ozone-platform=wayland', args)
                profiles = [a for a in args if a.startswith('--user-data-dir=')]
                self.assertEqual(profiles, [f'--user-data-dir={root}/config/Claude-2'] if desktop == '2' else [])

    def test_the_bus_gets_no_runtime_dir_but_a_copys_own(self):
        """A launch from outside a copy sends the session's bus only the
        display: its XDG_RUNTIME_DIR (a test's temporary one) would become the
        user's services' (#2141). A copy's private bus gets the copy's runtime."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bindir = root / 'bin'
            bindir.mkdir()
            app = bindir / 'claude-desktop'
            app.write_text('#!/bin/sh\n')
            app.chmod(0o700)
            record = root / 'bus'
            bus_stub(bindir, record)
            base = dict(os.environ, PATH=f'{bindir}:/usr/bin:/bin', HOME=str(root), XDG_CONFIG_HOME=str(root / 'config'),
                        XDG_STATE_HOME=str(root / 'state'), XDG_RUNTIME_DIR=str(root), DBUS_SESSION_BUS_ADDRESS=NO_BUS,
                        WAYLAND_DISPLAY='wayland-test', NOVA_WORKSPACE='1')
            base.pop('NOVA_DBUS_RUNTIME', None)
            base.pop('NOVA_DBUS_DISPLAY', None)
            for script in ('nova-claude', 'nova-browser'):
                record.write_text('')
                stub = bindir / ('google-chrome-stable' if script == 'nova-browser' else 'claude-desktop')
                stub.write_text('#!/bin/sh\n')
                stub.chmod(0o700)
                subprocess.run(['sh', str(ROOT / 'scripts' / script)], env=base, check=True, capture_output=True)
                sent = record.read_text().splitlines()
                self.assertIn('WAYLAND_DISPLAY=wayland-test', sent, script)
                self.assertFalse([v for v in sent if v.startswith('XDG_RUNTIME_DIR=')], f'{script} sent {sent}')

                record.write_text('')
                copy = dict(base, NOVA_DBUS_RUNTIME='/tmp/nova-test-bus-x', NOVA_DBUS_DISPLAY='wayland-copy')
                subprocess.run(['sh', str(ROOT / 'scripts' / script)], env=copy, check=True, capture_output=True)
                sent = record.read_text().splitlines()
                self.assertIn('XDG_RUNTIME_DIR=/tmp/nova-test-bus-x', sent, script)
                self.assertIn('WAYLAND_DISPLAY=wayland-copy', sent, script)

    def test_session_list_follows_the_shared_setting(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bindir = root / 'bin'
            bindir.mkdir()
            app = bindir / 'claude-desktop'
            app.write_text('#!/bin/sh\n')
            app.chmod(0o700)
            bus_stub(bindir, root / 'bus')
            config = root / 'config'
            main_list = config / 'Claude/claude-code-sessions/acct/org'
            main_list.mkdir(parents=True)
            (main_list / 'local_main.json').write_text('{}')
            own = config / 'Claude-2/claude-code-sessions/acct2/org2'
            own.parent.mkdir(parents=True)
            kept = own.with_name('org2.before-share-1')
            kept.mkdir()
            (kept / 'keep.txt').write_text('x')
            own.symlink_to(main_list)
            settings = config / 'nova/settings.json'
            settings.parent.mkdir(parents=True)
            env = dict(os.environ, PATH=f'{bindir}:/usr/bin:/bin', HOME=str(root), XDG_CONFIG_HOME=str(config), DBUS_SESSION_BUS_ADDRESS=NO_BUS,
                       XDG_STATE_HOME=str(root / 'state'), XDG_RUNTIME_DIR=str(root),
                       WAYLAND_DISPLAY='wayland-test', NOVA_WORKSPACE='2')
            run = lambda: subprocess.run(['sh', str(ROOT / 'scripts/nova-claude')], env=env, check=True)

            settings.write_text('{"claude_shared_sessions": false}')
            run()
            self.assertTrue(own.is_dir() and not own.is_symlink(), 'Claude cannot save through a linked list')
            self.assertTrue((own / 'keep.txt').exists(), 'the list kept before sharing comes back')
            self.assertFalse((own / 'local_main.json').exists(), 'separate lists are not merged')

            (own / 'local_own.json').write_text('{}')
            settings.write_text('{}')
            run()
            self.assertFalse(own.is_symlink())
            self.assertTrue((own / 'local_main.json').exists(), 'shared by default')
            self.assertTrue((main_list / 'local_own.json').exists(), 'own sessions join the other lists')

if __name__ == '__main__':
    unittest.main()

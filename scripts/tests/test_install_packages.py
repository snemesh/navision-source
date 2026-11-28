# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/install-packages: an update installs the packages a release needs that the machine lacks (#1414).

dpkg-query, apt-cache and apt-get are made up on PATH: what is installed, what apt knows and every apt-get call.
"""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "install-packages"

DPKG = """#!/bin/sh
# dpkg-query -W -f='${Status}' NAME
for n; do :; done
grep -qx "$n" "$FAKE/installed" || exit 1
# Multiarch: one line an architecture, as libgbm1 of amd64 and i386.
printf 'install ok installed\\n'
grep -qx "$n" "$FAKE/multiarch" 2>/dev/null && printf 'install ok installed\\n'
exit 0
"""
APT_CACHE = """#!/bin/sh
grep -qx "$2" "$FAKE/known"
"""
APT_GET = """#!/bin/sh
echo "$*" >>"$FAKE/apt-get"
case "$1" in install) [ -z "${FAKE_APT_FAILS:-}" ] ;; esac
"""


class InstallPackages(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp(prefix="install-packages-"))
        self.addCleanup(shutil.rmtree, self.dir)
        self.release = self.dir / "release"
        (self.release / "scripts").mkdir(parents=True)
        (self.release / "scripts" / "session-packages").write_text("# the session\ndbus-user-session\n\nlibspa-0.2-bluetooth\nbluez\n")
        bin_dir = self.dir / "bin"
        bin_dir.mkdir()
        for name, body in (("dpkg-query", DPKG), ("apt-cache", APT_CACHE), ("apt-get", APT_GET)):
            (bin_dir / name).write_text(body)
            (bin_dir / name).chmod(0o755)
        self.installed(["dbus-user-session", "bluez"])
        (self.dir / "known").write_text("libspa-0.2-bluetooth\nlibfoo1\ndbus-user-session\nbluez\n")
        self.env = {**os.environ, "PATH": f"{bin_dir}:{os.environ['PATH']}", "FAKE": str(self.dir), "NOVA_PACKAGES_TEST": "1"}

    def installed(self, names):
        (self.dir / "installed").write_text("".join(n + "\n" for n in names))

    def run_it(self, *args, **env):
        return subprocess.run([str(SCRIPT), *args, str(self.release)], env={**self.env, **env}, capture_output=True, text=True)

    def apt_calls(self):
        calls = self.dir / "apt-get"
        return calls.read_text().splitlines() if calls.exists() else []

    def test_check_names_what_the_session_list_adds(self):
        out = self.run_it("--check")
        self.assertEqual(out.returncode, 10, out.stderr)
        self.assertEqual(out.stdout.split(), ["libspa-0.2-bluetooth"])
        self.assertEqual(self.apt_calls(), [], "--check changes nothing")

    def test_the_releases_own_packages_count_too(self):
        (self.release / "packages").write_text("libfoo1\n")
        self.assertEqual(self.run_it("--check").stdout.split(), ["libfoo1", "libspa-0.2-bluetooth"])

    def test_a_package_of_two_architectures_is_installed(self):
        self.installed(["dbus-user-session", "bluez", "libspa-0.2-bluetooth"])
        (self.dir / "multiarch").write_text("bluez\n")
        self.assertEqual(self.run_it("--check").returncode, 0)

    def test_nothing_missing_needs_no_apt(self):
        self.installed(["dbus-user-session", "bluez", "libspa-0.2-bluetooth"])
        self.assertEqual(self.run_it("--check").returncode, 0)
        out = self.run_it()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(self.apt_calls(), [], "no apt-get update when all is there")

    def test_installs_only_the_missing(self):
        out = self.run_it()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(self.apt_calls(), ["update -q", "install -y -q --no-install-recommends libspa-0.2-bluetooth"])

    def test_a_failure_is_an_error(self):
        out = self.run_it(FAKE_APT_FAILS="1")
        self.assertNotEqual(out.returncode, 0)
        self.assertIn("apt-get install не удался", out.stderr)

    def test_a_package_apt_does_not_know_is_an_error(self):
        (self.release / "packages").write_text("libgone9\n")
        out = self.run_it()
        self.assertNotEqual(out.returncode, 0)
        self.assertIn("в apt нет: libgone9", out.stderr)
        self.assertIn("install -y -q --no-install-recommends libspa-0.2-bluetooth", self.apt_calls(), "what apt knows still installs")

    @unittest.skipIf(os.getuid() == 0, "root may install")
    def test_installing_needs_root(self):
        out = self.run_it(NOVA_PACKAGES_TEST="")
        self.assertEqual(out.returncode, 2)
        self.assertEqual(self.apt_calls(), [])


class PromoteRunsIt(unittest.TestCase):
    def test_after_install_base_and_before_apply_release_as_root(self):
        promote = (SCRIPT.parent / "promote").read_text()
        install = promote.index('"$as_root" "$installer" "$TREE"')
        check = promote.index('"$BASE/current/scripts/install-packages" --check')
        root = promote.index('"$as_root" "$BASE/current/scripts/install-packages"')
        apply = promote.index('"$(applier)" "$before" "$BASE/current"')
        self.assertLess(install, check)
        self.assertLess(check, root)
        self.assertLess(root, apply, "packages come before the release is applied to what runs")
        self.assertIn("exit 4", promote)


if __name__ == "__main__":
    unittest.main()

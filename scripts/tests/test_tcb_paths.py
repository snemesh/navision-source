# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/check-tcb names a change to what root runs, or to what picks what
root runs, though it is no install-* script (#2528): each path below is in
scripts/tcb-paths with the reason beside it.

    python3 -m unittest scripts/tests/test_tcb_paths.py
"""

import os
import shutil
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Root's helpers outside `scripts/install-*`, and who makes them root's:
ROOT_HELPERS = {
    # install-system and install-gpu run it as root and read its lines into variables.
    "scripts/machine-detect": ("install-system", '"$SRC/scripts/machine-detect"'),
    # refresh-root-services (root) runs the installer each `separate` row names.
    "scripts/apply-table": ("refresh-root-services", 'TABLE="$HERE/apply-table"'),
    # The published install.sh: it unpacks the release and starts its installer through sudo.
    "scripts/get-novaos": ("get-novaos", "$run sh -c '"),
    # Asked by the installers whether a package is installed (#2110).
    "scripts/deb-installed": ("install-packages", "deb-installed"),
    "scripts/refresh-root-services": ("promote", "refresh-root-services"),
}


def git(*args, cwd):
    env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    subprocess.run(("git", "-c", "user.name=t", "-c", "user.email=t@t") + args, cwd=cwd, check=True, capture_output=True, env=env)


class TcbPaths(unittest.TestCase):
    def test_the_reasons_still_hold(self):
        """Each helper is still used as said: a row here that no longer holds is taken out, not kept."""
        for path, (user, how) in ROOT_HELPERS.items():
            with open(os.path.join(SCRIPTS, user)) as f:
                self.assertIn(how, f.read(), "%s no longer reaches %s this way" % (user, path))

    def test_a_change_to_roots_helper_is_named(self):
        tmp = tempfile.mkdtemp(prefix="tcb-paths-")
        try:
            os.makedirs(os.path.join(tmp, "scripts"))
            for name in ("check-tcb", "tcb-paths"):
                shutil.copy(os.path.join(SCRIPTS, name), os.path.join(tmp, "scripts", name))
            others = ["scripts/check-hygiene", "docs/README.md"]
            os.makedirs(os.path.join(tmp, "docs"))

            def write(text):
                for path in list(ROOT_HELPERS) + others:
                    with open(os.path.join(tmp, path), "w") as f:
                        f.write(text)
            git("init", "-q", "-b", "main", cwd=tmp)
            write("a\n")
            git("add", "-A", cwd=tmp)
            git("commit", "-q", "-m", "base", cwd=tmp)
            write("b\n")
            git("add", "-A", cwd=tmp)
            git("commit", "-q", "-m", "change", cwd=tmp)
            out = subprocess.run([os.path.join(tmp, "scripts", "check-tcb"), "HEAD~1..HEAD"], capture_output=True, text=True, check=True).stdout
            named = {line.strip() for line in out.splitlines()[1:]}
            self.assertEqual(sorted(set(ROOT_HELPERS) - named), [], "root runs these, or they pick what root runs:\n" + out)
            self.assertEqual(sorted(named & set(others)), [], "and what is not trusted is not named")
        finally:
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    unittest.main()

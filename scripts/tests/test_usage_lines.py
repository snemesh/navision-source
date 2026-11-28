# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A script that prints its usage from its own header (`sed -n 'A,Bp' "$0"`)
prints the lines meant: the licence header put two lines in front of every
script and each range slid onto the text above its usage (`install-mcp
--bogus` said half a sentence and an empty line). And the installers people
are told to run (`sudo scripts/install-…`) can be run.

    python3 -m unittest scripts/tests/test_usage_lines.py
"""

import glob
import os
import re
import unittest

SCRIPTS = os.path.dirname(os.path.dirname(os.path.realpath(__file__)))
RANGE = re.compile(r"""sed -n '(\d+)(?:,(\d+))?p' "\$0\"""")


def scripts():
    for path in sorted(glob.glob(os.path.join(SCRIPTS, "*"))):
        if os.path.isfile(path):
            try:
                with open(path, encoding="utf-8") as f:
                    yield path, f.read().split("\n")
            except UnicodeDecodeError:
                continue


class Usage(unittest.TestCase):
    def test_a_usage_range_is_the_header_s_own_lines(self):
        seen = 0
        for path, lines in scripts():
            name = os.path.basename(path)
            for m in RANGE.finditer("\n".join(lines)):
                seen += 1
                first, last = int(m.group(1)), int(m.group(2) or m.group(1))
                shown = lines[first - 1:last]
                where = f"{name}: sed -n '{first},{last}p'"
                self.assertEqual(len(shown), last - first + 1, where)
                for line in shown:
                    self.assertTrue(line.startswith("#"), f"{where} leaves the header: {line!r}")
                    self.assertNotRegex(line, r"SPDX-License-Identifier|Copyright \(c\)", f"{where} prints the licence")
                # A range that slid starts in the sentence above the usage or
                # ends on the empty line after its first line.
                self.assertNotEqual(shown[-1].strip(), "#", f"{where} ends on an empty line")
                self.assertIn(name, "\n".join(shown), f"{where} never names the script")
        self.assertGreater(seen, 20, "the scripts that print their header were not found")

    def test_installers_can_be_run(self):
        for path, lines in scripts():
            if os.path.basename(path).startswith("install-") and lines[0].startswith("#!"):
                self.assertTrue(os.access(path, os.X_OK), f"{os.path.basename(path)} is not executable")


if __name__ == "__main__":
    unittest.main()

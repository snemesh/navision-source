# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The CI image draws with the session's fonts: every `fonts-*` package of
`scripts/session-packages` is in `scripts/ci-packages` (#1898: without Inter
and the mono families the headless checks drew in DejaVu, wider, and a
banner cut its words). `python3 -m unittest scripts/tests/test_ci_fonts.py`."""

import os
import unittest

SCRIPTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")


def fonts(name):
    """The `fonts-*` packages a package list names, one per line, # comments."""
    with open(os.path.join(SCRIPTS, name)) as f:
        words = (line.split("#", 1)[0].split() for line in f)
        return {w for line in words for w in line if w.startswith("fonts-")}


class CiFonts(unittest.TestCase):
    def test_the_session_fonts_are_in_the_ci_image(self):
        session = fonts("session-packages")
        self.assertIn("fonts-inter", session, "the list is read")
        self.assertEqual(session - fonts("ci-packages"), set(), "add them to scripts/ci-packages")


if __name__ == "__main__":
    unittest.main()

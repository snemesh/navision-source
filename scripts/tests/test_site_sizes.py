# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The public site writes no download size by hand (#2266, scripts/hygiene.d/site_sizes.py).

    python3 -m unittest scripts/tests/test_site_sizes.py
"""

import importlib.util
import os
import re
import tempfile
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
_spec = importlib.util.spec_from_file_location("site_sizes", os.path.join(ROOT, "scripts", "hygiene.d", "site_sizes.py"))
site_sizes = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(site_sizes)


def findings(html):
    with tempfile.TemporaryDirectory() as root:
        os.makedirs(os.path.join(root, "site"))
        with open(os.path.join(root, "site", "index.html"), "w", encoding="utf-8") as f:
            f.write(html)
        return site_sizes.check(root)


class SiteSizes(unittest.TestCase):
    def test_the_site_as_it_is(self):
        self.assertEqual(site_sizes.check(ROOT), [])

    def test_every_download_of_a_release_has_its_size_asked(self):
        with open(os.path.join(ROOT, "site", "index.html"), encoding="utf-8") as f:
            html = f.read()
        downloads = set(re.findall(r'releases/download/([\w.-]+/[\w.-]+\.(?:tar\.gz|dmg))"', html))
        asked = set(re.findall(r'data-size="([^"]+)"', html))
        self.assertTrue(downloads)
        self.assertEqual(downloads - asked, set())
        self.assertEqual(asked - downloads, set())

    def test_a_size_by_hand_is_found(self):
        for text in ("the archive, 177 MB", "архів, 177 МБ", "archív, 177 MB", "APPLE SILICON · 15 MB",
                     "1.2 GB", "1,5 ГБ", "900 KB", "240MiB"):
            self.assertEqual(len(findings(f"<p>{text}</p>")), 1, text)

    def test_what_is_no_size_passes(self):
        for text in ("UDP ports 60100–60199", "Beta 1", "X86_64", "MBR", "<code>sh install.sh</code>",
                     'MB={en:"MB",uk:"МБ",sk:"MB"}', "m<10?"):
            self.assertEqual(findings(f"<p>{text}</p>"), [], text)

    def test_data_size_names_a_release_and_a_file(self):
        self.assertEqual(findings('<span data-size="latest-main/novaos-x86_64.tar.gz"></span>'), [])
        self.assertEqual(len(findings('<span data-size="novaos-x86_64.tar.gz"></span>')), 1)


if __name__ == "__main__":
    unittest.main()

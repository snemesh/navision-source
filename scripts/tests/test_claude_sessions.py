#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('share', ROOT / 'scripts/claude-share-sessions.py')
share = importlib.util.module_from_spec(spec)
spec.loader.exec_module(share)


class SessionLists(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.config = self.root / 'config'
        self.state = self.root / 'state/claude-sessions.json'
        self.one = self.config / 'Claude/claude-code-sessions/acct/org'
        self.two = self.config / 'Claude-2/claude-code-sessions/acct2/org2'
        self.one.mkdir(parents=True)
        self.two.mkdir(parents=True)

    def put(self, folder, name, body, when):
        path = folder / f'local_{name}.json'
        path.write_text(json.dumps(body))
        os.utime(path, (when, when))
        return path

    def body(self, folder, name):
        return json.loads((folder / f'local_{name}.json').read_text())

    def launch(self):
        with patch.object(sys, 'argv', ['share', str(self.config), str(self.state)]):
            self.assertEqual(share.main(), 0)

    def test_every_list_gets_the_newest_record(self):
        self.put(self.one, 'a', {'title': 'old'}, 1000)
        self.put(self.two, 'a', {'title': 'new'}, 2000)
        self.put(self.two, 'b', {'title': 'only two'}, 1500)
        (self.one / 'scheduled-tasks.json').write_text('mine')
        self.launch()
        for folder in (self.one, self.two):
            self.assertEqual(self.body(folder, 'a'), {'title': 'new'})
            self.assertEqual(self.body(folder, 'b'), {'title': 'only two'})
        self.assertEqual((self.one / 'local_a.json').stat().st_mtime, 2000, 'the copy keeps its age')
        self.assertEqual(oct((self.one / 'local_b.json').stat().st_mode & 0o777), '0o600')
        self.assertEqual((self.one / 'scheduled-tasks.json').read_text(), 'mine', 'other files stay per profile')
        self.assertFalse((self.two / 'scheduled-tasks.json').exists())
        self.assertEqual(sorted(p.name for p in self.one.iterdir()),
                         ['local_a.json', 'local_b.json', 'scheduled-tasks.json'], 'no temporary files left')

    def test_a_record_dropped_in_one_list_is_dropped_everywhere(self):
        self.put(self.one, 'a', {}, 1000)
        self.put(self.one, 'b', {}, 1000)
        self.launch()
        (self.two / 'local_a.json').unlink()
        self.launch()
        self.assertFalse((self.one / 'local_a.json').exists())
        self.assertTrue((self.one / 'local_b.json').exists())
        self.assertTrue((self.two / 'local_b.json').exists())

    def test_a_record_edited_after_the_drop_is_kept(self):
        self.put(self.one, 'a', {'v': 1}, 1000)
        self.launch()
        (self.two / 'local_a.json').unlink()
        self.put(self.one, 'a', {'v': 2}, 4_000_000_000)
        self.launch()
        self.assertEqual(self.body(self.two, 'a'), {'v': 2})

    def test_a_linked_list_becomes_a_real_folder_again(self):
        self.put(self.one, 'a', {}, 1000)
        kept = self.two.with_name('org2.before-share-7')
        self.two.rename(kept)
        (kept / 'waiting-input').mkdir()
        self.two.symlink_to(self.one)
        self.launch()
        self.assertTrue(self.two.is_dir() and not self.two.is_symlink())
        self.assertTrue((self.two / 'waiting-input').is_dir(), 'the list kept before sharing comes back')
        self.assertTrue((self.two / 'local_a.json').exists())
        self.assertFalse(kept.exists())

    def test_a_linked_list_without_a_kept_one_starts_empty(self):
        self.two.rmdir()
        self.two.symlink_to(self.one)
        settings = self.config / 'nova/settings.json'
        settings.parent.mkdir()
        settings.write_text('{"claude_shared_sessions": false}')
        self.put(self.one, 'a', {}, 1000)
        self.launch()
        self.assertTrue(self.two.is_dir() and not self.two.is_symlink())
        self.assertEqual(list(self.two.iterdir()), [], 'separate lists are not merged')
        self.assertTrue((self.one / 'local_a.json').exists())

    def test_profiles_without_a_list_or_unknown_folders_are_left_alone(self):
        (self.config / 'Claude-3').mkdir()
        other = self.config / 'Claude-backup/claude-code-sessions/x/y'
        other.mkdir(parents=True)
        self.put(self.one, 'a', {}, 1000)
        self.launch()
        self.assertFalse(any(other.iterdir()))
        self.assertFalse((self.config / 'Claude-3/claude-code-sessions').exists())
        self.assertTrue((self.two / 'local_a.json').exists())

    def test_a_broken_ledger_is_ignored(self):
        self.state.parent.mkdir(parents=True)
        self.state.write_text('not json')
        self.put(self.one, 'a', {}, 1000)
        self.launch()
        self.assertTrue((self.two / 'local_a.json').exists())
        self.assertIn(str(self.two), json.loads(self.state.read_text())['lists'])


if __name__ == '__main__':
    unittest.main()

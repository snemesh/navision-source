#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Keep the Code tab's session list the same in every Claude profile of NovaOS.

Each Claude profile (~/.config/Claude, ~/.config/Claude-N) keeps its Code tab
list as local_<id>.json files in claude-code-sessions/<account>/<org>/. Claude
writes there only through real folders: a symlink anywhere below the profile is
refused (ENOTDIR), and every save then fails silently while the list still
loads, so the sessions live only until the app quits. Sharing is therefore a
copy at launch: the newest copy of each record goes to every list, and a record
one list dropped since the last launch is dropped everywhere.
"""
import fcntl
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile
import time

PROFILE = re.compile(r'Claude(-\d+)?')


def profiles(config):
    return sorted(p for p in config.iterdir() if PROFILE.fullmatch(p.name) and p.is_dir() and not p.is_symlink())


def repair(profile):
    """Put a real folder back where an older nova-claude linked one list to another."""
    for own in sorted(profile.glob('claude-code-sessions/*/*')):
        if not own.is_symlink():
            continue
        own.unlink()
        kept = sorted(own.parent.glob(own.name + '.before-share-*'), key=lambda p: p.stat().st_mtime)
        if kept:
            kept[-1].rename(own)
        else:
            own.mkdir(mode=0o700)


def lists(profile):
    return [d for d in sorted(profile.glob('claude-code-sessions/*/*'))
            if d.is_dir() and not d.is_symlink() and '.before-share-' not in d.name]


def records(folder):
    return {f.name: f.stat().st_mtime for f in folder.glob('local_*.json') if f.is_file() and not f.is_symlink()}


def copy(src, folder):
    # Same rename-into-place Claude itself uses, so a running app never reads half a file.
    fd, tmp = tempfile.mkstemp(prefix='.nova-', dir=folder)
    os.close(fd)
    try:
        shutil.copy2(src, tmp)
        os.chmod(tmp, 0o600)
        os.replace(tmp, folder / src.name)
    except BaseException:
        Path(tmp).unlink(missing_ok=True)
        raise


def sync(folders, ledger):
    """Bring every list to the same records; returns the ledger for the next launch."""
    seen = {str(d): records(d) for d in folders}
    before = ledger.get('lists', {})
    since = ledger.get('time', 0)
    gone = {name for d, names in before.items() if d in seen for name in names if name not in seen[d]}
    for name in gone:
        # Edited somewhere after the last launch: that list still wants it.
        if any(names.get(name, 0) > since for names in seen.values()):
            continue
        for d, names in seen.items():
            if names.pop(name, None) is not None:
                (Path(d) / name).unlink(missing_ok=True)
    newest = {}
    for d, names in seen.items():
        for name, mtime in names.items():
            if name not in newest or mtime > newest[name][1]:
                newest[name] = (Path(d) / name, mtime)
    for d, names in seen.items():
        for name, (src, mtime) in newest.items():
            if names.get(name, -1) < mtime:
                copy(src, Path(d))
                names[name] = mtime
    return {'time': time.time(), 'lists': {d: sorted(names) for d, names in seen.items()}}


def shared(config):
    try:
        return json.loads((config / 'nova/settings.json').read_text()).get('claude_shared_sessions', True) is not False
    except (OSError, ValueError, AttributeError):
        return True


def main():
    config, state = map(Path, sys.argv[1:3])
    found = profiles(config) if config.is_dir() else []
    for profile in found:
        repair(profile)
    if not shared(config):
        return 0
    folders = [d for profile in found for d in lists(profile)]
    if len(folders) < 2:
        return 0
    state.parent.mkdir(parents=True, exist_ok=True)
    # NovaOS reopens Claude on several desktops at once: one comparison at a time.
    with open(state.with_name(state.name + '.lock'), 'w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            ledger = json.loads(state.read_text())
        except (OSError, ValueError):
            ledger = {}
        ledger = sync(folders, ledger if isinstance(ledger, dict) else {})
        tmp = state.with_name(state.name + '.tmp')
        tmp.write_text(json.dumps(ledger))
        tmp.replace(state)
    return 0


if __name__ == '__main__':
    sys.exit(main())

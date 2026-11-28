# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A count that runs «since the last call» is taken every frame, not only
while a profile runs (NOVA_PROFILE, `nova-comp/src/frame/profile.rs`).

Taken only inside `if let Some(stats) = …profile_mut()`, it keeps counting
while no profile runs, and the first profiled frame gets all of it: the
glass made while check-hitch started NovaOS and opened its windows went into
the first frame of `idle`, ~7 panes a frame instead of 1, and more the
longer the start took in frames on a loaded runner (#1080). Take it before
the block and hand the profile what was taken (`Chrome::frame_glass`,
`state.rs`'s resize counts).
"""

import re

from _files import read, rust_files, split_tests

PROFILE = re.compile(r"profile_mut\(\)")
# Counters of other objects that empty when read: `x.take_counts()`,
# `chrome.frame_glass()`, `glass.made()`. The profile's own `stats.take_*`
# are its own state, not a count kept elsewhere.
DRAIN = re.compile(r"(?<!stats)\.(take_\w+|frame_glass|glass_made|glass_parts|made|parts)\(\)")
BRACES = re.compile(r'//.*|"(?:\\.|[^"\\])*"')


def check(root):
    bad = []
    for path in rust_files(root):
        if not path.startswith("crates/nova-comp/src/"):
            continue
        code, _ = split_tests(read(root, path))
        depth = None
        for n, line in enumerate(code, 1):
            bare = BRACES.sub("", line)
            if depth is None and PROFILE.search(bare) and "{" in bare:
                depth = 0
            if depth is None:
                continue
            if DRAIN.search(bare):
                bad.append(f"{path}:{n}: счётчик «с прошлого вызова» снимается только при профиле — снимать каждый кадр до блока"
                           " и отдавать профилю снятое (scripts/hygiene.d/profile_drain.py, #1080)")
            depth += bare.count("{") - bare.count("}")
            if depth <= 0:
                depth = None
    return bad

# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A session's state in nova-agentd changes only through its machine, and
what follows a change comes with it (#1127, #1129).

`hub/turn.rs` is the machine: every step of a session's `State` is one of its
functions. A step that does not come with the agent's events (an approval
answered, replied to or withdrawn) is taken through `Hub::unpended`
(`hub/transition.rs`), which does what the new state is owed: the watchdog
counts from now, and a session at rest sends its queue and frees its
server. A handler that set the state itself, or called `Slot::unpend`
directly, did half of that and left a session warned as silent right after
an answer or resting with its queue stuck.

Fails when, in the code of nova-agentd's hub (not its `mod tests`):
  - a session's `info.state` is assigned outside hub/turn.rs, unless it is
    `= State::Asleep;` for a session read back from disk (no agent runs, so
    nothing follows);
  - `.unpend(` is called outside hub/transition.rs.
"""

import re

from _files import read, rust_files

HUB = "crates/nova-agentd/src/hub/"
MACHINE = HUB + "turn.rs"
TRANSITION = HUB + "transition.rs"
SETS = re.compile(r"\binfo\.state\s*=(?!=)")
ASLEEP = re.compile(r"\binfo\.state\s*=\s*State::Asleep\s*;")
UNPEND = re.compile(r"\.unpend\(")
TEST_ATTR = re.compile(r"^\s*#\[cfg\(test\)\]")
TESTS = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?mod\s+tests\b")


def code_of(lines):
    """The lines before the file's `#[cfg(test)] mod tests`: a `#[cfg(test)]`
    on a helper in the middle of the code does not end it."""
    for i, line in enumerate(lines):
        if TEST_ATTR.match(line):
            rest = [l for l in lines[i + 1:i + 4] if l.strip()]
            if rest and TESTS.match(rest[0]):
                return lines[:i]
    return lines


def check(root):
    wrong = []
    for path in rust_files(root):
        if not path.startswith(HUB):
            continue
        for n, line in enumerate(code_of(read(root, path)), 1):
            text = line.split("//")[0]
            if SETS.search(text) and path != MACHINE and not ASLEEP.search(text):
                wrong.append(f"{path}:{n}: состояние сессии меняется мимо hub/turn.rs ({line.strip()}): "
                             "сделай шаг машины в turn.rs, а последствия — через Hub::moved (hub/transition.rs)")
            if UNPEND.search(text) and path != TRANSITION:
                wrong.append(f"{path}:{n}: Slot::unpend вызван напрямую ({line.strip()}): "
                             "зови Hub::unpended (hub/transition.rs), он делает то, что положено новому состоянию")
    return wrong

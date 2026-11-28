# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Enums of the nova-agent protocol read an unknown variant (CLAUDE.md, rule 3; #1132).

A window of an older build reads what a newer service sends, and a service
reads files a newer build wrote. One variant it does not know in an enum
read with serde — a new kind of schedule, a new state of a pull request —
fails the whole line: `Message::Sessions` became an error and every chat
left the side panel (#1132, after `loop` and `event` did it before).

So every enum of `crates/nova-agent/src` (but `providers/`, which read the
CLIs' own formats) that derives `Deserialize` says what an unknown variant
becomes, one of:

- `#[serde(other)]` on a variant (a unit one: «unknown», or the safe default),
  when every variant is a bare name or the enum is tagged (`tag = …`): in an
  untagged-by-name enum with data (`{"hours":{"n":3}}`) serde reads a name
  it does not know only bare, and `{"fortnight":{…}}` still fails;
- `lenient!(Name, …)` (`nova_agent::lenient`) or a hand-written
  `impl<'de> Deserialize<'de> for Name` in the same file;
- `#[serde(untagged)]`;
- a comment line `// serde: closed — <why>` above it: an unknown variant is
  an error on purpose, and the reason says who sees it (requests the service
  reads and answers with an error; journal items, which the client skips a
  whole line of; a user's file that fails loudly and is never rewritten).

The tests of each tolerant enum are in `crates/nova-agent/src/unknown.rs`.
"""

import os
import re

from _files import read, split_tests

CRATE = os.path.join("crates", "nova-agent", "src")
# Read the CLIs' own output, not NovaOS's protocol: their rules are theirs.
SKIP = os.path.join(CRATE, "providers") + os.sep

ENUM = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?enum\s+(\w+)")
ATTR = re.compile(r"^\s*(#\[|///|//)")
CLOSED = re.compile(r"//\s*serde:\s*closed\s*[—-]\s*\S")


def protocol_files(root):
    for base, dirs, files in os.walk(os.path.join(root, CRATE)):
        dirs.sort()
        for name in sorted(files):
            path = os.path.relpath(os.path.join(base, name), root)
            if name.endswith(".rs") and not path.startswith(SKIP):
                yield path


def body_of(code, start):
    """The lines of the enum starting at `start`, to its closing brace."""
    depth, seen = 0, False
    for k in range(start, len(code)):
        depth += code[k].count("{") - code[k].count("}")
        seen = seen or "{" in code[k]
        if seen and depth <= 0:
            return code[start : k + 1]
    return code[start:]


def has_data(body):
    """Whether a variant of the enum carries data (`Hours { n: u8 }`, `Error(String)`)."""
    for line in body[1:]:
        code = line.split("//")[0].strip()
        if code.startswith("#[") or not code:
            continue
        if "{" in code or "(" in code:
            return True
    return False


def check(root):
    bad = []
    for path in protocol_files(root):
        code, _ = split_tests(read(root, path))
        text = "\n".join(code)
        for i, line in enumerate(code):
            m = ENUM.match(line)
            if not m:
                continue
            j, above = i - 1, []
            while j >= 0 and ATTR.match(code[j]):
                above.append(code[j])
                j -= 1
            attrs = "\n".join(above)
            # A twin read through `lenient!` (`#[serde(remote = …)]`) is not read alone.
            if "Deserialize" not in attrs or "remote =" in attrs:
                continue
            name = m.group(3)
            lines = body_of(code, i)
            body = "\n".join(lines)
            hand = re.search(r"impl<'de>\s+(serde::)?Deserialize<'de>\s+for\s+" + name + r"\b", text)
            hand = hand or re.search(r"\blenient!\(\s*" + name + r"\s*,", text)
            other = "serde(other)" in body and ("tag =" in attrs or not has_data(lines))
            if other or hand or "untagged" in attrs or CLOSED.search(attrs):
                continue
            bad.append(
                f"{path}:{i + 1}: enum {name} протокола nova-agent читается serde, а незнакомый вариант роняет всю строку (#1132): "
                "дай ему #[serde(other)] (с данными — lenient!), свой Deserialize или строку `// serde: closed — почему` над ним"
            )
    return bad

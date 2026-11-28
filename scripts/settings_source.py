# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What the data of Settings is made of, read from its sources: every
`pub struct` with its fields and every `pub enum` with its variants of
`crates/nova-settings/src/*.rs` (models, actions, `SettingKey`,
`SliderKey`, …). `scripts/check-settings-inventory` keeps this beside what
it finds on the pages: a variant of an action or a field of a model that
the baseline had and the new sources lack is a control that went away.

    python3 scripts/settings_source.py [SRC_DIR]     # the JSON on stdout

Plain text scanning, no Rust parser: the files of nova-settings are data
types with `///` comments and serde attributes, and that is all it needs
to read (a type it misreads shows up as a spurious difference in the
inventory, never as a silent pass: both sides are read the same way).
"""

import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "crates", "nova-settings", "src")

ITEM = re.compile(r"\bpub\s+(struct|enum)\s+(\w+)(?:<[^>{]*>)?\s*\{")
NAME = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?([A-Za-z_]\w*)")


def strip(text):
    """`text` without comments and string literals (their braces would count)."""
    text = re.sub(r"//[^\n]*", "", text)
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return re.sub(r'"(?:\\.|[^"\\])*"', '""', text)


def body(text, start):
    """The text between the brace at `start` and its match."""
    depth, i = 0, start
    while i < len(text):
        c = text[i]
        if c in "{([":
            depth += 1
        elif c in "})]":
            depth -= 1
            if depth == 0:
                return text[start + 1:i]
        i += 1
    return text[start + 1:]


def members(inner):
    """Top-level members of a struct or enum body: their names."""
    parts, depth, cur = [], 0, []
    for c in inner:
        if c in "{([<":
            depth += 1
        elif c in "})]>":
            depth -= 1
        if c == "," and depth == 0:
            parts.append("".join(cur))
            cur = []
        else:
            cur.append(c)
    parts.append("".join(cur))
    names = []
    for p in parts:
        p = re.sub(r"#\[[^\]]*\]", "", p).strip()
        m = NAME.match(p)
        if m:
            names.append(m.group(1))
    return names


def read(src=SRC):
    """{"structs": {name: [fields]}, "enums": {name: [variants]}, "files": {name: file}}."""
    out = {"structs": {}, "enums": {}, "files": {}}
    for name in sorted(os.listdir(src)):
        if not name.endswith(".rs"):
            continue
        with open(os.path.join(src, name)) as f:
            text = strip(f.read())
        text = text.split("#[cfg(test)]")[0]
        for m in ITEM.finditer(text):
            kind, ty = m.group(1), m.group(2)
            out["structs" if kind == "struct" else "enums"][ty] = members(body(text, m.end() - 1))
            out["files"][ty] = name
    return out


UI = os.path.join(ROOT, "crates", "nova-shell-ui", "src", "chrome", "settings")
STR = re.compile(r'"((?:\\.|[^"\\])*)"')


def items(ui=UI):
    """The row titles each page of Settings offers its search
    (`Section::items` in nova-shell-ui), by file: {file: [title, …]}."""
    out = {}
    files = sorted(os.path.relpath(os.path.join(d, n), ui) for d, _, ns in os.walk(ui) for n in ns if n.endswith(".rs"))
    for name in files:
        with open(os.path.join(ui, name)) as f:
            text = f.read().split("#[cfg(test)]")[0]
        for m in re.finditer(r"fn items\(&self\)[^{]*\{\s*(&\[[^\]]*\]|[A-Z_]+)", text):
            got = m.group(1)
            if not got.startswith("&"):
                const = re.search(r"const %s\s*:[^=]*=\s*&\[(.*?)\];" % got, text, re.S)
                got = const.group(1) if const else ""
            out.setdefault(name, []).extend(STR.findall(got))
    return out


if __name__ == "__main__":
    json.dump(read(sys.argv[1] if len(sys.argv) > 1 else SRC), sys.stdout, ensure_ascii=False, indent=1)
    print()

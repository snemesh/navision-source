# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""No download size written by hand on the public site (#2266).

The builds go public apart from the site (scripts/publish-public without
--site), so a size typed into site/ was right on the day it was written and
wrong from the next build on: «177 MB» stood over an archive of 240 MB. The
page asks the public release for the size of the file its link gives instead:
`<span data-size="TAG/FILE"></span>` (site/index.html, `fill`).

Fails on a size in the site's text («177 MB», «15 МБ», «1.2 GB») and on a
`data-size` that names no release and file.
"""

import os
import re

SITE = "site"
# A number with a unit of size: the units the site's three languages write.
SIZE = re.compile(r"\b\d+(?:[.,]\d+)?\s?(?:[KMGT]i?B|[КМГТ]и?Б)(?![\w])")
DATA_SIZE = re.compile(r'data-size="([^"]*)"')
TAG_FILE = re.compile(r"^[\w.-]+/[\w.-]+$")


def check(root):
    out = []
    base = os.path.join(root, SITE)
    for dirpath, _, names in os.walk(base):
        for name in sorted(names):
            if not name.endswith((".html", ".htm", ".js", ".css")):
                continue
            path = os.path.join(dirpath, name)
            rel = os.path.relpath(path, root)
            with open(path, encoding="utf-8") as f:
                lines = f.read().splitlines()
            for n, line in enumerate(lines, 1):
                for m in SIZE.finditer(line):
                    out.append(f"{rel}:{n}: размер «{m.group(0)}» вписан руками и устареет со следующей сборкой (#2266): "
                               '<span data-size="ТЕГ/ФАЙЛ"></span> — страница спросит его у публичного релиза')
                for m in DATA_SIZE.finditer(line):
                    if not TAG_FILE.match(m.group(1)):
                        out.append(f'{rel}:{n}: data-size="{m.group(1)}" — нужно «релиз/файл», как в ссылке на скачивание')
    return out

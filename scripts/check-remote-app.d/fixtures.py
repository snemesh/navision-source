# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What `scripts/check-remote-app` opens NovaOS's ten apps with, so that
each shows something on a server with no polkit, no udisks and no agent:

- Files: a folder of FILES_COUNT files in a list, long enough to scroll;
- Editor: a short text file;
- Shot and View: a picture made here (a gradient with bands, no file
  shipped);
- Disks: the development server's disks in memory (`NOVA_DISKS_FAKE=1`,
  nova-disks's own fake udisks);
- the polkit dialog: a made-up root command with no polkit and no helper
  (`nova-polkit-agent --demo-root`, the agent's own test request);
- Brain: no agent — nothing listens on nova-agentd's socket in the
  check's own XDG_RUNTIME_DIR, the window shows that;
- Monitor: readings of its own, taken once (`NOVA_MONITOR_FAKE=1`): the
  machine's change every second and send frames at rest;
- Settings, Programs: as they open.

`prepare(home)` makes the files under `home`; `APPS` says how each app is
started: (name, binary, arguments, extra environment), the arguments with
`{folder}`, `{text}` and `{picture}` for the files `prepare` made.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from headless_png import write_png  # noqa: E402

# Enough rows that the list scrolls well past a window's height.
FILES_COUNT = 300
PICTURE = (800, 500)

APPS = [
    ("files", "nova-files", ["--view", "list", "{folder}"], {}),
    ("brain", "nova-brain", [], {}),
    ("disks", "nova-disks", [], {"NOVA_DISKS_FAKE": "1"}),
    ("editor", "nova-editor", ["{text}"], {}),
    ("monitor", "nova-monitor", [], {"NOVA_MONITOR_FAKE": "1"}),
    ("shot", "nova-shot", ["{picture}"], {}),
    ("view", "nova-view", ["{picture}"], {}),
    ("settings", "nova-settings", [], {}),
    ("programs", "nova-programs", [], {}),
    ("polkit", "nova-polkit-agent", ["--demo-root"], {}),
]


def prepare(home):
    """The files the apps open, under `home`: {folder, text, picture}."""
    folder = os.path.join(home, "Файлы")
    os.makedirs(folder, exist_ok=True)
    for i in range(FILES_COUNT):
        with open(os.path.join(folder, "заметка-%03d.txt" % i), "w") as f:
            f.write("строка %d\n" % i * (i % 7 + 1))
    text = os.path.join(home, "текст.txt")
    with open(text, "w") as f:
        f.write("check-remote-app\n\nNovaOS на Mac рисует сам клиент.\n")
    picture = os.path.join(home, "картинка.png")
    w, h = PICTURE
    rgba = bytearray(w * h * 4)
    for y in range(h):
        for x in range(w):
            i = (y * w + x) * 4
            band = (x // 100) % 2
            rgba[i:i + 4] = bytes((x * 255 // w, y * 255 // h, 200 if band else 60, 255))
    write_png(picture, w, h, bytes(rgba))
    return {"folder": folder, "text": text, "picture": picture}


def argv(target, binary, args, files):
    """The command line of an app: its binary in `target` and its arguments with the files filled in."""
    return [os.path.join(target, binary)] + [a.format(**files) for a in args]

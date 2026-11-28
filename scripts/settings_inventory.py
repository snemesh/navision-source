# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The inventory of Settings: every control of every page, as a person and
an agent find it, so a redesign can be checked for «nothing went away».

What it is made of (`crawl`), on a headless NovaOS of the check's own:
- two windows: Settings (`open_settings KEY`) and the Помощник's own
  window of settings (`nova-settings --assistant KEY`); every section key
  the compositor knows (the keys its refusal of an unknown key names) is
  opened in each, and what the window shows is kept: the sidebar's rows,
  the page's controls from `nova-ctl hits` (role, label, what it does,
  whether a switch is on) and the section's model as `settings_model`
  gives it (the paths of its fields);
- the page's tabs (role `page tab`) and the subpages named in SUBPAGES are
  pressed and their controls kept too, under `KEY/tab label`;
- a shot of every page.

What it is compared on (`compare`): every control the baseline had is
somewhere in the new Settings, by its role and label, in either window and
on any page (a redesign moves rows); a control that is renamed, moved to
words of its own, or gone by the user's decision is named in the moves
file (`docs/test-plan/settings-v2-moves.json`) and then must be where the
file says. The data side (`settings_source.py`): every variant of an
action and every field of a model the baseline had is in the new sources,
or in the moves file. «NovaOS» → «Navision» in what people read is the
user's decision 3 and is applied to the baseline before it is compared.
"""

import json
import os
import re
import socket

from headless_desk import RELEASE, UI_WAIT

APP = os.path.join(RELEASE, "nova-settings")
# Logical size of the headless output: the size the Settings app's own
# check uses, where its window is 998 × 710 like the panel it replaced.
SIZE = (1920, 1080)
# A fixed look so the shots do not depend on the day: no dust, no drift.
LOOK = {"dust": False, "motion": False, "autotile": False, "accent": "indigo", "wallpaper": "dawn", "dock": "always", "bar": "full"}
WINDOWS = (("settings", "nova-settings"), ("assistant", "nova-assistant-settings"))
SRC = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "crates")


def assistant_keys(src=SRC):
    """The sections the Помощник's own window has, in its order: the rows of
    `ASSISTANT_SIDEBAR` (nova-shell-ui's settings/nav.rs) by their key in
    nova-settings' registry. Read from the sources, not kept here: a copy
    missed «Диспетчер» when it moved into that window, and the crawl took
    the Помощник's window over Settings for a page of Settings (#1898)."""
    with open(os.path.join(src, "nova-shell-ui", "src", "chrome", "settings", "nav.rs")) as f:
        nav = f.read()
    block = re.search(r"pub const ASSISTANT_SIDEBAR: &\[NavGroup\] = &\[(.*?)\n\];", nav, re.S)
    rows = re.findall(r"SectionId::(\w+)", block.group(1))
    with open(os.path.join(src, "nova-settings", "src", "lib.rs")) as f:
        key = dict(re.findall(r"^\s*[A-Z_]+ (\w+) \"([a-z_]+)\"", f.read(), re.M))
    return [key[r] for r in rows]


# The system window is walked through every key the compositor knows; the
# Помощник's own window through its sections.
ASSISTANT_KEYS = assistant_keys()
# Keys that open the Помощник's window, not a page of Settings
# (`settings::window_of` of nova-shell-ui, the user's decision 4): its own
# sections (all but «Голос», which is in both) and the old page's key.
ASSISTANT_ONLY = {"assistant"} | set(ASSISTANT_KEYS) - {"speech"}
# What the compositor's own frame of a window does (close, resize…): not
# the window's controls.
FRAME = ("Close(", "ToggleMaximize(", "Minimize(", "Resize(")
# Subpages that are no section of their own nor a tab: what opens them,
# per section key. A control's action (`nova-ctl hits`) containing the
# string is pressed, its page kept, and its «‹ …» button (else the
# window's «Назад») brings the window back. The baseline's (main
# 4efb5b7a, 2026-11-15): the dictation dictionary under Голосовой ввод.
SUBPAGES = {"voice": ["Voice(Dict(Open))"]}
# Pointer parked at the left edge, halfway down, over the wallpaper: no
# hover on a window, no hot corner, no dock.
PARK = (2, SIZE[1] // 2)


class Conn:
    """One connection to the control socket: a JSON line out, one back."""

    def __init__(self, d):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(UI_WAIT)
        self.sock.connect(os.path.join(d.runtime, "nova", "comp-%s.sock" % d.socket))
        self.file = self.sock.makefile("rb")

    def ask(self, req):
        self.sock.sendall(json.dumps(req).encode() + b"\n")
        while True:
            line = self.file.readline()
            if not line:
                return None
            r = json.loads(line)
            if r.get("kind") != "event":
                return r

    def close(self):
        self.file.close()
        self.sock.close()


def section_keys(conn):
    """Every key the compositor's Settings know, as its refusal names them."""
    r = conn.ask({"op": "settings_model", "section": "no-such-section"}) or {}
    msg = r.get("message", "")
    tail = msg.split(":", 1)[-1]
    return [k for k in re.findall(r"[a-z_]+", tail) if k not in ("are", "or", "and", "sections", "known")]


def fields(value, path=""):
    """The paths of a model's fields: `a.b`, `list[]` for the items of a list."""
    out = []
    if isinstance(value, dict):
        for k, v in value.items():
            p = "%s.%s" % (path, k) if path else k
            out.append(p)
            out += fields(v, p)
    elif isinstance(value, list) and value and isinstance(value[0], (dict, list)):
        out += fields(value[0], path + "[]")
    return out


def hits(d, what=""):
    try:
        return json.loads(d.ctl("hits", "--json", what).stdout) or []
    except json.JSONDecodeError:
        return []


def inside(h, frame):
    return frame["x"] <= h["x"] and h["x"] + h["w"] <= frame["x"] + frame["w"] + 1 \
        and frame["y"] <= h["y"] and h["y"] + h["h"] <= frame["y"] + frame["h"] + 1


def window_controls(d, frame):
    """The window's controls: (sidebar rows, the page's controls), each a
    dict of role, label, action and checked; places nobody presses on
    purpose (no role) left out."""
    side, page = [], []
    for h in hits(d):
        if not h.get("role") or not inside(h, frame) or h["action"].startswith(FRAME):
            continue
        row = {"role": h["role"], "label": h.get("label", ""), "action": h["action"]}
        if h.get("checked") is not None:
            row["checked"] = h["checked"]
        (side if h["action"].startswith("Settings(Section(") else page).append(row)
    return side, page


def still_controls(d, frame):
    """The window's controls once two looks in a row agree (a page fills
    in as its model comes: fake networks, voices, fonts)."""
    last = None
    for _ in range(STILL_LOOKS):
        d.ctl("settle")
        now = window_controls(d, frame)
        if now == last:
            return now
        last = now
    return last


def scroll(d, frame, dy):
    """A wheel turn of `dy` notches over the page (right of the sidebar)."""
    at = {"x": frame["x"] + frame["w"] * 0.7, "y": frame["y"] + frame["h"] * 0.6}
    d.gesture({"kind": "scroll", "at": at, "dx": 0, "dy": dy})
    d.settle()


def page_controls(d, frame):
    """The window's controls over the whole page, not only what fits in the
    window: the page is wheeled down until nothing new shows, then back up.
    The v2 pages are longer than the window (Звук, Стол и Док, Bluetooth):
    a control below its edge is there, only not in view."""
    side, page = still_controls(d, frame)
    seen = {(c["role"], c["label"], c["action"]) for c in page}
    last = page
    for _ in range(SCROLL_LOOKS):
        scroll(d, frame, SCROLL_STEP)
        _, more = still_controls(d, frame)
        # The end of the page: the wheel moved nothing.
        if more == last:
            break
        last = more
        new = [c for c in more if (c["role"], c["label"], c["action"]) not in seen]
        page += new
        seen |= {(c["role"], c["label"], c["action"]) for c in new}
    scroll(d, frame, -SCROLL_STEP * (SCROLL_LOOKS + 1))
    return side, page


def into_view(d, frame, pred):
    """The first hit `pred` takes, the page wheeled down to it from the top
    when it is below the window's edge; None when the page has none."""
    # Hits are clipped to the window. A thin strip at its bottom can land
    # in the resize border when pressed, so scroll the control clear of it.
    def reachable(h):
        centre = h["y"] + h["h"] / 2
        return inside(h, frame) and centre < frame["y"] + frame["h"] - 12 and pred(h)

    for i in range(SCROLL_LOOKS + 1):
        h = next((h for h in hits(d) if reachable(h)), None)
        if h or i == SCROLL_LOOKS:
            return h
        scroll(d, frame, SCROLL_STEP)
    return None


# Notches a page is wheeled down at a time, and at most how many times:
# far beyond the longest page (Звук's events at 1080 px), so a page is
# read whole; it ends early once a look shows nothing new.
SCROLL_STEP = 5
SCROLL_LOOKS = 24


# Looks at the controls until two in a row agree; more than this and the
# page never kept still, which the crawl reports as it is (the controls of
# the last look) — a page that keeps changing is no hang.
STILL_LOOKS = 8


def the_window(d, app_id):
    return d.window(lambda w: w.get("app_id") == app_id)


def model_of(conn, key):
    r = conn.ask({"op": "settings_model", "section": key}) or {}
    return r.get("model", {}).get("model") if r.get("kind") == "settings_model" else None


def show(d, conn, which, app_id, key):
    """Open `key` in window `which`; the window's frame, or None."""
    if which == "settings":
        r = conn.ask({"op": "open_settings", "section": key}) or {}
        if r.get("kind") != "ok":
            return None
    else:
        d.client([APP, "--assistant", key], "assistant-%s" % key, env=d.env)
    w = d.wait_window(lambda w: w.get("app_id") == app_id)
    return w and w.get("frame")


def leave(d, frame):
    """Out of a subpage: its own «‹ …» button, else the window's «Назад»
    (opening the section again keeps the subpage: it is the section's state)."""
    inside_hits = [h for h in hits(d) if inside(h, frame)]
    back = next((h for h in inside_hits if h.get("label", "").startswith("‹")), None)
    # v2: a subpage's way up is the button of its title (`Subpage::up`,
    # the dictionary's `Voice(Dict(Close))`), the window's «Назад» goes
    # back through the sections seen instead.
    back = back or next((h for h in inside_hits if "(Close)" in h["action"] and not h["action"].startswith(FRAME)), None)
    back = back or next((h for h in inside_hits if h["action"] == "SettingsNav(Back)"), None)
    if back:
        press(d, back)


def press(d, h):
    d.click(h["x"] + h["w"] / 2, h["y"] + h["h"] / 2)


def search(d, frame, queries):
    """{query: [labels of what the window's search found]}: the search
    field pressed, each query typed, the results read, Escape clears."""
    field = next((h for h in hits(d) if inside(h, frame) and h.get("label") == "Поиск" and "Search" in h["action"]), None)
    if not field:
        return None
    found = {}
    for q in queries:
        # Pressed before each query: Escape on an empty field leaves it,
        # and a query that typed nothing would leave the rest unheard.
        press(d, field)
        d.type(q)
        d.settle()
        found[q] = [h.get("label", "") for h in hits(d) if inside(h, frame) and "Result(" in h["action"]]
        d.keys("Escape")
    d.keys("Escape")
    return found


def crawl(d, out, shots=True, log=print, queries=()):
    """The inventory of the Settings of desk `d`: {"keys": [...], "windows":
    {which: {"pages": {page: {...}}, "search": {query: [found…]}}}}; shots
    to `out`; `queries` typed into each window's search."""
    conn = Conn(d)
    keys = section_keys(conn)
    inv = {"keys": keys, "windows": {}}
    for which, app_id in WINDOWS:
        pages = {}
        # The baseline (main 4efb5b7a) had every key as a page of Settings:
        # a key of the Помощник's window is walked in Settings only there.
        system = [k for k in keys if k not in ASSISTANT_ONLY] if "focus" in keys else keys
        for key in (system if which == "settings" else [k for k in ASSISTANT_KEYS if k in keys]):
            frame = show(d, conn, which, app_id, key)
            if not frame:
                log("  %s/%s: no window" % (which, key))
                continue
            d.ctl("pointer", *PARK)
            side, page = page_controls(d, frame)
            entry = {"sidebar": [s["label"] for s in side], "controls": page}
            if which == "settings":
                m = model_of(conn, key)
                entry["fields"] = fields(m) if m is not None else None
            pages[key] = entry
            name = "%s-%s" % (which, key)
            if shots:
                d.shot(name)
            log("  %s/%s: %d controls, %d sidebar rows" % (which, key, len(page), len(side)))
            tabs = [h for h in hits(d) if h.get("role") == "page tab" and inside(h, frame) and not h["action"].startswith("Settings(Section(")]
            for tab in tabs:
                press(d, tab)
                _, sub = page_controls(d, frame)
                pages["%s/%s" % (key, tab.get("label", tab["action"]))] = {"controls": sub, "via": tab["action"]}
                if shots:
                    d.shot("%s-tab-%s" % (name, re.sub(r"\W+", "_", tab.get("label", ""))[:30]))
            for opener in SUBPAGES.get(key, []):
                h = next(iter(hits(d, opener)), None)
                if not h or not inside(h, frame):
                    continue
                press(d, h)
                _, sub = page_controls(d, frame)
                pages["%s/%s" % (key, opener)] = {"controls": sub, "via": h["action"]}
                if shots:
                    d.shot("%s-sub-%s" % (name, re.sub(r"\W+", "_", opener)[:30]))
                leave(d, frame)
        inv["windows"][which] = {"pages": pages}
        first = keys[0] if which == "settings" else ASSISTANT_KEYS[0]
        frame = show(d, conn, which, app_id, first) if queries else None
        if frame:
            inv["windows"][which]["search"] = search(d, frame, queries)
        w = the_window(d, app_id)
        if w:
            d.ctl("close", str(w["id"]))
    conn.close()
    return inv


def navision(text):
    """What people read, after the user's decision 3."""
    return text.replace("NovaOS", "Navision")


def action_key(action):
    """What a control does, without where it is drawn: a slider's track
    (`RectF {…}`) is the window's layout, not the control."""
    return re.sub(r",?\s*RectF \{[^}]*\}", "", action)


def controls(inv):
    """[(role, label, action, where)] over every page of both windows."""
    return [(c["role"], c["label"], action_key(c["action"]), "%s/%s" % (which, page))
            for which, win in inv["windows"].items() for page, entry in win["pages"].items() for c in entry["controls"]]


def compare(base, now, moves, base_src, now_src):
    """Lines of what the baseline had and `now` lacks, the moves applied:
    (problems, kept, moved). A control of the baseline is still there when
    something now does the same (its action) or reads the same (role and
    label): a redesign rewords rows and keeps what they do, or moves a
    control onto another action of the same words. Neither — the moves
    file must say where it went (by the old action or the old label)."""
    problems, kept, moved = [], 0, 0
    now_list = controls(now)
    actions = {a for _, _, a, _ in now_list}
    labels = {(r, l) for r, l, _, _ in now_list}
    rules = moves.get("controls", {})
    seen = {}
    for role, label, action, where in controls(base):
        seen.setdefault((role, label, action), []).append(where)
    for (role, label, action), where in sorted(seen.items()):
        rule = rules.get(action) or rules.get(label)
        if rule is None:
            if action in actions or (role, navision(label)) in labels:
                kept += 1
                continue
            problems.append("control %s «%s» (%s, was on %s) is nowhere now" % (role, label, action, ", ".join(sorted(set(where)))))
            continue
        moved += 1
        if rule.get("gone"):
            continue
        want_role = rule.get("role", role)
        ok = rule.get("action") in actions if rule.get("action") else False
        ok = ok or (want_role, rule.get("label")) in labels
        # A value in the label (a device's name, a count) may change: the
        # moves file finds such a control by the start of its label.
        ok = ok or (rule.get("prefix") and any(r == want_role and l.startswith(rule["prefix"]) for r, l in labels))
        if not ok:
            problems.append("control %s «%s» (%s) is not where the moves file says: %s" % (role, label, action, rule))
    found = lambda inv, q: any((w.get("search") or {}).get(q) for w in inv["windows"].values())
    for q in sorted(set(q for w in base["windows"].values() for q, got in (w.get("search") or {}).items() if got)):
        rule = moves.get("search", {}).get(q)
        if isinstance(rule, dict) and rule.get("gone"):
            continue
        want = rule.get("query", q) if isinstance(rule, dict) else navision(q)
        if not found(now, want):
            problems.append("search «%s» finds nothing now (it found a row in the baseline)" % want)
    for kind in ("enums", "structs"):
        gone = moves.get(kind, {})
        for ty, members in sorted(base_src[kind].items()):
            to = gone.get(ty)
            if isinstance(to, dict) and to.get("gone"):
                continue
            new_ty = to.get("to", ty) if isinstance(to, dict) else ty
            new = now_src[kind].get(new_ty)
            if new is None:
                problems.append("%s %s is gone from nova-settings" % (kind[:-1], ty))
                continue
            for m in members:
                rule = gone.get("%s::%s" % (ty, m))
                if isinstance(rule, dict) and rule.get("gone"):
                    continue
                target = rule.get("to", m) if isinstance(rule, dict) else m
                if target not in new:
                    problems.append("%s::%s (%s) is gone" % (ty, m, "variant" if kind == "enums" else "field"))
    return problems, kept, moved


def markdown(inv, src):
    """The inventory as a person reads it: a table per page."""
    lines = ["# Опись Настроек", "",
             "Снята `scripts/check-settings-inventory --record` на headless NovaOS. Раздел — ключ раздела",
             "(`settings_model`), элемент — роль и подпись из `nova-ctl hits`, действие — что он делает",
             "(`SettingsAction`, как его видит компоновщик). Данные разделов из исходников — внизу.", ""]
    for which, win in inv["windows"].items():
        title = "Настройки" if which == "settings" else "Настройки Помощника"
        lines += ["## %s" % title, ""]
        for page, entry in win["pages"].items():
            lines += ["### %s" % page, ""]
            if entry.get("fields") is not None:
                lines.append("Поля модели: %s." % (", ".join("`%s`" % f for f in entry["fields"] if "." not in f and "[]" not in f) or "—"))
            lines += ["", "| Элемент | Роль | Действие |", "|---|---|---|"]
            for c in entry["controls"]:
                label = c["label"].replace("|", "\\|") or "—"
                state = "" if c.get("checked") is None else (" (вкл)" if c["checked"] else " (выкл)")
                lines.append("| %s%s | %s | `%s` |" % (label, state, c["role"], c["action"].replace("|", "\\|")))
            lines.append("")
    lines += ["## Данные из `crates/nova-settings/src`", "", "| Тип | Файл | Варианты или поля |", "|---|---|---|"]
    for kind in ("enums", "structs"):
        for ty, members in sorted(src[kind].items()):
            lines.append("| `%s` | %s | %s |" % (ty, src["files"].get(ty, ""), ", ".join(members) or "—"))
    return "\n".join(lines) + "\n"

# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What is broken in one laid-out frame of a NovaOS app, for
`scripts/check-app-layouts`: the frame as `nova-app`'s layout probe wrote
it (`NOVA_LAYOUT_PROBE`, `crates/nova-app/src/client/probe.rs`: body size,
scale, the declared smallest size, every text with its measured box and
clip, the window's controls), and the window's accessibility tree as
nova-mcp's `ui_tree` reads it (desktop px).

Pure functions over those, no NovaOS needed: `python3 scripts/layout_audit.py`
runs their tests. A finding is a dict: `kind`, `what` (words for a
person), `rect` (body px, to mark on the frame) and `sig` (the same flaw in
another size or scale has the same sig, so the report groups them).
"""

# How far a box may poke out before it counts, logical px: rounding of
# fractional scales and a font's side bearing.
SLACK = 1.0
# The smallest overlap of two controls that counts, px on each side: two
# neighbours touching along an edge share a pixel row, not a click.
OVERLAP = 2.0
# Two lines of text collide when they share at least this much of the
# smaller one's box: less is an accent or a descender touching.
TEXT_OVERLAP = 0.25
ELLIPSIS = "…"
# Roles whose text scrolls inside them (AT-SPI names).
FIELDS = ("entry", "password text")

KINDS = {
    "outside": "элемент выходит за рамку окна",
    "atspi-outside": "элемент дерева доступности за рамкой окна",
    "overlap": "две кнопки перекрываются",
    "text-cut": "текст обрезан краем окна без многоточия",
    "text-sticks-out": "текст не помещается в свой элемент",
    "text-overlap": "две строки текста наложены",
    "empty": "пустая или нулевая рамка",
    "unnamed": "кнопка без имени",
    "below-min": "окно меньше своего min_size",
    "no-min": "min_size не объявлен",
}


def box(r):
    x, y, w, h = r
    return x, y, x + w, y + h


def inter(a, b):
    ax0, ay0, ax1, ay1 = box(a)
    bx0, by0, bx1, by1 = box(b)
    return max(0.0, min(ax1, bx1) - max(ax0, bx0)), max(0.0, min(ay1, by1) - max(ay0, by0))


def contains(outer, inner, slack=SLACK):
    ox0, oy0, ox1, oy1 = box(outer)
    ix0, iy0, ix1, iy1 = box(inner)
    return ix0 >= ox0 - slack and iy0 >= oy0 - slack and ix1 <= ox1 + slack and iy1 <= oy1 + slack


def clip_of(text, body):
    """Where a text can be seen: its clip within the body."""
    c = text.get("clip")
    if not c:
        return body
    x0, y0 = max(c[0], body[0]), max(c[1], body[1])
    x1, y1 = min(c[0] + c[2], body[0] + body[2]), min(c[1] + c[3], body[1] + body[3])
    return [x0, y0, max(0.0, x1 - x0), max(0.0, y1 - y0)]


def seen(text, body):
    """The part of a text's box that is drawn: its box cut by its clip."""
    x0, y0, x1, y1 = box(text["rect"])
    cx0, cy0, cx1, cy1 = box(clip_of(text, body))
    x0, y0, x1, y1 = max(x0, cx0), max(y0, cy0), min(x1, cx1), min(y1, cy1)
    return [x0, y0, max(0.0, x1 - x0), max(0.0, y1 - y0)]


def visible(text, body):
    """Drawn and at least partly on screen (a scrolled-away row is not)."""
    if text.get("alpha", 1.0) <= 0.05:
        return False
    w, h = inter(text["rect"], clip_of(text, body))
    return w > 0 and h > 0


def starts_in(text, node):
    """The text is a node's words as `nova_paint::access::words_in` takes them."""
    x, y, _, _ = text["rect"]
    middle = y + text["size"] * 0.65
    nx, ny, nw, nh = node["rect"]
    return nx - 2 <= x < nx + nw and ny <= middle < ny + nh


def covered(a, b, covers):
    """A dense plate drawn between texts `a` and `b` hides the lower one
    where they meet: a card over a list, a menu over a row."""
    lo, hi = sorted((a.get("order", 0), b.get("order", 0)))
    w, h = inter(a["rect"], b["rect"])
    x, y = max(a["rect"][0], b["rect"][0]), max(a["rect"][1], b["rect"][1])
    return any(lo < c["order"] < hi and contains(c["rect"], [x, y, w, h], 0.5) for c in covers)


def on_card(text, node, covers):
    """The text lies on a plate drawn under it that reaches past `node`: a
    card over the node (a pinned plan over a row), not the node's words."""
    return any(c["order"] < text.get("order", 0) and contains(c["rect"], text["rect"], 0.5) and not contains(node["rect"], c["rect"])
               for c in covers)


def short(s, n=40):
    s = " ".join(str(s).split())
    return s if len(s) <= n else s[: n - 1] + ELLIPSIS


def probe_findings(p, ignore_texts=()):
    """Findings of one probe frame. `ignore_texts`: callables saying a text
    may be cut by design (an editor's long line, a terminal)."""
    W, H = p["size"]
    body = [0.0, 0.0, W, H]
    out = []

    def add(kind, what, rect, sig):
        out.append({"kind": kind, "what": what, "rect": [round(v, 1) for v in rect], "sig": "%s|%s" % (kind, sig)})

    mw, mh = p.get("min_size") or (0, 0)
    if not mw or not mh:
        add("no-min", "min_size %s×%s" % (mw, mh), body, "")
    elif W < mw - 0.5 or H < mh - 0.5:
        add("below-min", "тело %g×%g, min_size %d×%d" % (W, H, mw, mh), body, "%s×%s" % ("w" if W < mw - 0.5 else "", "h" if H < mh - 0.5 else ""))

    nodes = p.get("nodes", [])
    for n in nodes:
        r = n["rect"]
        if r[2] < 1 or r[3] < 1:
            add("empty", "%s «%s» %g×%g" % (n["role"], short(n["label"]), r[2], r[3]), r, n["key"])
            continue
        if not contains(body, r):
            add("outside", "%s «%s» %s в теле %g×%g" % (n["role"], short(n["label"]), [round(v) for v in r], W, H), r, n["key"])
        if n["clickable"] and not n["label"].strip():
            add("unnamed", "%s %s без имени" % (n["role"], n["key"]), r, n["key"])
    clickable = [n for n in nodes if n["clickable"] and n["rect"][2] >= 1 and n["rect"][3] >= 1]
    for i, a in enumerate(clickable):
        for b in clickable[i + 1:]:
            w, h = inter(a["rect"], b["rect"])
            if w < OVERLAP or h < OVERLAP or contains(a["rect"], b["rect"]) or contains(b["rect"], a["rect"]):
                continue
            ax, ay, _, _ = box(a["rect"])
            bx, by, _, _ = box(b["rect"])
            add("overlap", "«%s» и «%s» на %d×%d px" % (short(a["label"], 24), short(b["label"], 24), w, h),
                [max(ax, bx), max(ay, by), w, h], "%s+%s" % (a["key"], b["key"]))

    texts = [t for t in p.get("texts", []) if visible(t, body) and not any(f(t) for f in ignore_texts)]
    for t in texts:
        r, s = t["rect"], t["text"]
        if s.rstrip().endswith(ELLIPSIS):
            continue
        # A field's text scrolls inside it: cut by its clip by design.
        if t.get("clip") and any(n["role"] in FIELDS and starts_in(t, n) for n in nodes):
            continue
        view = clip_of(t, body)
        # Cut by the window (or by a clip that stops at the window's edge):
        # the box goes past the body's left or right where it is drawn.
        x0, _, x1, _ = box(r)
        if x1 > W + SLACK or x0 < -SLACK:
            add("text-cut", "«%s» %d..%d при ширине %g" % (short(s), x0, x1, W), r, s)
        elif t.get("clip") and (x1 > view[0] + view[2] + SLACK) and view[0] + view[2] >= W - SLACK:
            add("text-cut", "«%s» обрезан полем до %d" % (short(s), view[0] + view[2]), r, s)
        owner = next((n for n in nodes if n["clickable"] and starts_in(t, n)), None)
        if owner and on_card(t, owner, p.get("covers", [])):
            owner = None
        if owner and x1 > owner["rect"][0] + owner["rect"][2] + SLACK:
            add("text-sticks-out", "«%s» шире %s «%s» на %d px" % (short(s), owner["role"], short(owner["label"], 24), x1 - owner["rect"][0] - owner["rect"][2]),
                r, "%s|%s" % (owner["key"], s))
    for i, a in enumerate(texts):
        for b in texts[i + 1:]:
            if a["rect"] == b["rect"] and a["text"] == b["text"]:
                continue  # one line drawn twice (a glow under it)
            # What is drawn of each: a row its list cuts at the footer does
            # not lie on the footer's words.
            sa, sb = seen(a, body), seen(b, body)
            w, h = inter(sa, sb)
            least = min(a["rect"][2] * a["rect"][3], b["rect"][2] * b["rect"][3]) or 1
            if w * h / least >= TEXT_OVERLAP and not covered(a, b, p.get("covers", [])):
                add("text-overlap", "«%s» на «%s»" % (short(a["text"], 24), short(b["text"], 24)),
                    [max(a["rect"][0], b["rect"][0]), max(a["rect"][1], b["rect"][1]), w, h], "%s+%s" % (a["text"], b["text"]))
    return out


def atspi_findings(nodes, surface):
    """Elements of `ui_tree` (brain_desk.Node, desktop px) outside the window's surface."""
    out = []
    sx, sy = surface["x"], surface["y"]
    frame = [sx, sy, surface["w"], surface["h"]]
    for n in nodes:
        if "frame" in n.role or n.w < 1 or n.h < 1:
            continue
        r = [n.x, n.y, n.w, n.h]
        if not contains(frame, r, SLACK + 1):
            out.append({"kind": "atspi-outside", "what": "%s «%s» %s, окно %s" % (n.role, short(n.name), r, [round(v) for v in frame]),
                        "rect": [n.x - sx, n.y - sy, n.w, n.h], "sig": "atspi-outside|%s|%s" % (n.role, n.name)})
    return out


# --- tests -----------------------------------------------------------------

def _probe(size=(400, 300), nodes=(), texts=(), min_size=(300, 200)):
    return {"size": list(size), "min_size": list(min_size), "scale": 1, "mode": "light",
            "nodes": [dict({"clickable": True, "role": "button", "label": "x", "key": "k%d" % i}, **n) for i, n in enumerate(nodes)],
            "texts": [dict({"size": 13, "alpha": 1, "clip": None}, **t) for t in texts]}


def _kinds(found):
    return sorted(f["kind"] for f in found)


def _test():
    assert _kinds(probe_findings(_probe())) == []
    assert _kinds(probe_findings(_probe(size=(280, 300)))) == ["below-min"]
    assert _kinds(probe_findings(_probe(min_size=(0, 0)))) == ["no-min"]
    # A button past the right edge, a zero one, an unnamed one.
    found = probe_findings(_probe(nodes=[{"rect": [380, 0, 40, 20]}, {"rect": [0, 0, 0, 20]}, {"rect": [0, 40, 20, 20], "label": " "}]))
    assert _kinds(found) == ["empty", "outside", "unnamed"], found
    # Overlap counts only when neither holds the other.
    assert _kinds(probe_findings(_probe(nodes=[{"rect": [0, 0, 50, 20]}, {"rect": [40, 0, 50, 20]}]))) == ["overlap"]
    assert _kinds(probe_findings(_probe(nodes=[{"rect": [0, 0, 100, 20]}, {"rect": [80, 2, 16, 16]}]))) == []
    assert _kinds(probe_findings(_probe(nodes=[{"rect": [0, 0, 50, 20]}, {"rect": [50, 0, 50, 20]}]))) == [], "touching edges"
    # Text past the window, text wider than its button, an ellipsized one.
    assert _kinds(probe_findings(_probe(texts=[{"text": "длинный", "rect": [350, 10, 80, 16]}]))) == ["text-cut"]
    assert _kinds(probe_findings(_probe(texts=[{"text": "длинный…", "rect": [350, 10, 80, 16]}]))) == []
    found = probe_findings(_probe(nodes=[{"rect": [0, 0, 60, 30]}], texts=[{"text": "Сохранить", "rect": [10, 8, 70, 16]}]))
    assert _kinds(found) == ["text-sticks-out"], found
    # A card drawn over a row: its words are not the row's.
    over = _probe(nodes=[{"rect": [0, 0, 100, 30]}], texts=[{"text": "План работ", "rect": [60, 8, 120, 16], "order": 5}])
    over["covers"] = [{"rect": [0, 4, 300, 26], "order": 4}]
    assert _kinds(probe_findings(over)) == []
    # A button's own plate does not excuse its text.
    own = _probe(nodes=[{"rect": [0, 0, 60, 30]}], texts=[{"text": "Сохранить", "rect": [10, 8, 70, 16], "order": 5}])
    own["covers"] = [{"rect": [0, 0, 60, 30], "order": 4}]
    assert _kinds(probe_findings(own)) == ["text-sticks-out"]
    # A row scrolled out of its list is not seen; one clipped by the list
    # inside the window is not cut by the window.
    assert _kinds(probe_findings(_probe(texts=[{"text": "строка", "rect": [10, 400, 60, 16]}]))) == []
    assert _kinds(probe_findings(_probe(texts=[{"text": "строка", "rect": [10, 10, 200, 16], "clip": [0, 0, 100, 300]}]))) == []
    # A field's long text is clipped by the field, not cut.
    assert _kinds(probe_findings(_probe(nodes=[{"rect": [0, 0, 400, 30], "role": "entry"}], texts=[{"text": "длинная строка", "rect": [5, 5, 900, 16], "clip": [0, 0, 400, 30]}]))) == []
    # Two lines on each other; one drawn twice is fine.
    assert _kinds(probe_findings(_probe(texts=[{"text": "Имя", "rect": [10, 10, 60, 16]}, {"text": "Размер", "rect": [30, 12, 60, 16]}]))) == ["text-overlap"]
    assert _kinds(probe_findings(_probe(texts=[{"text": "Имя", "rect": [10, 10, 60, 16]}, {"text": "Имя", "rect": [10, 10, 60, 16]}]))) == []
    # The last row of a list, cut by the list's clip above a footer, is not on the footer's words.
    assert _kinds(probe_findings(_probe(texts=[{"text": "17", "rect": [35, 425, 15, 14], "clip": [0, 36, 400, 394]},
                                               {"text": "Строка 1", "rect": [16, 435, 120, 14]}]))) == []
    # A card drawn over the lower one hides it.
    card = _probe(texts=[{"text": "Имя", "rect": [10, 10, 60, 16], "order": 1}, {"text": "Размер", "rect": [30, 12, 60, 16], "order": 3}])
    card["covers"] = [{"rect": [20, 0, 200, 50], "order": 2}]
    assert _kinds(probe_findings(card)) == []
    # The ignore hook leaves a text out.
    assert _kinds(probe_findings(_probe(texts=[{"text": "код", "rect": [350, 10, 80, 16]}]), [lambda t: t["text"] == "код"])) == []
    # The same flaw at another size has the same sig.
    a = probe_findings(_probe(size=(400, 300), nodes=[{"rect": [380, 0, 40, 20]}]))
    b = probe_findings(_probe(size=(390, 300), nodes=[{"rect": [370, 0, 40, 20]}]))
    assert a[0]["sig"] == b[0]["sig"]

    class N:
        def __init__(self, role, name, x, y, w, h):
            self.role, self.name, self.x, self.y, self.w, self.h = role, name, x, y, w, h
    surface = {"x": 100, "y": 50, "w": 400, "h": 300}
    assert [f["kind"] for f in atspi_findings([N("button", "a", 480, 60, 40, 20), N("button", "b", 110, 60, 40, 20), N("frame", "w", 0, 0, 900, 900)], surface)] == ["atspi-outside"]
    print("layout_audit: all tests passed")


if __name__ == "__main__":
    _test()

# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The gallery of `scripts/check-app-layouts`: `OUT/index.html` with every
frame by app, size, scale and theme, the frames with findings outlined, and
each finding's box drawn over the frame when it is opened. One static page,
no network: the data is inline, the frames are files beside it.
"""

import html
import json
import os

PAGE = """<!doctype html>
<html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Вёрстка приложений</title>
<style>
:root { --bg:#f5f5f7; --fg:#1d1d1f; --muted:#6e6e73; --card:#fff; --bad:#d70015; --known:#b25000; --line:#d2d2d7; }
@media (prefers-color-scheme: dark) { :root { --bg:#1c1c1e; --fg:#f5f5f7; --muted:#a1a1a6; --card:#2c2c2e; --bad:#ff6961; --known:#ffb340; --line:#3a3a3c; } }
body { margin:0; padding:16px; background:var(--bg); color:var(--fg); font:14px/1.4 system-ui, sans-serif; }
h1 { font-size:22px; margin:0 0 4px; } h2 { font-size:18px; margin:28px 0 8px; }
.muted { color:var(--muted); }
nav a { margin-right:12px; color:inherit; }
.scroll { overflow-x:auto; }
table { border-collapse:collapse; }
th, td { padding:4px; vertical-align:top; text-align:left; }
th { font-weight:600; font-size:12px; color:var(--muted); white-space:nowrap; }
.cell { display:block; width:200px; background:var(--card); border:2px solid var(--line); border-radius:6px; padding:3px; cursor:zoom-in; }
.cell.bad { border-color:var(--bad); } .cell.known { border-color:var(--known); }
.cell img { width:100%; height:120px; object-fit:contain; display:block; }
.cell small { display:block; font-size:11px; color:var(--muted); white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
.cell.bad small { color:var(--bad); } .cell.known small { color:var(--known); }
ul.f { margin:4px 0 0 18px; padding:0; } ul.f li { margin:2px 0; }
.k { color:var(--known); } .b { color:var(--bad); }
#view { position:fixed; inset:0; background:rgba(0,0,0,.8); display:none; overflow:auto; padding:16px; z-index:9; }
#view .wrap { position:relative; display:inline-block; background:#888; }
#view img { display:block; max-width:none; }
#view svg { position:absolute; inset:0; width:100%; height:100%; }
#view .info { color:#fff; margin:0 0 8px; max-width:900px; }
</style></head><body>
<h1>Вёрстка приложений NovaOS</h1>
<p class="muted">__SUMMARY__</p>
<nav>__NAV__</nav>
__BODY__
<div id="view" onclick="if(event.target===this)this.style.display='none'"><div class="info"></div><div class="wrap"><img alt=""><svg preserveAspectRatio="none"></svg></div></div>
<script>
const SHOTS = __DATA__;
function show(i) {
  const s = SHOTS[i], v = document.getElementById('view');
  v.querySelector('.info').innerHTML = '<b>' + s.title + '</b><br>' + s.findings.map(f => (f.known ? '[известное] ' : '') + f.label + ': ' + f.what.replace(/</g, '&lt;')).join('<br>');
  const img = v.querySelector('img'); img.src = s.png;
  const svg = v.querySelector('svg');
  svg.setAttribute('viewBox', '0 0 ' + s.body[0] + ' ' + s.body[1]);
  svg.innerHTML = s.findings.map(f => '<rect x="' + f.rect[0] + '" y="' + f.rect[1] + '" width="' + Math.max(f.rect[2], 2) + '" height="' + Math.max(f.rect[3], 2) + '" fill="none" stroke="' + (f.known ? '#ffb340' : '#ff2d55') + '" stroke-width="1.5" vector-effect="non-scaling-stroke"/>').join('');
  img.onload = () => { const z = Math.min(1, (innerWidth - 40) / img.naturalWidth); img.style.width = img.naturalWidth * z + 'px'; };
  v.style.display = 'block';
}
addEventListener('keydown', e => { if (e.key === 'Escape') document.getElementById('view').style.display = 'none'; });
</script>
</body></html>
"""


def write(out, shots, kinds, apps):
    """`shots`: dicts with app, title, size (label), scale, theme, png (path
    relative to out), body, findings (each kind, what, rect, known). `apps`:
    (key, title) in the order to show."""
    data = []
    for s in shots:
        data.append({"title": s["title"], "png": s["png"], "body": s["body"],
                     "findings": [dict(f, label=kinds.get(f["kind"], f["kind"])) for f in s["findings"]]})
    index = {id(s): i for i, s in enumerate(shots)}
    body, nav = [], []
    for key, title in apps:
        mine = [s for s in shots if s["app"] == key]
        if not mine:
            continue
        nav.append('<a href="#%s">%s</a>' % (key, html.escape(title)))
        cols = sorted({(s["scale"], s["theme"]) for s in mine}, key=lambda c: (c[0], c[1]))
        rows = []
        for s in mine:
            if s["size"] not in rows:
                rows.append(s["size"])
        bad = sum(1 for s in mine if any(not f["known"] for f in s["findings"]))
        body.append('<h2 id="%s">%s <span class="muted">— %d снимков, с находками %d</span></h2>' % (key, html.escape(title), len(mine), bad))
        body.append('<div class="scroll"><table><tr><th></th>%s</tr>' % "".join("<th>×%g · %s</th>" % (sc, "тёмная" if th == "dark" else "светлая") for sc, th in cols))
        for r in rows:
            cells = []
            for c in cols:
                s = next((x for x in mine if x["size"] == r and (x["scale"], x["theme"]) == c), None)
                if s is None:
                    cells.append("<td></td>")
                    continue
                new = [f for f in s["findings"] if not f["known"]]
                cls = "bad" if new else ("known" if s["findings"] else "")
                note = "; ".join(sorted({kinds.get(f["kind"], f["kind"]) for f in s["findings"]})) or "без находок"
                cells.append('<td><a class="cell %s" onclick="show(%d)" title="%s"><img loading="lazy" src="%s" alt=""><small>%s</small></a></td>'
                             % (cls, index[id(s)], html.escape(s["title"]), html.escape(s["png"]), html.escape(note)))
            body.append("<tr><th>%s</th>%s</tr>" % (html.escape(r), "".join(cells)))
        body.append("</table></div>")
        seen = {}
        for s in mine:
            for f in s["findings"]:
                seen.setdefault((f["sig"], bool(f["known"])), (f, []))[1].append("%s ×%g %s" % (s["size"], s["scale"], s["theme"]))
        if seen:
            items = []
            for f, where in seen.values():
                cls = "k" if f["known"] else "b"
                items.append('<li class="%s">%s%s: %s <span class="muted">(%d: %s)</span></li>' % (
                    cls, "[известное] " if f["known"] else "", html.escape(kinds.get(f["kind"], f["kind"])), html.escape(f["what"]),
                    len(where), html.escape(", ".join(where[:6]) + (" …" if len(where) > 6 else ""))))
            body.append('<ul class="f">%s</ul>' % "".join(items))
    total = sum(1 for s in shots if any(not f["known"] for f in s["findings"]))
    page = (PAGE.replace("__SUMMARY__", "%d снимков, %d с новыми находками; красная рамка — находка, оранжевая — известное. Щелчок открывает снимок с рамками находок." % (len(shots), total))
            .replace("__NAV__", "".join(nav)).replace("__BODY__", "\n".join(body))
            .replace("__DATA__", json.dumps(data, ensure_ascii=False).replace("</", "<\\/")))
    path = os.path.join(out, "index.html")
    with open(path, "w") as f:
        f.write(page)
    return path

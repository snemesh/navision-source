# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The report of `scripts/benchmark`: its JSON as Markdown tables, the
machine first, every number with what it means (`docs/BENCHMARK.md`).
Missing parts are left out; nothing here measures."""


def _v(x, digits=1):
    if x is None:
        return "—"
    if isinstance(x, float):
        return ("%%.%df" % digits) % x
    return str(x)


def _table(head, rows):
    out = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    out += ["| " + " | ".join(_v(c) for c in r) + " |" for r in rows]
    return out + [""]


def machine(m):
    lines = ["## Машина", ""]
    lines += _table(["", ""], [
        ["Коммит NovaOS", m.get("commit")], ["Дата", m.get("date")], ["CPU", "%s, %s потоков" % (m.get("cpu"), m.get("threads"))],
        ["Память", "%s ГБ" % m.get("memory_gb")], ["GPU", "; ".join(m.get("gpu") or [])], ["Mesa", m.get("mesa")],
        ["ОС, ядро", "%s, %s" % (m.get("os"), m.get("kernel"))], ["Нагрузка в начале / в конце", "%s / %s" % (m.get("load"), m.get("load_end"))],
        ["Игра на машине", m.get("game") or "нет"]])
    return lines


def startup(phases, title):
    if not phases:
        return []
    rows = phases.items() if isinstance(phases, dict) else phases
    return ["### " + title, ""] + _table(["этап", "мс от запуска"], [[k, v] for k, v in rows])


def footprint(fp):
    lines = ["## Копия NovaOS в простое (все процессы)", ""]
    rows = []
    for key, label in (("default", "по умолчанию (живые обои)"), ("still", "обои без движения")):
        r = fp.get(key) or {}
        if "error" in r:
            rows.append([label, "ошибка: " + r["error"][:80], "", "", "", ""])
            continue
        rows.append([label, r.get("pss_mb"), r.get("cpu_ms_s"), r.get("wakeups_s"), r.get("gpu_ms_s"),
                     ", ".join("%s %.0f" % (p["comm"], p["pss_mb"]) for p in (r.get("procs") or [])[:6])])
    lines += _table(["режим", "память PSS, МБ", "CPU, мс/с", "пробуждений/с", "GPU, мс/с", "процессы (МБ)"], rows)
    lines += startup(dict((fp.get("default") or {}).get("startup") or []), "Старт копии (свежие настройки)")
    return lines


def session(s):
    lines = ["## Сеанс на мониторе (только чтение /proc)", "", "Память процессов NovaOS: **%s МБ PSS** всего." % s.get("pss_mb"), ""]
    lines += _table(["процесс", "PSS, МБ", "RSS, МБ"], [[p["comm"], p["pss_mb"], p["rss_mb"]] for p in s.get("procs", [])[:15]])
    return lines + startup(s.get("startup"), "Последний старт компоновщика на мониторе")


def scenes(sc):
    lines = ["## Цена кадра по сценам (4K, медианы)", "", "GPU мс — время самой видеокарты (timer query); full — кадр целиком, "
             "incremental — ничего не изменилось, drift — шаг движения обоев.", ""]
    rows = []
    for name, passes in (sc.get("bench") or {}).items():
        rows.append([name] + [(passes.get(p) or {}).get("gpu_ms") for p in ("full", "incremental", "drift", "glass")])
    lines += _table(["сцена", "full", "incremental", "drift", "glass"], rows)
    rows = []
    for name, r in (sc.get("live") or {}).items():
        s = r.get("stats") or {}
        rows.append([name, s.get("frames"), s.get("wakeups"), s.get("cpu_percent"), (r.get("rss_kb") or 0) / 1024 or None])
    if rows:
        lines += ["За 5 с покоя:", ""] + _table(["сцена", "кадры", "пробуждения", "CPU гл. потока %", "RSS, МБ"], rows)
    return lines


def hitch(h):
    med = h.get("median") or {}
    names = sorted({k.split(".")[0] for k in med if not k.startswith("input.")})
    lines = ["## Плавность: hitch ms/s (Apple: < 5 хорошо, > 10 заметно)", ""]
    rows = [[n, med.get(n + ".comp.hitch_ms_per_s"), med.get(n + ".probe.hitch_ms_per_s"), med.get(n + ".comp.reshaded_mp"),
             med.get(n + ".probe.latency_p50_ms")] for n in names]
    lines += _table(["сценарий", "компоновщик", "клиент", "Мп/кадр", "клиент коммит→экран p50, мс"], rows)
    inp = {k[6:]: v for k, v in med.items() if k.startswith("input.")}
    if inp:
        lines += ["Событие → экран: " + ", ".join("%s %s" % kv for kv in sorted(inp.items())), ""]
    return lines


def launch(la):
    rows = []
    for name, part in (la.get("apps") or {}).items():
        d = part.get("direct") or {}
        rows.append([name, d.get("toplevel_ms"), d.get("first_frame_ms"), d.get("ready_ms"), part.get("skipped")])
    return ["## Запуск приложений (мс, медианы)", ""] + _table(["приложение", "окно известно", "первый кадр", "готово", ""], rows)


def compare(c):
    lines = ["## Сравнение с другими столами (headless, %s, один GPU)" % (c.get("meta") or {}).get("pixels"), ""]
    rows = []
    for _, r in (c.get("desktops") or {}).items():
        label = r["label"] + (" — %s" % r["version"] if r.get("version") else "")
        if "error" in r:
            rows.append([label, "ошибка: " + r["error"][:60]] + [""] * 9)
            continue
        i, p, pc = r.get("idle") or {}, r.get("probe") or {}, r.get("probe_cost") or {}
        rows.append([label, r.get("first_window_ms"), i.get("pss_mb"), i.get("cpu_ms_s"), i.get("wakeups_s"), i.get("gpu_ms_s"),
                     pc.get("cpu_ms_s"), pc.get("gpu_ms_s"), p.get("fps"), p.get("hitch_ms_per_s"), r.get("foot_first_frame_ms")])
    lines += _table(["стол", "первое окно, мс", "память, МБ", "покой CPU мс/с", "пробужд./с", "покой GPU мс/с",
                     "анимация CPU мс/с", "анимация GPU мс/с", "кадров/с клиента", "hitch клиента ms/s", "foot первый кадр, мс"], rows)
    if "weston" in (c.get("desktops") or {}):
        # Weston's headless backend ends a frame a refresh after its repaint
        # began and repaints the next one a refresh minus its repaint window
        # later: a client drawing on every frame callback gets ~40 frames
        # a second there, which is the backend's pacing, not the desktop's.
        lines += ["", "Weston headless сам ведёт кадры примерно в 40 Гц (конец кадра через период после начала отрисовки, "
                  "следующий — через период минус repaint window), поэтому его кадры/с и hitch клиента — свойство "
                  "headless-бэкенда, а не Weston на мониторе. У headless Weston нет ни одного wl_seat, а foot без "
                  "него не стартует — отсюда прочерк."]
    lines += ["", "Память, CPU и пробуждения — все процессы стола в его systemd-scope (композитор, оболочка, службы, "
              "которые поднимает его сессионная шина), без самой шины.", ""]
    return lines


def markdown(res):
    m = res.get("machine") or {}
    lines = ["# Бенчмарк NovaOS%s" % (" (быстрый прогон, не результат)" if res.get("quick") else ""), ""]
    lines += machine(m)
    for key, fn in (("session", session), ("footprint", footprint), ("scenes", scenes), ("hitch", hitch), ("launch", launch),
                    ("compare", compare)):
        if res.get(key):
            lines += fn(res[key])
    if res.get("start"):
        lines += startup(res["start"], "Старт headless nova-comp (медиана)")
    if res.get("frames"):
        lines += ["## Темп кадров глазами клиента", ""] + ["- %s = %s" % kv for kv in sorted(res["frames"]["metrics"].items())] + [""]
    return "\n".join(lines) + "\n"

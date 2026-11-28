# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Diagnostic clocks and process snapshots in current and archived frame reports."""

import re

GPU_TIMER = re.compile(r"gpu avg ([\d.]+) max ([\d.]+) ms")
SCENE_MARKS = re.compile(r"scene marked by \[([^\]]*)\]")


def compositor_count(run, scenario):
    """Total processes, with the sampling point explicit for old results."""
    start = run.get("scenarios", {}).get(scenario, {}).get("gpu_at_start", {})
    if "compositors" in start:
        return "%d (сценарий)" % start["compositors"]
    meta = run.get("meta", {})
    if "compositors" not in meta:
        return "—"
    when = {False: "до запуска headless", True: "начало live-прогона"}.get(meta.get("live"), "начало прогона")
    return "%d (%s)" % (meta["compositors"], when)


def gpu_programs(runs):
    names = set()
    for run in runs:
        names.update(run.get("meta", {}).get("gpu_neighbours", []))
        for scene in run.get("scenarios", {}).values():
            names.update(scene.get("gpu_at_start", {}).get("gpu_neighbours", []))
    return sorted(names)


def frame_context(scenarios, series):
    rows = []
    for name in scenarios:
        for batch, runs in series:
            for i, r in enumerate(runs, 1):
                scene = r.get("scenarios", {}).get(name, {})
                comp = scene.get("comp", {})
                if not comp.get("frames"):
                    continue
                number = r.get("meta", {}).get("run_number", i)
                full = str(comp.get("full", "—"))
                if comp.get("scene_marks"):
                    full += " (%s)" % comp["scene_marks"]
                cells = [name, "%s %d" % (batch, number), comp.get("render_avg_ms", "—"),
                         comp.get("gpu_avg_ms", "—"), comp.get("commit_to_screen_avg_ms", "—"),
                         "%s / %s" % (comp.get("late", "—"), comp.get("shown", "—")), compositor_count(r, name),
                         scene.get("gpu_busy_calm", {}).get("p90", "—"), full]
                rows.append("| " + " | ".join(map(str, cells)) + " |")
    if not rows:
        return []
    return ["", "| сценарий | прогон | render по часам avg, мс | GPU query avg, мс | коммит→показ avg, мс | "
            "поздних / показано | nova-comp всего | GPU в паузе p90, % | кадров сцены |",
            "|---|---|---|---|---|---|---|---|---|", *rows, "", "Время render_avg_ms измерено по часам и включает ожидание GPU. "
            "GPU query измеряет интервал на GPU, коммит→показ — время до показа на виртуальном выходе. "
            "Число процессов в начале сценария включает измеряемый компоновщик. Занятость GPU после сценария относится ко всей карте."]

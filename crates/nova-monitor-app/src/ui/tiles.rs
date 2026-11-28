// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Обзор»'s first row: the processor, the graphics, power and memory,
//! each a tile with a ring or a live chart and its few numbers; and what
//! needs the user's eye (a case opened, a drive nearly full), which the
//! header says.

use super::chart::{self, digest, Line};
use super::{look, Tab, View, D};
use crate::feed::MINUTE;
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::Snapshot;
use nova_paint::{Icon, PlateStyle};
use nova_words::{memory, size};

const RING: f32 = 132.0;

/// The line under the title.
pub(super) fn machine_line(s: &Snapshot, tab: Tab) -> String {
    let m = &s.machine;
    match tab {
        Tab::Overview => {
            let kernel = m.kernel.split('-').next().unwrap_or(&m.kernel);
            let vm = m.hypervisor.as_deref().map_or(String::new(), |h| format!(" · виртуальная машина {h}"));
            format!("{}{vm} · {} · ядро {} · работает {} · {}", m.host, m.os, kernel, words::span(s.uptime), words::processes(s.procs.count))
        }
        Tab::Processes => format!(
            "{} · {} · процессор {} · память {}",
            words::processes(s.procs.count),
            words::threads(s.procs.threads as usize),
            words::pct(s.cpu),
            memory(s.memory.used)
        ),
    }
}

/// What needs the user's eye: a title and a line under it.
pub(super) fn issues(s: &Snapshot) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if s.sensors.intrusion {
        out.push(("Сработал датчик вскрытия корпуса".into(), "плата сообщает об этом с загрузки".into()));
    }
    for t in s.sensors.temps.iter().filter(|t| t.celsius >= t.warn) {
        out.push((format!("{}: {}", t.name, words::celsius(t.celsius)), "горячо — проверь охлаждение".into()));
    }
    for d in &s.drives {
        let (used, cap) = d.writable();
        if cap > 0 && used as f64 / cap as f64 >= 0.9 {
            out.push((format!("{} почти заполнен", look::drive_name(d)), format!("свободно {}", size(cap.saturating_sub(used)))));
        }
    }
    if s.memory.pressure >= 0.10 {
        out.push(("Памяти не хватает".into(), format!("программы ждут память {} времени", words::pct(s.memory.pressure))));
    }
    out
}

/// A ring at (`x`, `y`) with a big figure and a word under it inside.
#[allow(clippy::too_many_arguments)] // a drawing step: where, what it shows and the measure; each is used once
fn ring(d: &mut D, tag: &str, x: f32, y: f32, share: f32, fill: look::Pair, figure: &str, word: &str, m: &mut dyn Measure) {
    let rect = RectF::new(x, y, RING, RING);
    let track = d.track();
    let key = digest((tag, (share * 1000.0) as u32), fill.iter().chain([&track]).flat_map(|c| [c.r, c.g, c.b, c.a]));
    d.pic(tag, key, rect, |w, _, k| chart::ring(w, k, share, fill[0], fill[1], track, 12.0));
    let (ink, ink2) = (d.ink(), d.ink2());
    let fs = d.ts(if figure.chars().count() > 6 { 22.0 } else { 30.0 }, 750, ink);
    let fw = m.text_width(figure, &fs);
    d.line(x + (RING - fw) / 2.0, y + RING / 2.0 - 26.0, 36.0, figure, fs);
    let ws = d.ts(12.0, 500, ink2);
    let ww = m.text_width(word, &ws);
    d.line(x + (RING - ww) / 2.0, y + RING / 2.0 + 10.0, 16.0, word, ws);
}

pub(super) fn cpu(d: &mut D, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let mm = &s.machine;
    let y = d.head(r, look::CPU, Icon::Cpu, "Процессор", &format!("{} · {}", mm.cpu_model, words::threads(mm.threads)), m);
    ring(d, "cpu-ring", r.x + 18.0, y + 2.0, s.cpu, look::CPU, &words::pct(s.cpu), "загрузка", m);
    let (fx, right) = (r.x + RING + 34.0, r.x + r.w - 20.0);
    let temp = s.sensors.cpu();
    let tc = temp.map(|t| look::temp(t.celsius, t.warn, t.crit));
    d.fact(fx, right, y + 14.0, "Температура", &temp.map_or("—".into(), |t| words::celsius(t.celsius)), tc, m);
    d.fact(fx, right, y + 42.0, "Частота", &s.ghz.map_or("—".into(), words::ghz), None, m);
    let load = s.load.map_or("—".into(), |l| l.iter().map(|x| nova_words::decimal(*x as f64, 1)).collect::<Vec<_>>().join(" · "));
    d.fact(fx, right, y + 70.0, "Очередь", &load, None, m);
    // One bar a thread.
    let n = s.threads.len().max(1);
    let area = RectF::new(r.x + 20.0, r.y + r.h - 74.0, r.w - 40.0, 36.0);
    let gap = if area.w / n as f32 > 8.0 { 3.0 } else { 1.5 };
    let bw = ((area.w - gap * (n - 1) as f32) / n as f32).max(1.0);
    let track = d.track();
    for (i, t) in s.threads.iter().enumerate() {
        let x = area.x + i as f32 * (bw + gap);
        d.fill("thr-t", RectF::new(x, area.y, bw, area.h), bw.min(4.0) / 2.0, track);
        let h = (area.h * t.clamp(0.0, 1.0)).max(2.0);
        d.plate("thr", RectF::new(x, area.y + area.h - h, bw, h), PlateStyle::fill(bw.min(4.0) / 2.0, look::CPU[0], look::CPU[1]));
    }
    let ink3 = d.ink3();
    let max = mm.cpu_max_ghz.map_or(String::new(), |g| format!(" · до {}", words::ghz(g)));
    let busy = s.threads.iter().filter(|t| **t > 0.5).count();
    let caption = format!("{}{max} · заняты больше чем наполовину: {busy}", words::threads(n));
    d.line_cut(area.x, area.y + area.h + 8.0, 18.0, &caption, area.w, d.ts(12.0, 450, ink3), m);
}

/// The graphics tile; `busy` is the eased share ([`crate::feed::GPU_EASE`]).
pub(super) fn gpu(d: &mut D, s: &Snapshot, busy: Option<f32>, r: RectF, m: &mut dyn Measure) {
    let Some(gp) = &s.gpu else {
        let y = d.head(r, look::GPU, Icon::Monitor, "Графика", "драйвер не говорит о загрузке", m);
        let ink2 = d.ink2();
        let say = "Видеокарты не видно в /sys/class/drm — или её драйвер не говорит, насколько она занята";
        d.wrap(r.x + 20.0, y + 10.0, r.w - 40.0, say, d.ts(13.0, 500, ink2), m);
        return;
    };
    if gp.hosted {
        let y = d.head(r, look::GPU, Icon::Monitor, "Графика", &format!("{} · виртуальная", gp.vendor), m);
        let ink2 = d.ink2();
        let say = "Это видеокарта виртуальной машины: её загрузку, частоту и температуру видит только хост";
        d.wrap(r.x + 20.0, y + 10.0, r.w - 40.0, say, d.ts(13.0, 500, ink2), m);
        return;
    }
    let y = d.head(r, look::GPU, Icon::Monitor, "Графика", &gp.vendor, m);
    ring(d, "gpu-ring", r.x + 18.0, y + 2.0, busy.unwrap_or(0.0), look::GPU, &busy.map_or("—".into(), words::pct), "занята", m);
    let (fx, right) = (r.x + RING + 34.0, r.x + r.w - 20.0);
    let temp = s.sensors.gpu();
    let tc = temp.map(|t| look::temp(t.celsius, t.warn, t.crit));
    d.fact(fx, right, y + 14.0, "Температура", &temp.map_or("—".into(), |t| words::celsius(t.celsius)), tc, m);
    d.fact(fx, right, y + 42.0, "Частота", &gp.clock.map_or("—".into(), |c| format!("{c} МГц")), None, m);
    d.fact(fx, right, y + 70.0, "Наибольшая", &gp.clock_max.map_or("—".into(), |c| format!("{c} МГц")), None, m);
    let (x, w) = (r.x + 20.0, r.w - 40.0);
    let by = r.y + r.h - 74.0;
    if let (Some(used), Some(total)) = (gp.vram_used, gp.vram_total) {
        d.fact(x, x + w, by, "Видеопамять", &format!("{} из {}", memory(used), memory(total)), None, m);
        d.bar(RectF::new(x, by + 26.0, w, 8.0), used as f32 / total.max(1) as f32, look::GPU);
    }
    if let (Some(used), Some(total)) = (gp.gtt_used, gp.gtt_total) {
        let ink3 = d.ink3();
        d.line_cut(x, by + 44.0, 18.0, &format!("общая память {} из {}", memory(used), memory(total)), w, d.ts(12.0, 450, ink3), m);
    }
}

pub(super) fn power(d: &mut D, v: &View, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let y = d.head(r, look::POWER, Icon::Bolt, "Энергия", "процессор, по счётчикам RAPL", m);
    let (ink, ink2) = (d.ink(), d.ink2());
    let Some(p) = s.power else {
        let say = match s.machine.hypervisor {
            Some(_) => "У виртуальной машины счётчиков энергии нет: расход видит только хост",
            None => "Счётчики энергии закрыты: их читает только root",
        };
        d.wrap(r.x + 20.0, y + 10.0, r.w - 40.0, say, d.ts(13.0, 500, ink2), m);
        return;
    };
    let big = words::watts_figure(p.package);
    let bs = d.ts(44.0, 750, ink);
    let bw = m.text_width(&big, &bs);
    d.line(r.x + 20.0, y, 56.0, big, bs);
    d.line(r.x + 26.0 + bw, y + 14.0, 36.0, "Вт", d.ts(18.0, 600, ink2));
    if let Some(peak) = v.feed.peak_power() {
        d.line_right(r.x + r.w - 20.0, y + 18.0, 20.0, &format!("пик {} за минуту", words::watts(peak)), d.ts(12.0, 500, ink2), m);
    }
    let chart = RectF::new(r.x + 20.0, y + 62.0, r.w - 40.0, 86.0);
    let hi = (v.feed.power.max() * 1.15).max(20.0);
    let line = Line::new(v.feed.power.values(), MINUTE, hi, look::POWER);
    let key = digest(("power", MINUTE), line.values.iter().copied().chain([hi]));
    d.pic("power-chart", key, chart, |w, h, k| chart::area(w, h, k, &[line]));
    let fy = r.y + r.h - 64.0;
    let right = r.x + r.w - 20.0;
    match p.cores {
        Some(c) => {
            d.fact(r.x + 20.0, right, fy, "Ядра", &words::watts(c), None, m);
            d.fact(r.x + 20.0, right, fy + 24.0, "Кэш, память и шина", &words::watts((p.package - c).max(0.0)), None, m);
        }
        None => d.fact(r.x + 20.0, right, fy, "Весь процессор", &words::watts(p.package), None, m),
    }
}

pub(super) fn mem(d: &mut D, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let mm = &s.memory;
    let y = d.head(r, look::MEMORY, Icon::Ram, "Память", &format!("всего {}", memory(mm.total)), m);
    let share = if mm.total > 0 { mm.used as f32 / mm.total as f32 } else { 0.0 };
    ring(d, "mem-ring", r.x + 18.0, y + 2.0, share, look::MEMORY, &memory(mm.used), "занято", m);
    let (fx, right) = (r.x + RING + 34.0, r.x + r.w - 20.0);
    d.fact(fx, right, y + 14.0, "Программы", &memory(mm.used), None, m);
    d.fact(fx, right, y + 42.0, "Кэш файлов", &memory(mm.cache), None, m);
    d.fact(fx, right, y + 70.0, "Доступно", &memory(mm.available), Some(look::MEMORY[1]), m);
    let (x, w) = (r.x + 20.0, r.w - 40.0);
    let by = r.y + r.h - 74.0;
    if mm.swap_total > 0 {
        d.fact(x, x + w, by, "Подкачка", &format!("{} из {}", memory(mm.swap_used), memory(mm.swap_total)), None, m);
        d.bar(RectF::new(x, by + 26.0, w, 8.0), mm.swap_used as f32 / mm.swap_total as f32, look::MEMORY);
    } else {
        d.fact(x, x + w, by, "Подкачка", "нет", None, m);
    }
    let ink3 = d.ink3();
    d.line_cut(x, by + 44.0, 18.0, &format!("давление памяти {}", words::pct(mm.pressure)), w, d.ts(12.0, 450, ink3), m);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_monitor::hwmon::{Sensor, SensorKind};

    #[test]
    fn what_needs_an_eye_is_said() {
        let mut s = Snapshot::default();
        assert!(issues(&s).is_empty());
        s.sensors.intrusion = true;
        s.sensors.temps.push(Sensor { kind: SensorKind::Cpu, name: "Процессор".into(), device: String::new(), celsius: 91.0, warn: 85.0, crit: 95.0 });
        let found = issues(&s);
        assert_eq!(found.len(), 2);
        assert!(found[1].0.contains("91 °C"), "{found:?}");
    }

    #[test]
    fn the_machine_in_a_line() {
        let mut s = Snapshot::default();
        s.machine.host = "build-node".into();
        s.machine.kernel = "7.0.0-38-generic".into();
        s.uptime = 3 * 86_400 + 3600;
        let line = machine_line(&s, Tab::Overview);
        assert!(line.starts_with("build-node") && line.contains("ядро 7.0.0") && line.contains("3 д 1 ч"), "{line}");
        assert!(machine_line(&s, Tab::Processes).contains("процессор"));
    }
}

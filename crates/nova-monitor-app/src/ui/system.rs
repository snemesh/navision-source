// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Обзор»'s tiles of the machine as a whole: the load chart of the last
//! two minutes, the temperatures and fans, the network, and the drives
//! with the space left on each.

use super::chart::{self, digest, Line};
use super::{look, View, D};
use crate::feed::{LONG, MINUTE};
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::disks::DriveKind;
use nova_monitor::Snapshot;
use nova_paint::Icon;
use nova_theme::Color;
use nova_words::{rate, size};

/// A drive's line and its bar under it.
const DRIVE_H: f32 = 46.0;

/// A legend entry: a dot, a word and a value; returns its width.
fn legend(d: &mut D, right: f32, y: f32, color: Color, label: &str, value: &str, m: &mut dyn Measure) -> f32 {
    let (ink, ink2) = (d.ink(), d.ink2());
    let vw = d.line_right(right, y, 18.0, value, d.ts(12.0, 650, ink), m);
    let ls = d.ts(12.0, 450, ink2);
    let lw = m.text_width(label, &ls);
    d.line(right - vw - 6.0 - lw, y, 18.0, label, ls);
    let x = right - vw - lw - 22.0;
    d.fill("legend", RectF::new(x, y + 5.0, 8.0, 8.0), 4.0, color);
    vw + lw + 30.0
}

pub(super) fn load(d: &mut D, v: &View, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let ink = d.ink();
    d.line(r.x + 22.0, r.y + 18.0, 22.0, "Нагрузка и температура", d.ts(15.0, 650, ink));
    let ink2 = d.ink2();
    d.line(r.x + 22.0, r.y + 40.0, 18.0, "последние две минуты", d.ts(12.0, 450, ink2));
    let mut right = r.x + r.w - 22.0;
    if let Some(t) = s.sensors.cpu() {
        right -= legend(d, right, r.y + 22.0, look::TEMP[1], "Температура ЦП", &words::celsius(t.celsius), m);
    }
    right -= legend(d, right, r.y + 22.0, look::GPU[1], "Графика", &v.feed.gpu_busy.map_or("—".into(), words::pct), m);
    legend(d, right, r.y + 22.0, look::CPU[1], "Процессор", &words::pct(s.cpu), m);
    let area = RectF::new(r.x + 58.0, r.y + 76.0, r.w - 116.0, r.h - 120.0);
    let (rule, ink3) = (d.rule(), d.ink3());
    let small = d.ts(11.0, 500, ink3);
    for i in 0..5 {
        let y = area.y + area.h * i as f32 / 4.0;
        d.fill("grid", RectF::new(area.x, y, area.w, 1.0), 0.5, rule);
        d.line_right(area.x - 10.0, y - 9.0, 18.0, &format!("{} %", 100 - i * 25), small, m);
        d.line(area.x + area.w + 10.0, y - 9.0, 18.0, format!("{}°", 100 - i * 20), small);
    }
    for (i, label) in ["−2 мин", "−1 мин", "сейчас"].iter().enumerate() {
        let x = area.x + area.w * i as f32 / 2.0;
        let w = m.text_width(label, &small);
        d.line(x - w * i as f32 / 2.0, area.y + area.h + 8.0, 18.0, *label, small);
    }
    let cpu = Line::new(v.feed.cpu.values(), LONG, 1.0, look::CPU);
    let gpu = Line { width: 1.6, ..Line::new(v.feed.gpu.values(), LONG, 1.0, look::GPU) };
    let temp = Line { lo: 20.0, hi: 100.0, fill: None, dashed: true, width: 1.6, ..Line::new(v.feed.temp.values(), LONG, 1.0, look::TEMP) };
    let lines = [gpu, cpu, temp];
    let key = digest("load", lines.iter().flat_map(|l| l.values.iter().copied().chain([f32::NAN])));
    d.pic("load-chart", key, area, |w, h, k| chart::area(w, h, k, &lines));
}

pub(super) fn temps(d: &mut D, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let sensors = &s.sensors;
    let y = d.head(r, look::TEMP, Icon::Thermo, "Температуры", &nova_words::count(sensors.temps.len(), ["датчик", "датчика", "датчиков"]), m);
    let fans_h = if sensors.fans.is_empty() { 0.0 } else { 96.0 };
    let room = ((r.y + r.h - 16.0 - fans_h - y) / 26.0).floor().max(0.0) as usize;
    let (x, right) = (r.x + 22.0, r.x + r.w - 22.0);
    let track = d.track();
    if sensors.temps.is_empty() {
        let ink2 = d.ink2();
        let say = match s.machine.hypervisor {
            Some(_) => "У виртуальной машины датчиков температуры нет: нагрев видит только хост",
            None => "Машина не отдаёт ни одного датчика температуры: так бывает в виртуальной машине или без модуля hwmon платы",
        };
        d.wrap(x, y + 10.0, right - x, say, d.ts(13.0, 500, ink2), m);
    }
    for (i, t) in sensors.temps.iter().take(room).enumerate() {
        let ty = y + i as f32 * 26.0;
        let c = look::temp(t.celsius, t.warn, t.crit);
        let (ink, ink2) = (d.ink(), d.ink2());
        let vw = d.line_right(right, ty, 22.0, &format!("{}°", t.celsius.round() as i64), d.ts(13.0, 650, ink), m);
        let bar_w = (r.w * 0.28).min(120.0);
        let bx = right - vw - 12.0 - bar_w;
        d.fill("t-track", RectF::new(bx, ty + 9.0, bar_w, 4.0), 2.0, track);
        d.fill("t-bar", RectF::new(bx, ty + 9.0, (bar_w * (t.celsius / t.crit.max(1.0)).clamp(0.02, 1.0)).max(4.0), 4.0), 2.0, c);
        d.line_cut(x, ty, 22.0, &t.name, bx - x - 10.0, d.ts(13.0, 450, ink2), m);
    }
    if sensors.fans.is_empty() {
        return;
    }
    let fy = r.y + r.h - fans_h;
    let ink3 = d.ink3();
    d.icon(RectF::new(x, fy + 2.0, 14.0, 14.0), Icon::Fan, ink3);
    d.line(x + 20.0, fy, 18.0, "Вентиляторы, об/мин", d.ts(12.0, 500, ink3));
    let n = sensors.fans.len().min(((r.w - 44.0) / 72.0).floor().max(1.0) as usize);
    let cw = (r.w - 44.0 - 8.0 * (n - 1) as f32) / n as f32;
    for (i, f) in sensors.fans.iter().take(n).enumerate() {
        let c = RectF::new(x + i as f32 * (cw + 8.0), fy + 26.0, cw, 52.0);
        d.fill("fan", c, 12.0, track);
        let (ink, ink2) = (d.ink(), d.ink2());
        d.line_cut(c.x + 10.0, c.y + 6.0, 22.0, &words::rpm(f.rpm), cw - 16.0, d.ts(15.0, 700, ink), m);
        d.line_cut(c.x + 10.0, c.y + 28.0, 16.0, &f.name, cw - 16.0, d.ts(11.0, 450, ink2), m);
    }
}

fn kind_icon(k: DriveKind) -> (Icon, &'static str) {
    match k {
        DriveKind::Nvme => (Icon::Nvme, "NVMe"),
        DriveKind::Ssd => (Icon::Ssd, "SSD"),
        DriveKind::Hdd => (Icon::Hdd, "HDD"),
        DriveKind::Usb => (Icon::Usb, "USB"),
    }
}

/// The drives, a line each: its name and kind, the space left (amber
/// when it is nearly full) and a bar of how full it is; what is read and
/// written now in the head. Those that do not fit are counted.
pub(super) fn disks(d: &mut D, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let total: u64 = s.drives.iter().map(|d| d.size).sum();
    let sub = format!("{} · {}", nova_words::count(s.drives.len(), ["диск", "диска", "дисков"]), size(total));
    let y = d.head(r, look::DISK, Icon::Server, "Диски", &sub, m);
    let (rd, wr): (f64, f64) = s.drives.iter().fold((0.0, 0.0), |a, d| (a.0 + d.read, a.1 + d.write));
    let (ink, ink2, ink3) = (d.ink(), d.ink2(), d.ink3());
    let (x, right) = (r.x + 22.0, r.x + r.w - 22.0);
    d.line_right(right, r.y + 24.0, 20.0, &format!("чтение {} · запись {}", rate(rd), rate(wr)), d.ts(12.0, 500, ink2), m);
    let room = (((r.y + r.h - 14.0) - y) / DRIVE_H).floor().max(1.0) as usize;
    let shown = if s.drives.len() > room { room - 1 } else { room };
    for (i, drive) in s.drives.iter().take(shown).enumerate() {
        let dy = y + i as f32 * DRIVE_H;
        let (used, cap) = (drive.used(), drive.capacity());
        let share = if cap > 0 { used as f32 / cap as f32 } else { 0.0 };
        let fill = look::fullness(share);
        let (icon, kind) = kind_icon(drive.kind);
        d.icon(RectF::new(x, dy + 2.0, 16.0, 16.0), icon, look::DISK[1]);
        let left = if cap > 0 { format!("свободно {}", size(cap.saturating_sub(used))) } else { size(drive.size) };
        let tint = (share >= 0.9).then_some(look::WARN);
        let vw = d.line_right(right, dy, 20.0, &left, d.ts(13.0, 650, tint.map_or(ink, |c| d.hue(c))), m);
        let name = format!("{} · {kind} {}", look::drive_name(drive), size(drive.size));
        d.line_cut(x + 24.0, dy, 20.0, &name, right - vw - 12.0 - x - 24.0, d.ts(13.0, 500, ink2), m);
        d.bar(RectF::new(x, dy + 26.0, right - x, 6.0), share, fill);
    }
    if shown < s.drives.len() {
        let more = format!("и ещё {}", nova_words::count(s.drives.len() - shown, ["диск", "диска", "дисков"]));
        d.line(x, y + shown as f32 * DRIVE_H, 20.0, more, d.ts(12.0, 500, ink3));
    }
    if s.drives.is_empty() {
        d.line(x, y, 20.0, "Дисков не видно в /sys/block", d.ts(13.0, 500, ink2));
    }
}

/// The network tile in `r`.
pub(super) fn net(d: &mut D, v: &View, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let main = s.links.iter().find(|l| l.main).or(s.links.first());
    let sub = main.map_or_else(
        || "нет адаптеров".to_string(),
        |l| format!("{} {}{}", if l.wireless { "Wi‑Fi" } else { "Кабель" }, l.name, l.address.as_ref().map_or(String::new(), |a| format!(" · {a}"))),
    );
    let y = d.head(r, look::NET, if main.is_some_and(|l| l.wireless) { Icon::Wifi } else { Icon::Globe }, "Сеть", &sub, m);
    let Some(l) = main else { return };
    let ink = d.ink();
    let half = (r.w - 44.0 - 12.0) / 2.0;
    for (j, (word, now, c)) in [("↓ загрузка", l.down, look::NET[1]), ("↑ отдача", l.up_rate, look::UP[1])].into_iter().enumerate() {
        let x = r.x + 22.0 + j as f32 * (half + 12.0);
        d.line(x, y, 16.0, word, d.ts(12.0, 500, d.hue(c)));
        d.line_cut(x, y + 16.0, 30.0, &rate(now), half, d.ts(22.0, 750, ink), m);
    }
    // The chart takes what the facts under it leave: the tile is as tall as its row.
    let others = s.links.iter().filter(|o| o.name != l.name).take(2).count();
    let facts_h = 14.0 + (2 + others) as f32 * 26.0 + 16.0;
    let area = RectF::new(r.x + 22.0, y + 58.0, r.w - 44.0, (r.y + r.h - facts_h - y - 58.0).max(40.0));
    let hi = (v.feed.down.max().max(v.feed.up.max()) * 1.2).max(64_000.0);
    let down = Line::new(v.feed.down.values(), MINUTE, hi, look::NET);
    let up = Line { width: 1.6, ..Line::new(v.feed.up.values(), MINUTE, hi, look::UP) };
    let lines = [down, up];
    let key = digest("net", lines.iter().flat_map(|l| l.values.iter().copied().chain([f32::NAN])).chain([hi]));
    d.pic("net-chart", key, area, |w, h, k| chart::area(w, h, k, &lines));
    let (x, right) = (r.x + 22.0, r.x + r.w - 22.0);
    let fy = area.y + area.h + 14.0;
    d.fact(x, right, fy, "С загрузки", &format!("↓ {} · ↑ {}", size(l.received), size(l.sent)), None, m);
    d.fact(x, right, fy + 26.0, "Потеряно пакетов", &l.dropped.to_string(), None, m);
    for (i, other) in s.links.iter().filter(|o| o.name != l.name).take(2).enumerate() {
        let state = if other.up { other.address.clone().unwrap_or_else(|| "подключён".into()) } else { "не подключён".into() };
        let what = if other.wireless { "Wi‑Fi" } else { "Кабель" };
        d.fact(x, right, fy + 52.0 + i as f32 * 26.0, &format!("{what} {}", other.name), &state, None, m);
    }
}

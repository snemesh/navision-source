// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a widget says, from the window's [`Feed`]: a title and a figure in
//! its corner, the big reading (a ring or a figure), the chart under it and
//! a list. Pure: the painter decides how much of it a size shows (S the
//! reading, M with the chart or list beside it, L all of it).

use crate::feed::{Feed, LONG, MINUTE};
use crate::ui::chart::Line;
use crate::ui::look::{self, Pair};
use crate::words;
use nova_monitor::Snapshot;
use nova_theme::Color;
use nova_words::{memory, rate};

use super::layout::Kind;

#[derive(Debug, Clone, PartialEq)]
pub enum Hero {
    /// A share in a ring, its figure and a word inside.
    Ring { share: f32, figure: String, word: &'static str, colors: Pair },
    /// A big figure and its unit.
    Figure { value: String, unit: String, colors: Pair },
    /// Nothing to show, and why.
    Missing(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    /// A bar under or beside it, 0..=1.
    pub share: Option<f32>,
    pub color: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub title: &'static str,
    pub corner: String,
    pub corner_color: Option<Color>,
    pub hero: Hero,
    pub chart: Vec<Line>,
    pub rows: Vec<Row>,
}

impl Card {
    fn new(kind: Kind, hero: Hero) -> Card {
        Card { title: kind.name(), corner: String::new(), corner_color: None, hero, chart: Vec::new(), rows: Vec::new() }
    }
}

/// The card of `kind`; `None` until the first reading.
pub fn of(kind: Kind, feed: &Feed) -> Option<Card> {
    let s = feed.snap.as_ref()?;
    Some(match kind {
        Kind::Cpu => cpu(s, feed),
        Kind::Gpu => gpu(s, feed),
        Kind::Power => power(s, feed),
        Kind::Memory => mem(s, feed),
        Kind::Net => net(s, feed),
        Kind::Temps => temps(s),
        Kind::Busiest => busiest(s, feed),
        Kind::Disks => disks(s),
        Kind::Journal => journal(feed),
        // Drawn their own way (`super::vivid`).
        _ => return None,
    })
}

fn temp_corner(c: &mut Card, t: Option<&nova_monitor::hwmon::Sensor>) {
    if let Some(t) = t {
        c.corner = format!("{}°", t.celsius.round() as i64);
        c.corner_color = Some(look::temp(t.celsius, t.warn, t.crit));
    }
}

fn cpu(s: &Snapshot, feed: &Feed) -> Card {
    let mut c = Card::new(Kind::Cpu, Hero::Ring { share: s.cpu, figure: words::pct(s.cpu), word: "загрузка", colors: look::CPU });
    temp_corner(&mut c, s.sensors.cpu());
    c.chart.push(Line::new(feed.cpu.values(), LONG, 1.0, look::CPU));
    c.rows.push(Row { label: "Частота".into(), value: s.ghz.map_or("—".into(), words::ghz), share: None, color: look::CPU[1] });
    let load = s.load.map_or("—".into(), |l| l.iter().map(|x| nova_words::decimal(*x as f64, 1)).collect::<Vec<_>>().join(" · "));
    c.rows.push(Row { label: "Очередь".into(), value: load, share: None, color: look::CPU[1] });
    let busy = s.threads.iter().filter(|t| **t > 0.5).count();
    c.rows.push(Row { label: words::threads(s.threads.len()), value: format!("заняты: {busy}"), share: None, color: look::CPU[1] });
    c
}

fn gpu(s: &Snapshot, feed: &Feed) -> Card {
    let Some(g) = &s.gpu else { return Card::new(Kind::Gpu, Hero::Missing("драйвер не говорит о загрузке".into())) };
    if g.hosted {
        return Card::new(Kind::Gpu, Hero::Missing(format!("{}: загрузку видит хост", g.vendor)));
    }
    let busy = feed.gpu_busy;
    let hero = Hero::Ring { share: busy.unwrap_or(0.0), figure: busy.map_or("—".into(), words::pct), word: "занята", colors: look::GPU };
    let mut c = Card::new(Kind::Gpu, hero);
    temp_corner(&mut c, s.sensors.gpu());
    c.chart.push(Line::new(feed.gpu.values(), LONG, 1.0, look::GPU));
    c.rows.push(Row { label: "Частота".into(), value: g.clock.map_or("—".into(), |v| format!("{v} МГц")), share: None, color: look::GPU[1] });
    if let (Some(used), Some(total)) = (g.vram_used, g.vram_total) {
        let share = used as f32 / total.max(1) as f32;
        c.rows.push(Row { label: "Видеопамять".into(), value: format!("{} из {}", memory(used), memory(total)), share: Some(share), color: look::GPU[1] });
    }
    c
}

fn power(s: &Snapshot, feed: &Feed) -> Card {
    let Some(p) = s.power else {
        let say = if s.machine.hypervisor.is_some() { "расход видит только хост" } else { "счётчики энергии читает только root" };
        return Card::new(Kind::Power, Hero::Missing(say.into()));
    };
    let mut c = Card::new(Kind::Power, Hero::Figure { value: words::watts_figure(p.package), unit: "Вт".into(), colors: look::POWER });
    if let Some(peak) = feed.peak_power() {
        c.corner = format!("пик {}", words::watts(peak));
    }
    let hi = (feed.power.max() * 1.15).max(20.0);
    c.chart.push(Line::new(feed.power.values(), MINUTE, hi, look::POWER));
    if let Some(cores) = p.cores {
        c.rows.push(Row { label: "Ядра".into(), value: words::watts(cores), share: None, color: look::POWER[1] });
        c.rows.push(Row { label: "Кэш, память и шина".into(), value: words::watts((p.package - cores).max(0.0)), share: None, color: look::POWER[1] });
    }
    c
}

fn mem(s: &Snapshot, feed: &Feed) -> Card {
    let m = &s.memory;
    let share = if m.total > 0 { m.used as f32 / m.total as f32 } else { 0.0 };
    let mut c = Card::new(Kind::Memory, Hero::Ring { share, figure: memory(m.used), word: "занято", colors: look::MEMORY });
    c.corner = memory(m.total);
    c.chart.push(Line::new(feed.memory.values(), MINUTE, 1.0, look::MEMORY));
    c.rows.push(Row { label: "Кэш файлов".into(), value: memory(m.cache), share: None, color: look::MEMORY[1] });
    c.rows.push(Row { label: "Доступно".into(), value: memory(m.available), share: None, color: look::MEMORY[1] });
    let swap = if m.swap_total == 0 { "нет".to_string() } else { format!("{} из {}", memory(m.swap_used), memory(m.swap_total)) };
    c.rows.push(Row { label: "Подкачка".into(), value: swap, share: None, color: look::MEMORY[1] });
    c
}

fn net(s: &Snapshot, feed: &Feed) -> Card {
    let Some(l) = s.links.iter().find(|l| l.main).or(s.links.first()) else { return Card::new(Kind::Net, Hero::Missing("нет адаптеров".into())) };
    let mut c = Card::new(Kind::Net, Hero::Figure { value: rate(l.down), unit: "↓ загрузка".into(), colors: look::NET });
    c.corner = l.address.clone().unwrap_or_else(|| l.name.clone());
    let hi = (feed.down.max().max(feed.up.max()) * 1.2).max(64_000.0);
    c.chart.push(Line::new(feed.down.values(), MINUTE, hi, look::NET));
    c.chart.push(Line { width: 1.6, ..Line::new(feed.up.values(), MINUTE, hi, look::UP) });
    c.rows.push(Row { label: "↑ отдача".into(), value: rate(l.up_rate), share: None, color: look::UP[1] });
    c.rows.push(Row { label: if l.wireless { "Wi‑Fi".into() } else { "Кабель".into() }, value: l.name.clone(), share: None, color: look::NET[1] });
    c
}

fn temps(s: &Snapshot) -> Card {
    let hot = s.sensors.temps.iter().max_by(|a, b| a.celsius.total_cmp(&b.celsius));
    let Some(h) = hot else { return Card::new(Kind::Temps, Hero::Missing("машина не отдаёт датчиков".into())) };
    let colors = [look::temp(h.celsius, h.warn, h.crit), look::temp(h.celsius, h.warn, h.crit)];
    let mut c = Card::new(Kind::Temps, Hero::Figure { value: format!("{}°", h.celsius.round() as i64), unit: h.name.clone(), colors });
    c.corner = nova_words::count(s.sensors.temps.len(), ["датчик", "датчика", "датчиков"]);
    for t in &s.sensors.temps {
        let color = look::temp(t.celsius, t.warn, t.crit);
        let share = Some((t.celsius / t.crit.max(1.0)).clamp(0.02, 1.0));
        c.rows.push(Row { label: t.name.clone(), value: format!("{}°", t.celsius.round() as i64), share, color });
    }
    c
}

fn busiest(s: &Snapshot, feed: &Feed) -> Card {
    let mut top: Vec<&nova_monitor::procs::Group> = s.procs.groups.iter().collect();
    top.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    let Some(first) = top.first() else { return Card::new(Kind::Busiest, Hero::Missing("читаю процессы…".into())) };
    let colors = look::kind(first.kind);
    let mut c = Card::new(Kind::Busiest, Hero::Figure { value: words::fine_pct(first.cpu), unit: first.name.clone(), colors });
    c.corner = words::processes(s.procs.count);
    if let Some(h) = feed.groups.get(&first.key) {
        c.chart.push(Line::new(h.values(), MINUTE, h.max().max(0.02) * 1.15, colors));
    }
    for g in top.iter().take(6) {
        c.rows.push(Row { label: g.name.clone(), value: words::fine_pct(g.cpu), share: Some(g.cpu.clamp(0.0, 1.0)), color: look::kind(g.kind)[1] });
    }
    c
}

fn disks(s: &Snapshot) -> Card {
    let (read, write): (f64, f64) = s.drives.iter().fold((0.0, 0.0), |(r, w), d| (r + d.read, w + d.write));
    let main = s.drives.iter().find(|d| d.mounts.iter().any(|m| m.path == "/")).or(s.drives.first());
    let Some(main) = main else { return Card::new(Kind::Disks, Hero::Missing("дисков не видно".into())) };
    let (used, cap) = main.writable();
    let free = cap.saturating_sub(used);
    let share = if cap > 0 { used as f32 / cap as f32 } else { 0.0 };
    let hero = Hero::Ring { share, figure: nova_words::size(free), word: "свободно", colors: look::fullness(share) };
    let mut c = Card::new(Kind::Disks, hero);
    c.corner = format!("↓ {} · ↑ {}", rate(read), rate(write));
    for d in s.drives.iter().filter(|d| d.writable().1 > 0) {
        let (u, t) = d.writable();
        let sh = u as f32 / t as f32;
        let label = d.main_mount().map_or_else(|| look::drive_name(d), |m| m.path.clone());
        c.rows.push(Row { label, value: format!("свободно {}", nova_words::size(t - u.min(t))), share: Some(sh), color: look::fullness(sh)[1] });
    }
    c
}

fn journal(feed: &Feed) -> Card {
    let Some(j) = &feed.journal else {
        let why = feed.journal_error.clone().unwrap_or_else(|| "читаю журнал…".into());
        return Card::new(Kind::Journal, Hero::Missing(why));
    };
    let colors = if j.errors > 0 { [look::BAD, look::BAD] } else { [look::OK, look::OK] };
    let unit = nova_words::plural(j.errors, ["ошибка", "ошибки", "ошибок"]).to_string();
    let mut c = Card::new(Kind::Journal, Hero::Figure { value: j.errors.to_string(), unit: format!("{unit} за сутки"), colors });
    c.corner = nova_words::count(j.warnings, ["предупреждение", "предупреждения", "предупреждений"]);
    c.corner_color = (j.warnings > 0).then_some(look::WARN);
    for e in j.latest.iter().take(5) {
        let color = if e.error() { look::BAD } else { look::WARN };
        c.rows.push(Row { label: e.source.clone(), value: e.message.clone(), share: None, color });
    }
    if c.rows.is_empty() {
        c.rows.push(Row { label: "За сутки тихо".into(), value: "всё в порядке".into(), share: None, color: look::OK });
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_card_before_the_first_reading_and_one_for_every_kind_after() {
        let mut feed = Feed::default();
        assert!(of(Kind::Cpu, &feed).is_none());
        feed.take(Snapshot::default());
        for k in Kind::ALL.into_iter().filter(|k| !k.vivid()) {
            let c = of(k, &feed).expect("a card");
            assert_eq!(c.title, k.name());
        }
        assert!(matches!(of(Kind::Power, &feed).unwrap().hero, Hero::Missing(_)), "no RAPL: says why");
        assert!(matches!(of(Kind::Cpu, &feed).unwrap().hero, Hero::Ring { .. }));
        assert!(of(Kind::Pulse, &feed).is_none(), "a bright one has no card");
    }
}

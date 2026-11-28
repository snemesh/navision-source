// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Процессы»: who takes the machine now. Its top is the agents at work,
//! the minute of processor stacked by the busiest programs and memory by
//! program in a ring; under it every program, filtered by kind and sorted
//! by what it takes, each row with its minute of processor and, opened,
//! its processes. The chosen program's card (`detail`) sits beside the list.
//! On a screen of its own the top and the card stay, and the list scrolls
//! in its tile down to the screen's bottom.

use super::chart::{self, digest};
use super::lists::{avatar, group_sub, spark};
use super::{columns, detail, g, look, Act, Laid, Sort, View, D};
use crate::feed::MINUTE;
use crate::words;
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_monitor::procs::{Group, Kind};
use nova_monitor::Snapshot;
use nova_paint::Icon;
use nova_theme::Color;
use nova_words::{memory, rate};

const HERO_H: f32 = 270.0;
const ROW_H: f32 = 50.0;
const SUB_H: f32 = 28.0;
const CARD_W: f32 = 420.0;
/// The most processes an opened program lists.
const SUB_MAX: usize = 40;

const KINDS: [Kind; 4] = [Kind::Agent, Kind::App, Kind::Nova, Kind::System];

/// A program too quiet to list unless asked: under 0.1 % of the processor and 64 MiB.
pub(super) fn quiet(g: &Group) -> bool {
    g.cpu < 0.001 && g.rss < 64 << 20 && g.kind != Kind::Agent
}

/// The programs the list shows, in its order; how many quiet ones it folded.
pub(super) fn listed<'a>(s: &'a Snapshot, v: &View) -> (Vec<&'a Group>, usize) {
    let mut all: Vec<&Group> = s.procs.groups.iter().filter(|g| v.filter.is_none_or(|k| g.kind == k)).collect();
    match v.sort {
        Sort::Cpu => all.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| b.rss.cmp(&a.rss))),
        Sort::Memory => all.sort_by_key(|g| std::cmp::Reverse(g.rss)),
        Sort::Disk => all.sort_by(|a, b| (b.read + b.write).total_cmp(&(a.read + a.write))),
    }
    if v.show_all {
        return (all, 0);
    }
    let before = all.len();
    all.retain(|g| !quiet(g) || v.selected == Some(g.key.as_str()));
    let folded = before - all.len();
    (all, folded)
}

/// «Процессы» in `r`. `list`: the list scrolled so far in its own tile,
/// which reaches `r`'s bottom; `None`: all of it as tall as it is, the
/// body scrolling.
pub(super) fn tab(d: &mut D, v: &View, r: RectF, list: Option<f32>, m: &mut dyn Measure) -> Laid {
    let Some(s) = &v.feed.snap else {
        let ink2 = d.ink2();
        d.line(r.x, r.y + 20.0, 24.0, "Читаю процессы…", d.ts(15.0, 500, ink2));
        return Laid { bottom: r.y + 64.0, scroll_max: 0.0 };
    };
    let wide = r.w + 2.0 * g::PAD >= g::WIDE;
    let mut y = r.y + 4.0;
    let spans: &[usize] = if wide { &[3, 6, 3] } else { &[12, 12, 12] };
    for (i, &(x, w)) in columns(r.x, r.w, spans).iter().enumerate() {
        let t = RectF::new(x, y, w, HERO_H);
        d.tile("tile", t);
        match i {
            0 => agents(d, v, s, t, m),
            1 => eaters(d, v, s, t, m),
            _ => memory_ring(d, s, t, m),
        }
        if !wide || i == 2 {
            y += HERO_H + g::GAP;
        }
    }
    // The filter.
    let count = |k: Option<Kind>| s.procs.groups.iter().filter(|g| k.is_none_or(|k| g.kind == k)).count();
    let mut labels = vec![format!("Все {}", count(None))];
    labels.extend(KINDS.iter().map(|k| format!("{} {}", look::kind_name(*k).1, count(Some(*k)))));
    let chosen = v.filter.map_or(0, |k| KINDS.iter().position(|x| *x == k).map_or(0, |i| i + 1));
    let fw = labels.iter().map(|l| m.text_width(l, &d.ts(13.0, 600, d.ink())) + 34.0).sum::<f32>().min(r.w);
    d.segments("filter", RectF::new(r.x, y, fw, g::SEG_H), &labels, chosen, |i| Act::Filter(if i == 0 { None } else { Some(KINDS[i - 1]) }), m);
    let ink3 = d.ink3();
    if r.w - fw > 360.0 {
        d.line_right(r.x + r.w, y, g::SEG_H, "по программам · нажми на строку, чтобы увидеть подробности", d.ts(12.0, 450, ink3), m);
    }
    y += g::SEG_H + g::GAP;
    let chosen = v.selected.and_then(|k| s.procs.groups.iter().find(|g| g.key == k));
    let (rows, card) = match (chosen, wide) {
        (Some(_), true) => (RectF::new(r.x, y, r.w - CARD_W - g::GAP, 0.0), Some(RectF::new(r.x + r.w - CARD_W, y, CARD_W, 0.0))),
        (Some(_), false) => (RectF::new(r.x, y, r.w, 0.0), Some(RectF::new(r.x, y, r.w, 0.0))),
        (None, _) => (RectF::new(r.x, y, r.w, 0.0), None),
    };
    let mut bottom = y;
    let mut rows = rows;
    if let (Some(gr), Some(c)) = (chosen, card) {
        let end = detail::card(d, v, gr, c, m);
        bottom = bottom.max(end);
        if !wide {
            rows.y = end + g::GAP;
        }
    }
    if list.is_some() {
        rows.h = (r.y + r.h - rows.y).max(0.0);
    }
    let laid = table(d, v, s, rows, list, m);
    Laid { bottom: bottom.max(laid.bottom) + g::GAP, scroll_max: laid.scroll_max }
}

fn agents(d: &mut D, v: &View, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let y = d.head(r, look::kind(Kind::Agent), Icon::Agent, "Агенты сейчас", "всё, что они запустили, — их группа", m);
    let ags: Vec<&Group> = s.procs.groups.iter().filter(|g| g.kind == Kind::Agent).collect();
    if ags.is_empty() {
        let ink2 = d.ink2();
        d.line(r.x + 22.0, y + 4.0, 20.0, "Ни один агент сейчас не работает", d.ts(13.0, 500, ink2));
        return;
    }
    let room = ((r.y + r.h - 12.0 - y) / 44.0).floor().max(0.0) as usize;
    for (i, a) in ags.iter().take(room).enumerate() {
        let ay = y + i as f32 * 44.0;
        let row = RectF::new(r.x + 10.0, ay, r.w - 20.0, 42.0);
        if d.hovered(row) {
            let hover = d.p.hover;
            d.fill("row-hover", row, 12.0, hover);
        }
        d.hit(row, Act::Select(a.key.clone()));
        let (ink, ink2) = (d.ink(), d.ink2());
        let right = r.x + r.w - 22.0;
        let vw = d.line_right(right, ay + 2.0, 20.0, &words::fine_pct(a.cpu), d.ts(13.0, 650, ink), m);
        d.line_cut(r.x + 22.0, ay + 2.0, 20.0, &a.name, right - vw - r.x - 32.0, d.ts(13.0, 650, ink), m);
        let place = a.cwd.as_deref().and_then(|c| c.rsplit('/').next()).unwrap_or("");
        let sub = if place.is_empty() { group_sub(a) } else { format!("{place} · {}", words::processes(a.procs.len())) };
        d.line_cut(r.x + 22.0, ay + 21.0, 16.0, &sub, r.w * 0.5, d.ts(11.0, 450, ink2), m);
        spark(d, v, &a.key, RectF::new(r.x + r.w * 0.55, ay + 20.0, r.w * 0.45 - 22.0, 18.0), Kind::Agent);
    }
}

/// The busiest programs' minutes of processor, stacked, and the rest under «остальные».
fn eaters(d: &mut D, v: &View, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let ink = d.ink();
    d.line(r.x + 22.0, r.y + 18.0, 22.0, "Кто ест процессор", d.ts(15.0, 650, ink));
    let ink2 = d.ink2();
    d.line(r.x + 22.0, r.y + 40.0, 18.0, "последняя минута, по программам", d.ts(12.0, 450, ink2));
    let mut top: Vec<&Group> = s.procs.groups.iter().collect();
    top.sort_by(|a, b| v.feed.minute_cpu(&b.key).total_cmp(&v.feed.minute_cpu(&a.key)));
    top.truncate(look::SERIES.len() - 1);
    let mut layers: Vec<(Vec<f32>, Color)> = top
        .iter()
        .zip(look::SERIES)
        .map(|(g, c)| (v.feed.groups.get(&g.key).map_or_else(Vec::new, |h| h.values().collect()), c))
        .collect();
    // The rest: the whole processor less the programs shown.
    let all: Vec<f32> = v.feed.cpu.values().collect();
    let n = all.len().min(MINUTE);
    let rest: Vec<f32> = (0..n)
        .map(|i| {
            let shown: f32 = layers.iter().map(|(vs, _)| vs.len().checked_sub(n - i).and_then(|j| vs.get(j)).copied().unwrap_or(0.0)).sum();
            (all[all.len() - n + i] - shown).max(0.0)
        })
        .collect();
    layers.push((rest, look::kind(Kind::System)[1].with_alpha(0.6)));
    let peak = (0..n).map(|i| all[all.len() - n + i]).fold(0.05f32, f32::max);
    let hi = (peak * 1.15).min(1.0);
    let area = RectF::new(r.x + 22.0, r.y + 70.0, r.w * 0.62 - 22.0, r.h - 110.0);
    let (rule, ink3) = (d.rule(), d.ink3());
    let small = d.ts(11.0, 500, ink3);
    for i in 0..3 {
        let y = area.y + area.h * i as f32 / 2.0;
        d.fill("grid", RectF::new(area.x, y, area.w, 1.0), 0.5, rule);
    }
    d.line(area.x + 4.0, area.y - 2.0, 16.0, words::pct(hi), small);
    d.line(area.x, area.y + area.h + 6.0, 16.0, "−60 с", small);
    d.line_right(area.x + area.w, area.y + area.h + 6.0, 16.0, "сейчас", small, m);
    let key = digest("eaters", layers.iter().flat_map(|(vs, c)| vs.iter().copied().chain([c.r, c.g, f32::NAN])).chain([hi]));
    d.pic("eaters", key, area, |w, h, k| chart::stack(w, h, k, &layers, MINUTE, hi));
    // The legend, the busiest of the minute first, each with its minute's average.
    let lx = area.x + area.w + 24.0;
    let lw = r.x + r.w - 22.0 - lx;
    let names = distinct(&top);
    for (i, ((g, c), name)) in top.iter().zip(look::SERIES).zip(&names).enumerate() {
        let ly = r.y + 70.0 + i as f32 * 28.0;
        let row = RectF::new(lx - 6.0, ly - 2.0, lw + 12.0, 26.0);
        d.hit(row, Act::Select(g.key.clone()));
        d.fill("legend", RectF::new(lx, ly + 7.0, 10.0, 10.0), 3.0, c);
        let ink = d.ink();
        let vw = d.line_right(lx + lw, ly, 24.0, &words::fine_pct(v.feed.minute_cpu(&g.key)), d.ts(12.0, 650, ink), m);
        d.line_cut(lx + 18.0, ly, 24.0, name, lw - vw - 26.0, d.ts(12.0, 500, ink2), m);
    }
}

/// The groups' names, told apart where two share one (two «Claude Code»):
/// by the folder each works in, else by the head's pid.
pub(super) fn distinct(groups: &[&Group]) -> Vec<String> {
    groups
        .iter()
        .map(|g| {
            if groups.iter().filter(|o| o.name == g.name).count() < 2 {
                return g.name.clone();
            }
            let folder = g.cwd.as_deref().and_then(|c| std::path::Path::new(c).file_name()).map(|f| f.to_string_lossy().into_owned());
            format!("{} · {}", g.name, folder.unwrap_or_else(|| g.head().pid.to_string()))
        })
        .collect()
}

fn memory_ring(d: &mut D, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let held: u64 = s.procs.groups.iter().map(|g| g.rss).sum();
    let y = d.head(r, look::MEMORY, Icon::Ram, "Память по программам", &format!("{} у программ", memory(held)), m);
    let mut top: Vec<&Group> = s.procs.groups.iter().collect();
    top.sort_by_key(|g| std::cmp::Reverse(g.rss));
    top.truncate(4);
    // The whole ring is the memory in use, the number in its centre: the
    // programs' arcs fill what they hold of it, the track left is the
    // kernel's and what no process owns alone (shared memory, buffers).
    let total = s.memory.used.max(held).max(1) as f32;
    let mut parts: Vec<(f32, Color, Color)> = top.iter().zip(look::SERIES).map(|(g, c)| (g.rss as f32 / total, c, c)).collect();
    let rest = held.saturating_sub(top.iter().map(|g| g.rss).sum()) as f32 / total;
    parts.push((rest, look::kind(Kind::System)[1], look::kind(Kind::System)[1]));
    let size = (r.h - (y - r.y) - 18.0).min(r.w * 0.45).max(60.0);
    let rect = RectF::new(r.x + 18.0, y, size, size);
    let track = d.track();
    let key = digest("mem-parts", parts.iter().flat_map(|p| [p.0, p.1.r, p.1.g]));
    d.pic("mem-parts", key, rect, |w, _, k| chart::parts(w, k, &parts, track, 14.0, true));
    let (ink, ink2) = (d.ink(), d.ink2());
    let share = memory(s.memory.used);
    let fs = d.ts(17.0, 750, ink);
    let fw = m.text_width(&share, &fs);
    d.line(rect.x + (size - fw) / 2.0, rect.y + size / 2.0 - 20.0, 26.0, share, fs);
    let ls = d.ts(11.0, 500, ink2);
    let lw0 = m.text_width("занято", &ls);
    d.line(rect.x + (size - lw0) / 2.0, rect.y + size / 2.0 + 4.0, 16.0, "занято", ls);
    let lx = rect.x + size + 16.0;
    let lw = r.x + r.w - 20.0 - lx;
    for (i, (g, c)) in top.iter().zip(look::SERIES).enumerate() {
        let ly = y + 4.0 + i as f32 * 38.0;
        d.hit(RectF::new(lx - 4.0, ly - 2.0, lw + 8.0, 36.0), Act::Select(g.key.clone()));
        d.fill("legend", RectF::new(lx, ly + 5.0, 8.0, 8.0), 4.0, c);
        d.line_cut(lx + 14.0, ly, 18.0, &g.name, lw - 14.0, d.ts(12.0, 600, ink), m);
        d.line_cut(lx + 14.0, ly + 16.0, 16.0, &memory(g.rss), lw - 14.0, d.ts(11.0, 450, ink2), m);
    }
}

/// The list in `r`: as tall as its rows, or (`scroll`) `r.h` tall with
/// its rows scrolled so far under its column heads.
fn table(d: &mut D, v: &View, s: &Snapshot, r: RectF, scroll: Option<f32>, m: &mut dyn Measure) -> Laid {
    let (rows, folded) = listed(s, v);
    let extra: usize = rows.iter().filter(|g| v.expanded.contains(&g.key)).map(|g| g.procs.len().min(SUB_MAX)).sum();
    let h = 52.0 + rows.len() as f32 * ROW_H + extra as f32 * SUB_H + if folded > 0 || v.show_all { 56.0 } else { 12.0 };
    let t = RectF::new(r.x, r.y, r.w, if scroll.is_some() { r.h } else { h });
    d.tile("tile", t);
    let (x, right) = (t.x + 18.0, t.x + t.w - 20.0);
    let (c_disk, c_mem, c_cpu) = (right, right - 96.0, right - 186.0);
    let c_spark = c_cpu - 70.0 - 140.0;
    let ink3 = d.ink3();
    d.line(x + 26.0, t.y + 16.0, 20.0, "Программа", d.ts(11.0, 600, ink3));
    d.line(c_spark, t.y + 16.0, 20.0, "за минуту", d.ts(11.0, 600, ink3));
    for (cx, label, sort) in [(c_cpu, "Процессор", Sort::Cpu), (c_mem, "Память", Sort::Memory), (c_disk, "Диск", Sort::Disk)] {
        let on = v.sort == sort;
        let text = if on { format!("{label} ↓") } else { label.to_string() };
        let st = d.ts(11.0, if on { 700 } else { 600 }, if on { d.ink() } else { ink3 });
        let w = d.line_right(cx, t.y + 16.0, 20.0, &text, st, m);
        d.hit(RectF::new(cx - w - 6.0, t.y + 10.0, w + 12.0, 32.0), Act::Sort(sort));
    }
    // Scrolled, the rows go under the heads in a part of their own.
    let clip = scroll.map(|_| RectF::new(t.x, t.y + 42.0, t.w, (t.h - 42.0 - 8.0).max(0.0)));
    if let Some(c) = clip {
        d.view = Some(c);
        d.out.push(Prim::Clip(Some(c)));
    }
    let first = d.out.len() as u32;
    // The rows of the view, and while the window's viewer scrolls the list
    // itself, those of its reach above and below.
    let view = nova_app::reach(d.view.unwrap_or(RectF::new(0.0, 0.0, f32::MAX, f32::MAX)));
    let mut y = t.y + 46.0 - scroll.unwrap_or(0.0);
    // While the viewer scrolls the list, a row's ids are its program's,
    // whichever rows above it the reach lays out (locally they stay
    // counted, as the prints have them).
    let keyed = nova_paint::hint::accepted(nova_paint::hint::HintKind::Scroll);
    let was = d.ids.item(None);
    for gr in rows {
        if keyed {
            d.ids.item(Some(nova_paint::Ids::key(&gr.key)));
        }
        let open = v.expanded.contains(&gr.key);
        if y + ROW_H >= view.y && y <= view.y + view.h {
            row(d, v, gr, RectF::new(t.x + 8.0, y, t.w - 16.0, ROW_H), (x, c_spark, c_cpu, c_mem, c_disk), open, m);
        }
        y += ROW_H;
        if open {
            for p in gr.procs.iter().take(SUB_MAX) {
                if y + SUB_H >= view.y && y <= view.y + view.h {
                    let (ink2, ink3) = (d.ink2(), d.ink3());
                    d.line(x + 62.0, y, SUB_H, p.pid.to_string(), d.mono(11.0, 500, ink3));
                    let cmd = if p.cmdline.is_empty() { format!("[{}]", p.comm) } else { p.cmdline.join(" ") };
                    d.line_cut(x + 120.0, y, SUB_H, &cmd, c_cpu - 70.0 - x - 130.0, d.mono(11.0, 450, ink2), m);
                    d.line_right(c_cpu, y, SUB_H, &words::fine_pct(p.cpu), d.ts(12.0, 500, ink2), m);
                    d.line_right(c_mem, y, SUB_H, &memory(p.rss), d.ts(12.0, 450, ink2), m);
                    let io = p.read + p.write;
                    d.line_right(c_disk, y, SUB_H, &if io < 1000.0 { "—".into() } else { rate(io) }, d.ts(12.0, 450, ink3), m);
                }
                y += SUB_H;
            }
        }
    }
    d.ids.item(was);
    if folded > 0 || v.show_all {
        let text = if v.show_all {
            "Тихие программы тоже в списке".to_string()
        } else {
            format!("Ещё {} — меньше 0,1 % процессора и 64 МБ каждая", nova_words::count(folded, ["тихая программа", "тихие программы", "тихих программ"]))
        };
        let ink2 = d.ink2();
        d.line_cut(x + 26.0, y + 14.0, 22.0, &text, t.w - 260.0, d.ts(12.0, 450, ink2), m);
        let label = if v.show_all { "Свернуть" } else { "Показать все" };
        let bw = d.button_w(label, false, m);
        d.button(right - bw, y + 8.0, label, None, nova_paint::Tint::Clear, Act::ShowAll, None, m);
    }
    if let Some(c) = clip {
        d.part = Some(((first, d.out.len() as u32), c));
        d.out.push(Prim::Clip(None));
        d.view = None;
    }
    Laid { bottom: t.y + t.h, scroll_max: if scroll.is_some() { (h - t.h).max(0.0) } else { 0.0 } }
}

/// One program's row; `cols`: the name's x, then the chart's x and the numbers' right edges.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, the program, where, and the measure; each is used once
fn row(d: &mut D, v: &View, gr: &Group, r: RectF, cols: (f32, f32, f32, f32, f32), open: bool, m: &mut dyn Measure) {
    let (x, c_spark, c_cpu, c_mem, c_disk) = cols;
    let chosen = v.selected == Some(gr.key.as_str());
    if chosen {
        let tint = d.theme.accent.chosen[1].with_alpha(0.16);
        d.fill("row-on", r, 14.0, tint);
    } else if d.hovered(r) {
        let hover = d.p.hover;
        d.fill("row-hover", r, 14.0, hover);
    }
    d.hit(r, Act::Select(gr.key.clone()));
    let (ink, ink2, ink3) = (d.ink(), d.ink2(), d.ink3());
    if gr.procs.len() > 1 {
        let chev = RectF::new(x - 4.0, r.y + 13.0, 24.0, 24.0);
        let lit = d.hover.is_some_and(|h| chev.contains(h));
        d.icon(RectF::new(chev.x + 4.0, chev.y + 4.0, 16.0, 16.0), if open { Icon::ChevronDown } else { Icon::ChevronRight }, if lit { ink } else { ink3 });
        d.hit(chev, Act::Expand(gr.key.clone()));
    }
    avatar(d, RectF::new(x + 26.0, r.y + 9.0, 32.0, 32.0), &gr.name, gr.kind);
    let nx = x + 68.0;
    let ns = d.ts(14.0, 650, ink);
    let name = m.ellipsize(&gr.name, (c_spark - nx - 120.0).max(40.0), &ns);
    let nw = m.text_width(&name, &ns);
    d.line(nx, r.y + 5.0, 22.0, name, ns);
    let kind = look::kind(gr.kind);
    let ks = d.ts(10.5, 650, d.hue(kind[1]));
    let label = look::kind_name(gr.kind).0;
    let kw = m.text_width(label, &ks) + 14.0;
    d.fill("kind", RectF::new(nx + nw + 8.0, r.y + 8.0, kw, 17.0), 8.5, kind[1].with_alpha(0.16));
    d.line(nx + nw + 15.0, r.y + 8.0, 17.0, label, ks);
    d.line_cut(nx, r.y + 26.0, 18.0, &group_sub(gr), c_spark - nx - 16.0, d.ts(11.5, 450, ink2), m);
    spark(d, v, &gr.key, RectF::new(c_spark, r.y + 12.0, 140.0, 26.0), gr.kind);
    d.line_right(c_cpu, r.y, r.h, &words::fine_pct(gr.cpu), d.ts(13.0, 650, ink), m);
    d.line_right(c_mem, r.y, r.h, &memory(gr.rss), d.ts(13.0, 500, ink2), m);
    let io = gr.read + gr.write;
    d.line_right(c_disk, r.y, r.h, &if io < 1000.0 { "—".into() } else { rate(io) }, d.ts(12.0, 500, ink2), m);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_monitor::procs::{Restart, Table};

    fn group(key: &str, kind: Kind, cpu: f32, rss: u64) -> Group {
        Group {
            key: key.into(),
            name: key.into(),
            kind,
            unit: String::new(),
            starter: String::new(),
            cwd: None,
            procs: Vec::new(),
            head: 0,
            restart: Restart::No,
            own: true,
            cpu,
            rss,
            read: 0.0,
            write: 0.0,
            threads: 1,
        }
    }

    #[test]
    fn same_names_told_apart_by_folder() {
        let (mut a, mut b, c) = (group("a", Kind::Agent, 0.1, 1), group("b", Kind::Agent, 0.1, 1), group("Chrome", Kind::App, 0.1, 1));
        (a.name, b.name) = ("Claude Code".into(), "Claude Code".into());
        (a.cwd, b.cwd) = (Some("/home/s/projects/NovaOS".into()), Some("/home/s/projects/site".into()));
        assert_eq!(distinct(&[&a, &b, &c]), ["Claude Code · NovaOS", "Claude Code · site", "Chrome"]);
    }

    #[test]
    fn quiet_programs_fold_unless_chosen() {
        let s = Snapshot {
            procs: Table { groups: vec![group("busy", Kind::App, 0.2, 1 << 30), group("idle", Kind::System, 0.0, 1 << 20), group("agent", Kind::Agent, 0.0, 1 << 20)], count: 3, threads: 3 },
            ..Default::default()
        };
        let feed = crate::feed::Feed::default();
        let acts = crate::acts::Acts::new(std::sync::Arc::new(|| {}));
        let mut v = View { feed: &feed, tab: super::super::Tab::Processes, filter: None, sort: Sort::Memory, selected: None, expanded: &[], show_all: false, acts: &acts, note: None, scroll: 0.0, now: std::time::Instant::now() };
        let (rows, folded) = listed(&s, &v);
        assert_eq!(rows.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(), ["busy", "agent"], "an agent is never quiet");
        assert_eq!(folded, 1);
        v.selected = Some("idle");
        assert_eq!(listed(&s, &v).1, 0, "the chosen one stays");
        v.filter = Some(Kind::System);
        v.show_all = true;
        assert_eq!(listed(&s, &v).0.len(), 1);
    }
}

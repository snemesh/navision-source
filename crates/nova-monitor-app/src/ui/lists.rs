// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Обзор»'s lists: the busiest programs (each with its minute of
//! processor where the tile is wide enough, a ✦ to ask Помощник about it),
//! and the journal of the last day: errors by the hour where there is room
//! beside the latest lines.

use super::chart::{self, digest, Line};
use super::{look, Act, Question, Tab, View, D};
use crate::feed::MINUTE;
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::procs::{Group, Kind};
use nova_monitor::journal::Journal;
use nova_monitor::Snapshot;
use nova_paint::{Icon, PlateStyle, Tint};
use nova_theme::Color;
use nova_words::{memory, rate};

const ROW_H: f32 = 42.0;
/// A journal tile this wide has the errors by the hour beside its lines.
const HOURS_W: f32 = 760.0;

/// A program's round letter in its kind's colour.
pub(super) fn avatar(d: &mut D, r: RectF, name: &str, kind: Kind) {
    let pair = look::kind(kind);
    d.plate("avatar", r, PlateStyle { rim: Color::WHITE.with_alpha(0.4), ..PlateStyle::fill(r.w / 2.0, pair[0], pair[1]) });
    let letter: String = name.chars().find(|c| c.is_alphanumeric()).map_or("·".into(), |c| c.to_uppercase().collect());
    let st = d.ts(r.h * 0.46, 700, Color::WHITE);
    d.line(r.x + (r.w - r.h * 0.46 * 0.62) / 2.0, r.y, r.h, letter, st);
}

/// A program's minute of processor as a small live chart.
pub(super) fn spark(d: &mut D, v: &View, key: &str, rect: RectF, kind: Kind) {
    let Some(h) = v.feed.groups.get(key) else { return };
    let hi = h.max().max(0.05) * 1.15;
    let line = Line { width: 1.4, ..Line::new(h.values(), MINUTE, hi, look::kind(kind)) };
    let k = digest(key, line.values.iter().copied().chain([hi]));
    d.pic(&format!("spark-{key}"), k, rect, |w, hh, s| chart::area(w, hh, s, &[line]));
}

/// The line under a program's name: who started it and how many processes it is.
pub(super) fn group_sub(g: &Group) -> String {
    let n = g.procs.len();
    if n > 1 { format!("{} · {}", g.starter, words::processes(n)) } else { g.starter.clone() }
}

fn disk_text(g: &Group) -> String {
    let io = g.read + g.write;
    if io < 1000.0 { "—".into() } else { rate(io) }
}

/// A tile narrower than this keeps the processor and memory of each
/// program, without its minute or its disk, and has «Все процессы» in its head.
const FULL_W: f32 = 760.0;

pub(super) fn busiest(d: &mut D, v: &View, s: &Snapshot, r: RectF, m: &mut dyn Measure) {
    let full = r.w >= FULL_W;
    let title = if full { "Самые занятые программы" } else { "Самые занятые" };
    let of = format!("{}из {}", if full { "по программам, " } else { "" }, words::processes(s.procs.count));
    let y = d.head(r, look::CPU, Icon::Pulse, title, &of, m);
    let (x, right) = (r.x + 22.0, r.x + r.w - 22.0);
    let ink3 = d.ink3();
    let small = d.ts(11.0, 600, ink3);
    // Right edges of the numbers' columns, and where the minute's chart starts.
    let (c_disk, c_mem, c_cpu) = if full { (right - 32.0, right - 112.0, right - 192.0) } else { (right, right - 32.0, right - 112.0) };
    let c_spark = if full { c_cpu - 70.0 - 110.0 } else { c_cpu - 70.0 };
    d.line(x, y, 18.0, "Программа", small);
    let mut columns = vec![(c_cpu, "Процессор"), (c_mem, "Память")];
    if full {
        d.line(c_spark, y, 18.0, "за минуту", small);
        columns.push((c_disk, "Диск"));
    }
    for (cx, label) in columns {
        d.line_right(cx, y, 18.0, label, small, m);
    }
    let footer = if full { 64.0 } else { 12.0 };
    let room = ((r.y + r.h - footer - y - 24.0) / ROW_H).floor().max(0.0) as usize;
    for (i, gr) in s.procs.groups.iter().take(room).enumerate() {
        let ry = y + 24.0 + i as f32 * ROW_H;
        let row = RectF::new(r.x + 10.0, ry, r.w - 20.0, ROW_H);
        if d.hovered(row) {
            let hover = d.p.hover;
            d.fill("row-hover", row, 12.0, hover);
        }
        d.hit(row, Act::Select(gr.key.clone()));
        avatar(d, RectF::new(x, ry + 7.0, 28.0, 28.0), &gr.name, gr.kind);
        let (ink, ink2) = (d.ink(), d.ink2());
        let name_w = c_spark - x - 50.0;
        d.line_cut(x + 38.0, ry + 3.0, 20.0, &gr.name, name_w, d.ts(13.0, 650, ink), m);
        d.line_cut(x + 38.0, ry + 21.0, 16.0, &group_sub(gr), name_w, d.ts(11.0, 450, ink2), m);
        let vs = d.ts(13.0, 650, ink);
        d.line_right(c_cpu, ry, ROW_H, &words::fine_pct(gr.cpu), vs, m);
        d.line_right(c_mem, ry, ROW_H, &memory(gr.rss), d.ts(13.0, 500, ink2), m);
        if !full {
            continue;
        }
        spark(d, v, &gr.key, RectF::new(c_spark, ry + 9.0, 110.0, 24.0), gr.kind);
        d.line_right(c_disk, ry, ROW_H, &disk_text(gr), d.ts(12.0, 500, ink2), m);
        let ask = RectF::new(right - 22.0, ry + 10.0, 22.0, 22.0);
        let lit = d.hovered(ask);
        d.icon(ask, Icon::Spark, if lit { look::kind(Kind::Agent)[1] } else { ink3 });
        d.hit(ask, Act::Ask(gr.key.clone(), Question::What));
    }
    let label = if full { "Все процессы по группам" } else { "Все процессы" };
    let bw = d.button_w(label, false, m);
    if full {
        let by = r.y + r.h - 54.0;
        d.line_cut(x, by + 6.0, 20.0, "✦ — спросить Помощника, что это и можно ли закрыть", r.w - 260.0, d.ts(12.0, 450, ink3), m);
        d.button(right - bw, by, label, None, Tint::Clear, Act::Tab(Tab::Processes), None, m);
    } else {
        d.button(right - bw, r.y + 18.0, label, None, Tint::Clear, Act::Tab(Tab::Processes), None, m);
    }
}

pub(super) fn journal(d: &mut D, v: &View, r: RectF, m: &mut dyn Measure) {
    let hours = r.w >= HOURS_W;
    let what = if hours { "последние сутки, ошибки и предупреждения" } else { "за сутки" };
    let read = v.feed.journal_at.map_or("читаю…".to_string(), |_| what.into());
    let y = d.head(r, look::POWER, Icon::List, "Журнал", &read, m);
    let Some(j) = &v.feed.journal else {
        if let Some(why) = &v.feed.journal_error {
            let ink2 = d.ink2();
            d.line_cut(r.x + 22.0, y, 20.0, &format!("Журнал не читается: {why}"), r.w - 44.0, d.ts(13.0, 500, ink2), m);
        }
        return;
    };
    let right = r.x + r.w - 22.0;
    let more = if j.more { "+" } else { "" };
    let warn = format!("{}{more}", nova_words::count(j.warnings, ["предупреждение", "предупреждения", "предупреждений"]));
    let errs = format!("{}{more}", nova_words::count(j.errors, ["ошибка", "ошибки", "ошибок"]));
    let w1 = d.line_right(right, r.y + 24.0, 20.0, &warn, d.ts(13.0, 650, d.hue(look::WARN)), m);
    d.line_right(right - w1 - 18.0, r.y + 24.0, 20.0, &errs, d.ts(13.0, 650, d.hue(look::BAD)), m);
    // Errors by the hour, where there is room beside the lines.
    let left = RectF::new(r.x + 22.0, y, if hours { (r.w * 0.3).clamp(220.0, 360.0) } else { -28.0 }, r.h - (y - r.y) - 22.0);
    let ink3 = d.ink3();
    if hours {
        hours_chart(d, j, left, m);
    }
    // The latest lines.
    let lx = left.x + left.w + 28.0;
    let lw = right - lx;
    let room = (((r.y + r.h - 18.0) - y) / 30.0).floor().max(0.0) as usize;
    if j.latest.is_empty() {
        let ink2 = d.ink2();
        d.line(lx, y, 20.0, "За сутки ни одной ошибки — тишина.", d.ts(13.0, 500, ink2));
    }
    for (i, e) in j.latest.iter().take(room).enumerate() {
        let ey = y + i as f32 * 30.0;
        let (ink, ink2) = (d.ink(), d.ink2());
        d.fill("j-dot", RectF::new(lx, ey + 10.0, 8.0, 8.0), 4.0, if e.error() { look::BAD } else { look::WARN });
        d.line(lx + 16.0, ey, 28.0, words::clock(e.time), d.mono(12.0, 500, ink3));
        let ss = d.ts(12.0, 650, ink);
        let src = m.ellipsize(&e.source, if hours { 150.0 } else { 110.0 }, &ss);
        let sw = m.text_width(&src, &ss);
        d.line(lx + 66.0, ey, 28.0, src, ss);
        d.line_cut(lx + 76.0 + sw, ey, 28.0, &e.message.replace('\n', " "), lw - 80.0 - sw, d.ts(12.0, 450, ink2), m);
    }
}

/// The journal's errors by the hour in `left`, its words under it.
fn hours_chart(d: &mut D, j: &Journal, left: RectF, m: &mut dyn Measure) {
    let ink3 = d.ink3();
    d.line(left.x, left.y, 18.0, "Ошибки по часам", d.ts(12.0, 500, ink3));
    let hist = RectF::new(left.x, left.y + 30.0, left.w, left.h - 80.0);
    let top = j.hours.iter().copied().max().unwrap_or(0).max(1) as f32;
    let bw = (hist.w - 23.0 * 3.0) / 24.0;
    let track = d.track();
    for (i, n) in j.hours.iter().enumerate() {
        let x = hist.x + i as f32 * (bw + 3.0);
        d.fill("hour-t", RectF::new(x, hist.y, bw, hist.h), 2.0, track);
        if *n > 0 {
            let h = (hist.h * *n as f32 / top).max(3.0);
            d.plate("hour", RectF::new(x, hist.y + hist.h - h, bw, h), PlateStyle::fill(2.0, Color::hex(0xF7A1AE), look::BAD));
        }
    }
    let small = d.ts(11.0, 500, ink3);
    d.line(hist.x, hist.y + hist.h + 6.0, 16.0, "сутки назад", small);
    d.line_right(hist.x + hist.w, hist.y + hist.h + 6.0, 16.0, "сейчас", small, m);
    if j.hidden > 0 {
        let noise = format!("Шум systemd-udevd скрыт: {}", nova_words::count(j.hidden, ["строка", "строки", "строк"]));
        d.line_cut(left.x, hist.y + hist.h + 26.0, 16.0, &noise, left.w, small, m);
    }
}

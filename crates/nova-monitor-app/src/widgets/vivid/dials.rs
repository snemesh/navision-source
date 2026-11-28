// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dials: «Температура» — the processor's heat on a gauge with a needle,
//! cool blue to red — «Работает» — a clock with how long the machine has
//! run as a ring around it — and «Вентиляторы», a fan turning with the
//! fastest one's speed and a bar for each.

use super::fan;
use super::raster::{self, Hands};
use super::super::figure::{self, Figure};
use super::{centred, head, missing, model, Ctx};
use crate::ui::chart::digest;
use crate::ui::look;
use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::Snapshot;
use nova_theme::Color;

/// The gauge's scale, °C: from a cold machine to a throttling one.
const COLD: f32 = 20.0;
const HOT: f32 = 100.0;

#[allow(clippy::too_many_arguments)] // a drawing step: where, the reading and the measure; each is used once
pub fn gauge(d: &mut D, i: usize, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let tag = &format!("v{i}");
    head(d, r, "Температура", "ЦП", None, m);
    let Some(t) = s.sensors.cpu() else {
        missing(d, body, "процессор не отдаёт температуры", m);
        return;
    };
    let celsius = cx.glide(i, "temp", 0, t.celsius);
    let share = ((celsius - COLD) / (HOT - COLD)).clamp(0.0, 1.0);
    let figure_h = 38.0;
    let pic_w = body.w.min((body.h - figure_h) * 1.7);
    let pic = RectF::new(body.x + (body.w - pic_w) / 2.0, body.y, pic_w, body.h - figure_h);
    // Cool to hot along the arc, the warn mark where amber starts.
    let warm = ((t.warn - COLD) / (HOT - COLD)).clamp(0.3, 0.95);
    let stops = [(0.0, Color::hex(0x36C9F0)), (warm * 0.6, Color::hex(0x7FDDB3)), (warm, Color::hex(0xF2B65C)), (1.0, Color::hex(0xF0566B))];
    let track = d.track();
    let key = digest((tag, "gauge"), [share, warm, track.a].into_iter());
    d.pic(&format!("{tag}-gauge"), key, pic, |w, h, k| raster::gauge(w, h, k, share, &stops, track));
    let color = d.hue(look::temp(t.celsius, t.warn, t.crit));
    let figure = format!("{}°C", celsius.round() as i64);
    figure::draw(d, body.x + body.w / 2.0, body.y + body.h - figure_h / 2.0, body.w, &Figure::of(&figure, 30.0, color), m);
}

/// A week, seconds: the clock's ring is full after it.
const WEEK: f32 = 7.0 * 86_400.0;

pub fn clock(d: &mut D, tag: &str, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    head(d, r, "Работает", &crate::words::span(s.uptime), None, m);
    let size = body.w.min(body.h).max(40.0);
    let pic = RectF::new(body.x + (body.w - size) / 2.0, body.y + (body.h - size) / 2.0, size, size);
    let l = cx.local;
    let hands = Hands {
        hour: ((l.hour % 12) as f32 + l.minute as f32 / 60.0) / 12.0,
        minute: (l.minute as f32 + l.second as f32 / 60.0) / 60.0,
        second: l.second as f32 / 60.0,
    };
    let up = (s.uptime as f32 / WEEK).min(1.0);
    let (ink, ring) = (d.ink(), [Color::hex(0x7CE3F5), Color::hex(0x7F97F8)]);
    let key = digest((tag, "clock", l.hour, l.minute, l.second), [up, ink.r].into_iter());
    d.pic(&format!("{tag}-clock"), key, pic, |px, _, k| raster::clock(px, k, hands, up, ring, ink, look::POWER[1]));
}

/// How fast the drawn fan turns for a real one's rpm: a real fan's 20
/// turns a second would only flicker; this reads as its speed.
const TURN_PER_RPM: f32 = 1.0 / 1500.0;

/// A fan's row in the list: its name and rpm, its bar under them.
const FAN_ROW: f32 = 30.0;
const FAN_ROW_MIN: f32 = 24.0;

pub fn fans(d: &mut D, tag: &str, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let mut fans: Vec<_> = s.sensors.fans.iter().collect();
    fans.sort_by_key(|f| std::cmp::Reverse(f.rpm));
    let narrow = r.w < 300.0;
    let corner = fans.first().map_or(String::new(), |f| {
        let rpm = crate::words::rpm(f.rpm);
        if narrow { rpm } else { format!("{rpm} об/мин") }
    });
    head(d, r, "Вентиляторы", &corner, None, m);
    let Some(top) = fans.first().map(|f| f.rpm) else {
        missing(d, body, "машина не отдаёт вентиляторов", m);
        return;
    };
    let (ink, ink2) = (d.ink(), d.ink2());
    // S: the fan alone, how many under it; M: the fan and a row for each.
    let size = if narrow { (body.h - 20.0).min(body.w) } else { body.h.min(body.w * 0.4) }.max(40.0);
    let x = if narrow { body.x + (body.w - size) / 2.0 } else { body.x };
    let pic = RectF::new(x, body.y + if narrow { 0.0 } else { (body.h - size) / 2.0 }, size, size);
    let id = d.id("fan-glow");
    d.out.extend(nova_paint::recipe::shadows(&id, pic, size * 0.18, &[(0.0, 18.0, -4.0, look::MEMORY[1].with_alpha(0.3))]));
    let turn = (cx.phase * top as f32 * TURN_PER_RPM).fract();
    let speed = top as f32 / fan::BLUR_RPM;
    let fan_look = fan::Look::of(d.dark, [Color::hex(0xB5F2D6), Color::hex(0x2FA57C)]);
    let key = digest((tag, "fan", d.dark), [turn, speed].into_iter());
    d.pic(&format!("{tag}-fan"), key, pic, |px, _, k| fan::picture(px, k, turn, speed, fan_look));
    if narrow {
        let count = nova_words::count(fans.len(), ["вентилятор", "вентилятора", "вентиляторов"]);
        centred(d, body.x + body.w / 2.0, body.y + body.h - 18.0, 18.0, &count, d.ts(11.5, 550, ink2), m);
        return;
    }
    let left = pic.x + size + 16.0;
    let w = body.x + body.w - left;
    let fit = ((body.h / FAN_ROW_MIN).floor() as usize).max(1);
    let (shown, more) = if fans.len() <= fit { (fans.len(), 0) } else { (fit - 1, fans.len() - (fit - 1)) };
    let rows = shown + usize::from(more > 0);
    let step = (body.h / rows as f32).clamp(FAN_ROW_MIN, FAN_ROW);
    let y0 = body.y + (body.h - rows as f32 * step) / 2.0;
    for (j, f) in fans.iter().take(shown).enumerate() {
        let y = y0 + j as f32 * step;
        let c = look::SERIES[j % look::SERIES.len()];
        let vw = d.line_right(left + w, y, 15.0, &crate::words::rpm(f.rpm), d.ts(11.0, 650, ink), m) + 8.0;
        d.fill("fan-dot", RectF::new(left, y + 4.0, 7.0, 7.0), 3.5, c);
        d.line_cut(left + 12.0, y, 15.0, &f.name, w - vw - 12.0, d.ts(11.0, 500, ink2), m);
        d.bar(RectF::new(left, y + 17.0, w, 3.0), f.rpm as f32 / model::FAN_TOP, [c.with_alpha(0.7), c]);
    }
    if more > 0 {
        let y = y0 + shown as f32 * step;
        d.line(left, y, 15.0, format!("и ещё {more}"), d.ts(11.0, 500, ink2));
    }
}

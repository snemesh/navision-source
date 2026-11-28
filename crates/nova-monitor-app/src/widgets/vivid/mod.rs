// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bright widgets (the board «Новые виджеты» of the mockup): each
//! draws its own picture rather than a reading, a chart and rows —
//! rings inside rings, a bar for each thread, a mirrored wave, a gauge, a
//! turning fan, a ball of liquid, a clock, the agents' orbs, the week's
//! heat map, drives as rings and programs as tiles of memory.
//!
//! Most move only when a reading comes (once a second). The fan, the
//! liquid and a working agent's orb move by themselves: [`moving`] says so
//! and the surface then draws [`MOTION`] frames a second, which stop with
//! the frame callbacks as soon as windows cover the desktop.

mod dials;
mod fan;
mod flow;
mod grid;
mod model;
mod people;
mod raster;
mod rings;

use super::glide::Glide;
use super::layout::Kind;
use std::cell::RefCell;
use crate::feed::Feed;
use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_theme::Color;
use std::time::Duration;

/// Frames a second while something turns by itself. Why: the fan and the
/// liquid read as moving from about 20; more costs every frame of a
/// surface as big as the output for no smoother look.
pub const MOTION: Duration = Duration::from_millis(50);

/// Inside a widget, logical px, as the reading widgets (`super::paint`).
const PAD: f32 = 16.0;
const HEAD: f32 = 30.0;

/// Local time now, to the second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Local {
    /// Monday 0 … Sunday 6.
    pub weekday: usize,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Local {
    /// Unix time `t` in the local time zone; `None` if libc cannot say.
    pub fn at(t: u64) -> Option<Local> {
        let secs = t as libc::time_t;
        // Safety: localtime_r fills `tm` from `secs` and touches nothing else.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&secs, &mut tm).is_null() } {
            return None;
        }
        let weekday = (tm.tm_wday as usize + 6) % 7;
        Some(Local { weekday, hour: tm.tm_hour as u32, minute: tm.tm_min as u32, second: tm.tm_sec as u32 })
    }

    /// The slot of the week ([`nova_monitor::week`]) this hour is.
    pub fn slot(self) -> usize {
        self.weekday * 24 + self.hour as usize
    }
}

/// What a bright widget is drawn from.
pub struct Ctx<'a> {
    pub feed: &'a Feed,
    /// The week's load by hour, Monday 0:00 first.
    pub week: &'a [Option<f32>],
    pub local: Local,
    /// Seconds the surface has run: where turning things are.
    pub phase: f32,
    /// Readings as they glide to new values.
    pub glide: &'a RefCell<Glide>,
}

impl Ctx<'_> {
    /// Value `part`/`j` of widget `i` as shown now, gliding to `target`.
    pub fn glide(&self, i: usize, part: &'static str, j: usize, target: f32) -> f32 {
        self.glide.borrow_mut().value((i, part, j), target)
    }

    /// Its peak cap, asked after [`Ctx::glide`].
    pub fn peak(&self, i: usize, part: &'static str, j: usize) -> Option<f32> {
        self.glide.borrow_mut().peak((i, part, j))
    }

    /// How far the last reading has slid in, 0..=1.
    pub fn slide(&self) -> f32 {
        self.glide.borrow_mut().slide()
    }
}

/// Whether widget `kind` moves by itself now (its frames come at [`MOTION`]).
pub fn moving(kind: Kind, feed: &Feed) -> bool {
    let Some(s) = &feed.snap else { return false };
    match kind {
        Kind::Fans => !s.sensors.fans.is_empty(),
        Kind::Liquid => s.power.is_some(),
        Kind::Agents => model::agents(s).iter().any(|a| a.busy),
        _ => false,
    }
}

/// Widget `i` of `kind` over `r` (its glass is drawn).
pub fn draw(d: &mut D, i: usize, kind: Kind, r: RectF, cx: &Ctx, m: &mut dyn Measure) {
    let Some(s) = &cx.feed.snap else {
        let ink2 = d.ink2();
        d.line(r.x + PAD, r.y + PAD, 18.0, "читаю…", d.ts(12.0, 500, ink2));
        return;
    };
    let body = RectF::new(r.x + PAD, r.y + HEAD + 8.0, r.w - 2.0 * PAD, r.h - HEAD - 8.0 - PAD);
    let tag = format!("v{i}");
    match kind {
        Kind::Pulse => rings::pulse(d, i, r, body, s, cx, m),
        Kind::Rings => rings::disks(d, i, r, body, s, cx, m),
        Kind::Cores => grid::cores(d, i, r, body, s, cx, m),
        Kind::Week => grid::week(d, r, body, cx, m),
        Kind::Wave => flow::wave(d, i, r, body, s, cx, m),
        Kind::Liquid => flow::liquid(d, i, r, body, s, cx, m),
        Kind::Gauge => dials::gauge(d, i, r, body, s, cx, m),
        Kind::Clock => dials::clock(d, &tag, r, body, s, cx, m),
        Kind::Fans => dials::fans(d, &tag, r, body, s, cx, m),
        Kind::Agents => people::agents(d, r, body, s, cx, m),
        Kind::Memmap => people::memmap(d, r, body, s, m),
        _ => {}
    }
}

/// The widget's title at the top left and `corner` at the top right in
/// `color` (secondary ink when `None`).
fn head(d: &mut D, r: RectF, title: &str, corner: &str, color: Option<Color>, m: &mut dyn Measure) {
    let (ink, ink2) = (d.ink(), d.ink2());
    let right = r.x + r.w - PAD;
    let color = color.map_or(ink2, |c| d.hue(c));
    let cw = if corner.is_empty() { 0.0 } else { d.line_right(right, r.y + 12.0, 18.0, corner, d.ts(12.0, 600, color), m) + 10.0 };
    d.line_cut(r.x + PAD, r.y + 12.0, 18.0, title, r.w - 2.0 * PAD - cw, d.ts(12.5, 650, ink), m);
}

/// Why there is nothing to draw, in the body.
fn missing(d: &mut D, body: RectF, why: &str, m: &mut dyn Measure) {
    let ink2 = d.ink2();
    d.wrap(body.x, body.y + 4.0, body.w, why, d.ts(12.0, 500, ink2), m);
}

/// `text` centred on `cx`.
fn centred(d: &mut D, cx: f32, y: f32, line: f32, text: &str, style: nova_paint::TextStyle, m: &mut dyn Measure) {
    let w = m.text_width(text, &style);
    d.line(cx - w / 2.0, y, line, text, style);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_monitor::hwmon::Fan;
    use nova_monitor::Snapshot;

    #[test]
    fn only_the_fan_liquid_and_working_agents_move_by_themselves() {
        let mut feed = Feed::default();
        assert!(!moving(Kind::Fans, &feed), "nothing read yet");
        let mut s = Snapshot::default();
        s.sensors.fans.push(Fan { name: "ЦП".into(), rpm: 1200 });
        feed.take(s);
        assert!(moving(Kind::Fans, &feed));
        assert!(!moving(Kind::Liquid, &feed), "no power counters: a still message");
        assert!(!moving(Kind::Agents, &feed), "no agents");
        assert!(!moving(Kind::Pulse, &feed) && !moving(Kind::Clock, &feed));
    }

    #[test]
    fn local_time_names_its_slot_of_the_week() {
        let l = Local { weekday: 2, hour: 5, minute: 0, second: 0 };
        assert_eq!(l.slot(), 53);
        let now = Local::at(1_700_000_000).expect("libc says the time");
        assert!(now.weekday < 7 && now.hour < 24);
    }
}

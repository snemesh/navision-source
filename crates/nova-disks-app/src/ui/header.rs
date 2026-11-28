// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The drive's header (`.dh`): its icon, its name (the user's, or the
//! friendly one) and `bus · model · serial` as the hardware says,
//! the «Системный» pill, its health pill and the round «⋯» of its menu.

use super::sidebar::drive_face;
use super::{Act, Frame, D};
use crate::model::{names, Shown};
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::{Health, Smart};
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;

const ICON: f32 = 52.0;
const PILL_H: f32 = 28.0;
const MORE: f32 = 32.0;
/// The narrowest the drive's name gets beside the pills: narrower, the
/// pills go to a row of their own under it.
const TITLE_MIN: f32 = 150.0;
/// From the icon's row to the pills' row under it.
const PILL_ROW_GAP: f32 = 10.0;

/// How a drive feels, as its health pill says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Feel {
    Fine,
    Warn,
    Unknown,
}

pub(super) fn feel(h: Option<&Health>) -> Feel {
    match h {
        None => Feel::Unknown,
        Some(h) if h.failing || !h.warnings.is_empty() || h.bad_sectors.unwrap_or(0) > 0 => Feel::Warn,
        Some(_) => Feel::Fine,
    }
}

/// The health pill's words: «Исправен · 29 °C», or why there is no health.
pub(super) fn health_text(h: Option<&Health>, smart: Smart) -> String {
    let temp = h.and_then(|h| h.temperature_c).map(|t| format!(" · {} °C", t.round() as i64)).unwrap_or_default();
    match feel(h) {
        Feel::Fine => format!("Исправен{temp}"),
        Feel::Warn => format!("Внимание{temp}"),
        Feel::Unknown => words::no_smart(smart).pill.into(),
    }
}

/// A pill's words in `st`, cut with «…» to `room` px of pill.
fn pill_w(text: &str, dot: bool, st: &nova_paint::TextStyle, m: &mut dyn Measure) -> f32 {
    24.0 + if dot { 8.0 + 7.0 } else { 0.0 } + m.text_width(text, st)
}

/// A pill `PILL_H` high from `x`, no wider than `room`: its rect.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn pill(d: &mut D, x: f32, y: f32, room: f32, text: &str, ink: Color, bg: Color, dot: Option<Color>, m: &mut dyn Measure) -> RectF {
    let st = d.ts(12.0, 600, ink);
    let dot_w = if dot.is_some() { 8.0 + 7.0 } else { 0.0 };
    let text = m.ellipsize(text, room - 24.0 - dot_w, &st);
    let w = pill_w(&text, dot.is_some(), &st, m);
    let r = RectF::new(x, y, w, PILL_H);
    d.fill("hp", r, PILL_H / 2.0, bg);
    let mut x = r.x + 12.0;
    if let Some(c) = dot {
        let dr = RectF::new(x, y + (PILL_H - 8.0) / 2.0, 8.0, 8.0);
        if c != d.ink3() {
            d.drops("hp-dot", dr, 4.0, &[(0.0, 0.0, 3.0, c.with_alpha(0.22))]);
        }
        d.plate("hp-dot", dr, PlateStyle::fill(4.0, c, c));
        x += dot_w;
    }
    d.line(x, y, PILL_H, text, st);
    r
}

/// Where the header's pills (`widths`, in reading order) go: beside the
/// name, the last just before «⋯», while the name keeps [`TITLE_MIN`];
/// else on a row of their own under it from the pane's left edge. The x
/// of each pill's left edge and whether they had to move down.
pub(super) fn place_pills(widths: &[f32], x: f32, w: f32) -> (Vec<f32>, bool) {
    let all: f32 = widths.iter().sum::<f32>() + 8.0 * widths.len().saturating_sub(1) as f32;
    let right = x + w - MORE - 8.0;
    let beside = right - all - 8.0 - 6.0 - (x + ICON + 14.0) >= TITLE_MIN;
    let mut at = if beside { right - all } else { x };
    let xs = widths
        .iter()
        .map(|pw| {
            let px = at;
            at += pw + 8.0;
            px
        })
        .collect();
    (xs, !beside)
}

/// The header from `y`; returns its bottom.
pub(super) fn header(d: &mut D, f: &Frame, s: &Shown, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let drive = s.drive;
    let kind = if s.image { names::Kind::Image } else { names::kind(drive) };
    let (fill, glyph) = drive_face(d, kind);
    d.app_icon(RectF::new(x, y, ICON, ICON), fill, glyph, 24.0);
    let more = RectF::new(x + w - MORE, y + (ICON - MORE) / 2.0, MORE, MORE);
    d.round(more, Icon::More, Act::More);
    // Right to left: «⋯», health, «Системный» — in reading order here.
    let mut pills: Vec<(String, Color, Color, Option<Color>)> = Vec::new();
    if drive.system {
        let v = d.violet();
        pills.push(("Системный".into(), if d.dark { d.theme.accent.focus_on[0] } else { v }, v.with_alpha(0.12), None));
    }
    if !s.image {
        let h = drive.health.as_ref();
        let (dot, ink) = match feel(h) {
            Feel::Fine => (d.success()[1], d.ink()),
            Feel::Warn => (d.theme.accent.warning, d.ink()),
            Feel::Unknown => (d.ink3(), d.ink()),
        };
        let bg = if d.dark { Color::WHITE.with_alpha(0.08) } else { d.gl_sh().with_alpha(0.07) };
        pills.push((health_text(h, drive.smart), ink, bg, Some(dot)));
    }
    let st = d.ts(12.0, 600, d.ink());
    let widths: Vec<f32> = pills.iter().map(|(t, _, _, dot)| pill_w(t, dot.is_some(), &st, m)).collect();
    let (xs, below) = place_pills(&widths, x, w);
    let py = if below { y + ICON + PILL_ROW_GAP } else { y + (ICON - PILL_H) / 2.0 };
    let mut right = more.x - 8.0;
    for ((text, ink, bg, dot), px) in pills.iter().zip(xs) {
        // Under the name the row ends at the pane's edge; the last pill is cut to it.
        let room = if below { x + w - px } else { f32::INFINITY };
        let r = pill(d, px, py, room, text, *ink, *bg, *dot, m);
        right = right.min(r.x - 8.0);
    }
    let tx = x + ICON + 14.0;
    let right = if below { more.x - 8.0 } else { right };
    let tw = (right - 6.0 - tx).max(0.0);
    let title = d.ts(22.0, 650, d.ink());
    let shown = if s.image { drive.name() } else { f.aliases.display(drive) };
    let name = m.ellipsize(&shown, tw, &title);
    d.line(tx, y + 4.0, 28.0, name, title);
    let about = if s.image {
        format!("образ · {} · {}", drive.device, drive.serial)
    } else {
        [words::bus(drive), drive.model.clone(), drive.serial.clone()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
    };
    let eb = d.mono(11.0, 500, d.ink2(), 0.14);
    let about = m.ellipsize(&about.to_uppercase(), tw, &eb);
    d.line(tx, y + 34.0, 14.0, about, eb);
    if below && !pills.is_empty() { py + PILL_H } else { y + ICON }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pills_leave_the_name_its_room_or_go_under_it() {
        // A wide pane: beside the name, right to left before «⋯».
        let (xs, below) = place_pills(&[100.0, 130.0], 0.0, 700.0);
        assert!(!below);
        assert_eq!(xs, [700.0 - MORE - 8.0 - 130.0 - 8.0 - 100.0, 700.0 - MORE - 8.0 - 130.0]);
        // A narrow one: under it, left to right, the name keeping the row.
        let (xs, below) = place_pills(&[100.0, 130.0], 10.0, 380.0);
        assert!(below);
        assert_eq!(xs, [10.0, 118.0]);
    }

    #[test]
    fn health_reads_like_the_mockup() {
        let h = Health { temperature_c: Some(28.9), ..Health::default() };
        assert_eq!(health_text(Some(&h), Smart::Read), "Исправен · 29 °C");
        let bad = Health { bad_sectors: Some(3), ..Health::default() };
        assert_eq!((feel(Some(&bad)), health_text(Some(&bad), Smart::Read).as_str()), (Feel::Warn, "Внимание"));
        assert_eq!(health_text(None, Smart::NotRead), "SMART не считан");
        assert_eq!(health_text(None, Smart::Unsupported), "SMART не виден");
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar (`.dk-side`): drives inside the machine, drives plugged in,
//! attached images, a row each with its round icon, name, size and a thin
//! meter of how full it is; «Подключить образ…» at the bottom.

use super::{Act, Frame, D};
use crate::model::{names, Group, Target};
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::Drive;
use nova_paint::button::Size;
use nova_paint::{Icon, Ids, PlateStyle, Prim, Tint};
use nova_theme::Color;

const ROW: f32 = 62.0;
const ICON: f32 = 36.0;

/// The round icon of a drive: its colours and glyph.
pub(super) fn drive_face(d: &D, kind: names::Kind) -> ([Color; 2], Icon) {
    let c = &d.theme.drive;
    match kind {
        names::Kind::Nvme => (c.nvme, Icon::Nvme),
        names::Kind::Hdd => (c.hdd, Icon::Hdd),
        names::Kind::Ssd => (c.ssd, Icon::Ssd),
        names::Kind::Usb => (c.usb, Icon::Usb),
        names::Kind::Image => (d.theme.drive.hdd, Icon::Image),
    }
}

/// A thin meter in `r`: `share` filled with the accent, or hatched when unknown.
pub(super) fn meter(d: &mut D, r: RectF, share: Option<f32>) {
    let track = d.p.track;
    d.fill("mini", r, r.h / 2.0, track);
    match share {
        Some(s) => {
            let w = (r.w * s.clamp(0.015, 1.0)).max(r.h);
            let style = PlateStyle { across: true, ..PlateStyle::fill(r.h / 2.0, d.acc[0], d.acc[1]) };
            d.plate("mini-fill", RectF::new(r.x, r.y, w, r.h), style);
        }
        None => {
            let hatch = d.hatch();
            let b = d.pixels.hatch(r.w, r.h, r.h / 2.0, 5.0, 2.0, hatch, d.scale);
            d.out.push(Prim::Bitmap { rect: r, bitmap: b, src: None });
        }
    }
}

#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn row(d: &mut D, f: &Frame, drive: &Drive, kind: names::Kind, target: &Target, x: f32, y: f32, w: f32, m: &mut dyn Measure) {
    let r = RectF::new(x, y, w, ROW);
    let chosen = f.target == Some(target);
    // A row's plates are named by its drive: a tint lit on one leaves the others'.
    let was = d.ids.item(Some(Ids::key(target)));
    if chosen || d.hovered(r) {
        let c = d.row_tint(chosen);
        d.fill("drv", r, 14.0, c);
    }
    let (fill, glyph) = drive_face(d, kind);
    d.app_icon(RectF::new(x + 10.0, y + (ROW - ICON) / 2.0, ICON, ICON), fill, glyph, 18.0);
    let tx = x + 10.0 + ICON + 10.0;
    let tw = w - 20.0 - ICON - 10.0;
    let name = d.ts(13.5, 600, d.ink());
    let shown = if kind == names::Kind::Image { drive.name() } else { f.aliases.display(drive) };
    let n = m.ellipsize(&shown, tw, &name);
    d.line(tx, y + 8.0, 18.0, n, name);
    let sub = if kind == names::Kind::Image {
        format!("{} · образ", nova_words::size(drive.size))
    } else if drive.is_empty() {
        format!("{} · не размечен", nova_words::size(drive.size))
    } else {
        let bus = words::bus_short(drive);
        if bus.is_empty() { nova_words::size(drive.size) } else { format!("{} · {bus}", nova_words::size(drive.size)) }
    };
    let small = d.ts(12.0, 400, d.ink2());
    let s = m.ellipsize(&sub, tw, &small);
    d.line(tx, y + 28.0, 16.0, s, small);
    let share = names::usage(f.snap, drive).map(|(used, total)| used as f32 / total as f32);
    meter(d, RectF::new(tx, y + 50.0, tw, 4.0), share);
    d.hit(r, Act::Row(target.clone()));
    d.ids.item(was);
}

pub(super) fn sidebar(d: &mut D, f: &Frame, r: RectF, m: &mut dyn Measure) {
    let line = d.p.line;
    d.fill("side-line", RectF::new(r.x + r.w, r.y, 1.0, r.h), 0.0, line);
    let (x, w) = (r.x + 10.0, r.w - 20.0);
    let mut y = r.y + 2.0;
    let eyebrow = |d: &mut D, y: &mut f32, text: &str| {
        let c = d.ink2();
        d.eyebrow(x + 10.0, *y + 10.0, 10.5, text, c);
        *y += 30.0 + 2.0;
    };
    let mut images = false;
    for group in [Group::Internal, Group::External, Group::Images] {
        let rows: Vec<&Target> = f.rows.iter().filter(|(g, _)| *g == group).map(|(_, t)| t).collect();
        if group == Group::Images {
            eyebrow(d, &mut y, "Образы");
            images = !rows.is_empty();
        } else if rows.is_empty() {
            continue;
        } else {
            eyebrow(d, &mut y, if group == Group::Internal { "Внутренние" } else { "Внешние" });
        }
        for t in rows {
            let found = match t {
                Target::Drive(id) => f.snap.drive(id).map(|dr| (dr, names::kind(dr))),
                Target::Image(id) => f.images.iter().find(|dr| &dr.id == id).map(|dr| (dr, names::Kind::Image)),
            };
            if let Some((dr, kind)) = found {
                row(d, f, dr, kind, t, x, y, w, m);
                y += ROW + 2.0;
            }
        }
    }
    if !images {
        let st = d.ts(12.5, 400, d.ink2());
        d.line(x + 10.0, y, 18.0, "Нет подключённых образов", st);
    }
    let by = r.y + r.h - 12.0 - Size::M.height();
    let label = "Подключить образ…";
    // A sidebar too narrow for the words keeps the button as its «+».
    if d.button_w(label, Size::M, true, m) <= r.w - 32.0 {
        d.button(r.x + 16.0, by, label, Size::M, Some(Icon::Plus), Tint::Clear, Act::Attach, m);
    } else {
        d.round(RectF::new(r.x + 16.0, by, Size::M.height(), Size::M.height()), Icon::Plus, Act::Attach);
    }
}

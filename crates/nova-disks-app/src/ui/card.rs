// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The card under the bar: the chosen volume (`.vc`: its name and
//! filesystem, size, mount point, device, partition and UUID, a usage
//! ring, notes, a running job and its actions; a double click on the name
//! renames it), or an empty disk's or free space's invitation to partition
//! it (`.empty`).

use super::{Act, Frame, D};
use crate::model::actions::{self, Mount};
use crate::model::why::{self, CardButton};
use crate::model::{names, Shown};
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::Volume;
use nova_paint::button::Size;
use nova_paint::{Icon, PlateStyle, Prim, Tint};
use nova_theme::Color;

const RING: f32 = 104.0;
const ROW: f32 = 19.0;
const ROW_GAP: f32 = 5.0;
/// The narrowest the facts beside the ring get: a narrower card shows
/// them without the ring (the summary under the bar says how full it is).
const TEXT_MIN: f32 = 200.0;

/// The width of the card's facts and whether the ring is beside them, in
/// a card `iw` wide inside.
fn text_room(iw: f32) -> (f32, bool) {
    let beside = iw - RING - 18.0;
    if beside >= TEXT_MIN { (beside, true) } else { (iw, false) }
}

/// The card from `y`; returns its bottom.
pub(super) fn card(d: &mut D, f: &Frame, s: &Shown, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    match (s.part(), s.volume(f.snap)) {
        (Some(part), Some(vol)) => volume(d, f, s, part, vol, x, y, w, m),
        _ => empty(d, f, s, x, y, w, m),
    }
}

/// How wide the fs badge of `kind` is.
fn badge_w(d: &D, kind: &str, m: &mut dyn Measure) -> f32 {
    m.text_width(&words::fs_name(kind), &d.mono(11.0, 500, Color::WHITE, 0.04)) + 18.0
}

/// The fs badge (`.fsb`): white mono on the filesystem's gradient.
fn badge(d: &mut D, x: f32, cy: f32, kind: &str, m: &mut dyn Measure) -> f32 {
    let st = d.mono(11.0, 500, Color::WHITE, 0.04);
    let label = words::fs_name(kind);
    let w = m.text_width(&label, &st) + 18.0;
    let [top, deep] = d.theme.fs.of(kind).unwrap_or(d.theme.fs.apfs);
    let r = RectF::new(x, cy - 11.0, w, 22.0);
    d.plate("fsb", r, PlateStyle::fill(11.0, top, deep));
    d.line(x + 9.0, r.y, 22.0, label, st);
    w
}

#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn volume(d: &mut D, f: &Frame, s: &Shown, part: &Volume, vol: &Volume, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let acts = actions::card(f.snap, part, vol);
    let job = actions::job(f.snap, &[&vol.id, &part.id, &s.drive.id, &s.drive.block]);
    let inside = !std::ptr::eq(part, vol);
    let notes: Vec<(Icon, &str)> = [
        acts.system.then_some((Icon::Shield, "С этого тома работает Ubuntu: форматировать и отмонтировать его нельзя, проверка — после перезагрузки.")),
        acts.note.map(|n| (Icon::Alert, n)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let (pad_t, pad_x, pad_b) = (18.0, 20.0, 16.0);
    let (button_size, icons, flowed) = action_rows(d, &acts, w - 2.0 * pad_x, m);
    let (text_w, ring_on) = text_room(w - 2.0 * pad_x);
    let top_h = (24.0 + 10.0 + 5.0 * ROW + 4.0 * ROW_GAP).max(if ring_on { RING } else { 0.0 });
    let h = pad_t + top_h + 14.0 + job.map_or(0.0, |_| 30.0 + 14.0) + notes.len() as f32 * (18.0 + 14.0) + 32.0 + (flowed.count - 1) as f32 * ACTION_ROW + pad_b;
    let r = RectF::new(x, y, w, h);
    d.tile("vc", r, 22.0);
    d.hit(r, Act::Nothing);
    let (ix, iw) = (x + pad_x, w - 2.0 * pad_x);
    let mut cy = y + pad_t;
    // Title: «ubuntu-lv в разделе 3» and the filesystem badge.
    let kind = names::content_kind(vol);
    let title = if inside { names::volume_name(vol) } else { names::part_name(part) };
    let ts = d.ts(17.0, 650, d.ink());
    let t = m.ellipsize(&title, text_w * 0.6, &ts);
    let mut tx = ix;
    d.line(tx, cy, 24.0, t.clone(), ts);
    d.hit(RectF::new(tx, cy, m.text_width(&t, &ts), 24.0), Act::Title);
    tx += m.text_width(&t, &ts) + 8.0;
    // «в разделе 3» and the badge after the name while they fit beside it.
    let end = ix + text_w;
    let fs = if kind.is_empty() { 0.0 } else { badge_w(d, &kind, m) };
    if inside {
        if let Some(p) = &part.partition {
            let ms = d.ts(17.0, 500, d.ink2());
            let more = format!("в разделе {}", p.number);
            let mw = m.text_width(&more, &ms);
            if tx + mw + if fs > 0.0 { 8.0 + fs } else { 0.0 } <= end {
                d.line(tx, cy, 24.0, more.clone(), ms);
                tx += mw + 8.0;
            }
        }
    }
    if fs > 0.0 && tx + fs <= end {
        badge(d, tx, cy + 12.0, &kind, m);
    }
    cy += 24.0 + 10.0;
    // The facts, label and value.
    let size = match vol.usage.filter(|_| vol.is_mounted()) {
        Some(u) => format!("{} · свободно {}", nova_words::size(vol.size), nova_words::size(u.free)),
        None => nova_words::size(vol.size),
    };
    let mounted = vol.mount_points.first().cloned().unwrap_or_else(|| "нет".into());
    let device = if vol.preferred.is_empty() { vol.device.clone() } else { vol.preferred.clone() };
    let uuid = if vol.uuid.is_empty() { "—".to_string() } else { vol.uuid.clone() };
    let rows = [("Размер", size, false), ("Смонтирован", mounted, vol.is_mounted()), ("Устройство", device, true), ("Раздел", names::part_line(part), false), ("UUID", uuid, true)];
    let label = d.ts(13.0, 400, d.ink2());
    let lw = rows.iter().map(|(l, ..)| m.text_width(l, &label)).fold(0.0, f32::max);
    for (l, value, mono) in rows {
        d.line(ix, cy, ROW, l, label);
        let st = if mono { d.mono(12.0, 400, d.ink(), 0.0) } else { d.ts(13.0, 400, d.ink()) };
        let v = m.ellipsize(&value, text_w - lw - 14.0, &st);
        d.line(ix + lw + 14.0, cy, ROW, v, st);
        cy += ROW + ROW_GAP;
    }
    if ring_on {
        ring(d, RectF::new(ix + iw - RING, y + pad_t, RING, RING), vol, &kind, m);
    }
    cy = y + pad_t + top_h + 14.0;
    if let Some(j) = job {
        let jl = d.ts(12.5, 600, d.ink());
        d.line(ix, cy, 18.0, words::job(&j.operation), jl);
        let pct = crate::image_words::progress(j);
        let ps = d.ts(12.5, 500, d.ink2());
        let mut right = ix + iw;
        if j.cancelable {
            let bw = d.button_w("Отменить", Size::S, false, m);
            right -= bw;
            d.button(right, cy - 5.0, "Отменить", Size::S, None, Tint::Clear, Act::CancelJob(j.id.clone()), m);
            right -= 10.0;
        }
        let pw = m.text_width(&pct, &ps);
        d.line(right - pw, cy, 18.0, pct, ps);
        let bar = RectF::new(ix, cy + 24.0, iw, 6.0);
        let track = d.p.track;
        d.fill("job", bar, 3.0, track);
        if let Some(p) = j.progress {
            let style = PlateStyle { across: true, ..PlateStyle::fill(3.0, d.acc[0], d.acc[1]) };
            d.plate("job-fill", RectF::new(bar.x, bar.y, (bar.w * p as f32).max(6.0), 6.0), style);
        }
        cy += 30.0 + 14.0;
    }
    for (icon, text) in notes {
        let c = if icon == Icon::Shield { d.violet() } else { d.ink2() };
        d.icon(RectF::new(ix, cy + 1.5, 15.0, 15.0), icon, c);
        let ns = d.ts(12.5, 500, d.ink2());
        let t = m.ellipsize(text, iw - 23.0, &ns);
        d.line(ix + 23.0, cy, 18.0, t, ns);
        cy += 18.0 + 14.0;
    }
    // Actions: mount, check, format, size, name; Помощник and «Открыть» right.
    let busy = (f.busy)(&vol.id) || (f.busy)(&part.id) || job.is_some();
    let (label, icon, act, live, which) = match acts.mount {
        Mount::Unmount(ok) => ("Отмонтировать", Icon::Eject, Act::Unmount, ok, CardButton::Unmount),
        Mount::Mount(ok) => ("Смонтировать", Icon::Play, Act::Mount, ok, CardButton::Mount),
    };
    let buttons = [
        (label, icon, act, live, which),
        ("Проверить…", Icon::Wrench, Act::Check, acts.check, CardButton::Check),
        ("Форматировать…", Icon::Eraser, Act::Format, acts.format, CardButton::Format),
        ("Размер…", Icon::Resize, Act::Resize, acts.resize, CardButton::Resize),
        ("Переименовать…", Icon::Edit, Act::Rename, acts.rename, CardButton::Rename),
    ];
    let mut placed = flowed.at.iter();
    for (label, icon, act, live, which) in buttons {
        let Some(&(bx, row)) = placed.next() else { break };
        let by = cy + row as f32 * ACTION_ROW + (Size::M.height() - button_size.height()) / 2.0;
        let dead = if busy { Some(why::BUSY.to_string()) } else { (!live).then(|| why::card(f.snap, part, vol, which)) };
        d.button_or(ix + bx, by, label, button_size, icons.then_some(icon), Tint::Clear, act, dead, m);
    }
    if let Some(row) = flowed.open {
        let cy = cy + row as f32 * ACTION_ROW;
        // A card too narrow for both at their size: «Открыть» without its icon.
        let icon = d.button_w("Открыть", Size::M, true, m) + 8.0 + 32.0 <= iw;
        let ow = d.button_w("Открыть", Size::M, icon, m);
        let ox = ix + iw - ow;
        let pri = Tint::Accent(d.acc[1]);
        d.button(ox, cy, "Открыть", Size::M, icon.then_some(Icon::Folder), pri, Act::Open, m);
        d.round(RectF::new(ox - 8.0 - 32.0, cy, 32.0, 32.0), Icon::Spark, Act::Ask);
    }
    y + h
}

/// From one row of the card's actions to the next.
const ACTION_ROW: f32 = 40.0;
/// Between two buttons of a row.
const ACTION_GAP: f32 = 8.0;

/// The labels of the card's five buttons, as `volume` draws them.
fn action_labels(acts: &actions::Card) -> [&'static str; 5] {
    let mount = if matches!(acts.mount, Mount::Unmount(_)) { "Отмонтировать" } else { "Смонтировать" };
    [mount, "Проверить…", "Форматировать…", "Размер…", "Переименовать…"]
}

/// How the card's actions are laid out in a row `iw` wide: the five
/// buttons' size, whether they keep their icons, and their rows. The
/// fewest rows win, and of those the biggest buttons: a narrow card drops
/// the icons, then makes them smaller, before Помощник and «Открыть» go to
/// a row of their own; narrower still, the buttons flow over rows too.
fn action_rows(d: &D, acts: &actions::Card, iw: f32, m: &mut dyn Measure) -> (Size, bool, Rows) {
    let labels = action_labels(acts);
    let right = acts.open.is_some().then(|| d.button_w("Открыть", Size::M, true, m) + 8.0 + 32.0 + 16.0);
    let mut best: Option<(Size, bool, Rows)> = None;
    for (size, icons) in [(Size::M, true), (Size::M, false), (Size::S, false)] {
        let rows = flow(&labels.map(|l| d.button_w(l, size, icons, m)), iw, right);
        if best.as_ref().is_none_or(|b| rows.count < b.2.count) {
            best = Some((size, icons, rows));
        }
    }
    best.expect("three choices were tried")
}

/// Where buttons `widths` wide go in rows `iw` wide: each one's x and row.
/// `right`: the width of what ends the last row at its right edge
/// (Помощник and «Открыть» with the room before them), which takes a row of
/// its own when the last one has no room for it.
#[derive(Debug, PartialEq)]
struct Rows {
    at: Vec<(f32, usize)>,
    open: Option<usize>,
    count: usize,
}

fn flow(widths: &[f32], iw: f32, right: Option<f32>) -> Rows {
    let (mut at, mut x, mut row) = (Vec::new(), 0.0, 0);
    for &w in widths {
        if x > 0.0 && x + w > iw {
            row += 1;
            x = 0.0;
        }
        at.push((x, row));
        x += w + ACTION_GAP;
    }
    let open = right.map(|r| if x + r <= iw { row } else { row + 1 });
    Rows { at, open, count: open.unwrap_or(row).max(row) + 1 }
}

/// The usage ring: how full a mounted volume is, or why it is not.
fn ring(d: &mut D, r: RectF, vol: &Volume, kind: &str, m: &mut dyn Measure) {
    let track = d.p.track;
    let used = vol.usage.filter(|u| vol.is_mounted() && u.total > 0).map(|u| u.used() as f32 / u.total as f32);
    let b = d.pixels.ring(RING, 9.0, used, track, d.acc, d.scale);
    d.out.push(Prim::Bitmap { rect: r, bitmap: b, src: None });
    match used {
        Some(u) => {
            let pct = (u * 100.0).round() as i64;
            let big = if u < 0.01 { "<1%".to_string() } else { format!("{pct}%") };
            let bs = d.ts(22.0, 700, d.ink());
            let ss = d.ts(11.0, 500, d.ink2());
            let (bw, sw) = (m.text_width(&big, &bs), m.text_width("занято", &ss));
            let top = r.y + (r.h - 40.0) / 2.0;
            d.line(r.x + (r.w - bw) / 2.0, top, 26.0, big, bs);
            d.line(r.x + (r.w - sw) / 2.0, top + 26.0, 14.0, "занято", ss);
        }
        None => {
            let why = if kind == "apfs" { "не читается" } else { "не смонтирован" };
            let ss = d.ts(11.0, 500, d.ink2());
            let sw = m.text_width(why, &ss);
            d.line(r.x + (r.w - sw) / 2.0, r.y + (r.h - 14.0) / 2.0, 14.0, why, ss);
        }
    }
}

/// An empty disk: partition it; free space: make a partition there.
fn empty(d: &mut D, f: &Frame, s: &Shown, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let whole = s.drive.is_empty();
    let (title, text, button, act) = if whole {
        ("Диск пустой", "На нём нет таблицы разделов и данных. Разметьте его: NovaOS создаст таблицу GPT и раздел на весь диск, который можно сразу смонтировать.", "Разметить диск…", Act::Partition)
    } else {
        ("Свободное место", "Здесь можно создать новый раздел.", "Создать раздел…", Act::NewPartition)
    };
    let ps = d.ts(13.5, 400, d.ink2());
    // `max-width: 46ch` of Inter 13.5.
    let lines = nova_paint::wrap::lines(text, (w - 48.0).min(382.0), usize::MAX, &ps, m).lines;
    let icon_h = if whole { 52.0 + 8.0 + 6.0 } else { 0.0 };
    let h = 26.0 + icon_h + 24.0 + 8.0 + lines.len() as f32 * 20.0 + 10.0 + 8.0 + 40.0 + 26.0;
    let r = RectF::new(x, y, w, h);
    d.tile("empty", r, 22.0);
    d.hit(r, Act::Nothing);
    let cx = x + w / 2.0;
    let mut cy = y + 26.0;
    if whole {
        let kind = names::kind(s.drive);
        let (fill, _) = super::sidebar::drive_face(d, kind);
        d.app_icon(RectF::new(cx - 26.0, cy, 52.0, 52.0), fill, Icon::Table, 22.0);
        cy += 52.0 + 8.0 + 6.0;
    }
    let ts = d.ts(17.0, 650, d.ink());
    let title = m.ellipsize(title, w - 48.0, &ts);
    let tw = m.text_width(&title, &ts);
    d.line(cx - tw / 2.0, cy, 24.0, title, ts);
    cy += 24.0 + 8.0;
    for l in lines {
        let lw = m.text_width(&l, &ps);
        d.line(cx - lw / 2.0, cy, 20.0, l, ps);
        cy += 20.0;
    }
    cy += 10.0 + 8.0;
    // A restore from an image runs on the whole disk: its job instead.
    if let Some(j) = actions::job(f.snap, &[&s.drive.id, &s.drive.block]) {
        let jw = w - 40.0;
        super::job::row(d, j, cx - jw / 2.0, cy + (40.0 - super::job::H) / 2.0, jw, m);
        return y + h;
    }
    // The biggest button the card has room for.
    let size = [Size::L, Size::M, Size::S].into_iter().find(|&z| d.button_w(button, z, true, m) <= w - 40.0).unwrap_or(Size::S);
    let bw = d.button_w(button, size, true, m);
    let pri = Tint::Accent(d.acc[1]);
    d.button(cx - bw / 2.0, cy, button, size, Some(Icon::Plus), pri, act, m);
    y + h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_card_shows_its_facts_without_the_ring() {
        assert_eq!(text_room(500.0), (500.0 - RING - 18.0, true));
        assert_eq!(text_room(RING + 18.0 + TEXT_MIN), (TEXT_MIN, true));
        assert_eq!(text_room(300.0), (300.0, false), "the facts take the card's width");
    }

    #[test]
    fn actions_keep_one_row_while_it_has_room() {
        let rows = flow(&[100.0, 100.0], 400.0, Some(150.0));
        assert_eq!(rows, Rows { at: vec![(0.0, 0), (108.0, 0)], open: Some(0), count: 1 });
    }

    #[test]
    fn a_narrow_card_gives_open_a_row_of_its_own() {
        let rows = flow(&[100.0, 100.0], 300.0, Some(150.0));
        assert_eq!((rows.open, rows.count), (Some(1), 2));
        assert!(rows.at.iter().all(|&(_, row)| row == 0));
    }

    #[test]
    fn buttons_wider_than_the_card_flow_onto_the_next_row_and_never_past_its_edge() {
        let widths = [120.0, 100.0, 130.0, 80.0, 130.0];
        let rows = flow(&widths, 380.0, Some(160.0));
        for (&(x, _), w) in rows.at.iter().zip(widths) {
            assert!(x + w <= 380.0, "a button ends at {} in a 380 px row", x + w);
        }
        assert_eq!(rows.at.iter().map(|a| a.1).collect::<Vec<_>>(), [0, 0, 0, 1, 1]);
        // 80 + 8 + 130 + 8 leaves 154 of 380: «Открыть» (160) goes below.
        assert_eq!((rows.open, rows.count), (Some(2), 3));
        let alone = flow(&widths, 380.0, None);
        assert_eq!((alone.open, alone.count), (None, 2));
    }
}

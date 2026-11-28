// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The capacity bar (`.cap`): a groove with a glass plate per partition,
//! as wide as its share of the disk but never under 78 px, the used part
//! filled with its filesystem's colour and free space hatched; under an
//! LVM or LUKS partition a second bar of what is built on it; then the
//! summary line.

use super::{Act, Frame, D};
use crate::model::{names, Shown};
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::{Piece, Volume};
use nova_paint::{PlateStyle, Prim, Thin};
use nova_theme::Color;

/// The narrowest plate: EFI's 1 GB of a 2 TB disk must still be seen.
pub const MIN: f32 = 78.0;
const GAP: f32 = 4.0;
const BAR: (f32, f32, f32) = (68.0, 5.0, 20.0);
const NEST: (f32, f32, f32) = (44.0, 4.0, 16.0);

/// The widths of plates for pieces of `sizes` bytes in `avail` px with
/// `gap` between them: by share, the small ones at `min` and the rest
/// sharing what is left. When even `min` each does not fit, all are equal.
pub fn widths(sizes: &[u64], avail: f32, min: f32, gap: f32) -> Vec<f32> {
    let n = sizes.len();
    if n == 0 {
        return Vec::new();
    }
    let room = (avail - gap * (n as f32 - 1.0)).max(0.0);
    if min * n as f32 >= room {
        return vec![room / n as f32; n];
    }
    // Pieces under `min` by share get `min`; doing so can push others under
    // it, so repeat until none changes.
    let mut small = vec![false; n];
    loop {
        let fixed = small.iter().filter(|s| **s).count() as f32 * min;
        let rest: f64 = sizes.iter().zip(&small).filter(|(_, s)| !**s).map(|(&z, _)| z as f64).sum::<f64>().max(1.0);
        let mut changed = false;
        for i in 0..n {
            if !small[i] && (sizes[i] as f64 / rest * f64::from(room - fixed)) < f64::from(min) {
                small[i] = true;
                changed = true;
            }
        }
        if !changed {
            return (0..n).map(|i| if small[i] { min } else { (sizes[i] as f64 / rest * f64::from(room - fixed)) as f32 }).collect();
        }
    }
}

/// What a plate `w` wide says: its name (cut to fit, or the filesystem's
/// when not even a letter fits) and «ФС · size», or the size alone.
pub fn labels(name: &str, fs: &str, size: u64, w: f32, m: &mut dyn Measure, title: &nova_paint::TextStyle, small: &nova_paint::TextStyle) -> (String, String) {
    let room = w - 18.0;
    let mut t = m.ellipsize(name, room, title);
    if t.chars().count() < 3 && !fs.is_empty() {
        t = m.ellipsize(&words::fs_name(fs), room, title);
    }
    let full = format!("{} · {}", words::fs_name(fs), nova_words::size(size));
    let sub = if !fs.is_empty() && w > 120.0 && m.text_width(&full, small) <= room { full } else { m.ellipsize(&nova_words::size(size), room, small) };
    (t, sub)
}

/// How full a volume is, when it is mounted.
fn share(v: &Volume) -> Option<f32> {
    v.usage.filter(|u| v.is_mounted() && u.total > 0).map(|u| u.used() as f32 / u.total as f32)
}

/// One plate: glass tinted with `fs`'s colour, `fill` of it used.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn plate(d: &mut D, r: RectF, radius: f32, fs: &str, fill: Option<f32>, text: (String, String), chosen: bool, act: Act) {
    let hover = d.hovered(r);
    let r = if hover { RectF::new(r.x, r.y - 1.0, r.w, r.h) } else { r };
    let [top, deep] = d.theme.fs.of(fs).unwrap_or(d.theme.fs.ext4);
    let (rim, ring, sh, base) = d.glass_k();
    if chosen {
        let a = d.acc[1];
        d.drops("sg-sel", r, radius, &[(0.0, 0.0, 2.0, a), (0.0, 0.0, 5.0, a.with_alpha(0.22))]);
    }
    d.drops("sg", r, radius, &[(1.0, 4.0, -1.0, d.gl_sh().with_alpha(sh * 1.4))]);
    // `color-mix(in srgb, fs 16%, rgba(255,255,255,plate))`.
    let a = 0.16 + 0.84 * base;
    let glass = deep.mix(Color::WHITE, 0.84 * base / a).with_alpha(a);
    let style = PlateStyle { rim: Color::WHITE.with_alpha(rim * 0.8), outline: d.gl_edge().with_alpha(ring * 0.9), ..PlateStyle::fill(radius, glass, glass) };
    d.plate("sg", r, style);
    let used = fill.unwrap_or(0.0).clamp(0.0, 1.0) * r.w;
    if used >= 1.0 {
        let style = PlateStyle { rim: Color::WHITE.with_alpha(0.35), ..PlateStyle::fill(radius, top, deep) };
        let ends = |w: f32| RectF::new(r.x, r.y, w, r.h);
        if used >= r.w - 0.5 {
            d.plate("sg-used", ends(used), style);
        } else if used <= 2.0 * radius {
            // Shorter than its rounded end: that end, cut where it stops.
            let b = d.pixels.start(used, r.h, radius, [top, deep], d.scale);
            d.out.push(Prim::Bitmap { rect: ends(used), bitmap: b, src: None });
        } else {
            // A rounded left end and a straight right edge, as `overflow: hidden` cuts it.
            d.plate("sg-used", ends(2.0 * radius), style);
            d.plate("sg-used", RectF::new(r.x + radius, r.y, used - radius, r.h), PlateStyle { radius: 0.0, ..style });
        }
    }
    let on_fill = used > 130.0;
    let tst = d.ts(12.5, 600, if on_fill { Color::WHITE } else { d.ink() });
    let sst = d.mono(11.0, 500, if on_fill { Color::WHITE.with_alpha(0.86) } else { d.ink2() }, 0.0);
    let ty = r.y + (r.h - 31.0) / 2.0;
    d.line(r.x + 10.0, ty, 16.0, text.0, tst);
    d.line(r.x + 10.0, ty + 17.0, 14.0, text.1, sst);
    d.hit(r, act);
}

/// Free space or an unallocated disk: hatching inside a hairline.
fn free(d: &mut D, r: RectF, radius: f32, whole: bool, size: u64, act: Act) {
    let hatch = d.hatch();
    let b = d.pixels.hatch(r.w, r.h, radius, 8.0, 2.0, hatch, d.scale);
    d.out.push(Prim::Bitmap { rect: r, bitmap: b, src: None });
    d.plate("sg-free", r, PlateStyle { ring: hatch, ring_w: 1.0, ..PlateStyle::fill(radius, Color::TRANSPARENT, Color::TRANSPARENT) });
    let ty = r.y + (r.h - 31.0) / 2.0;
    let tst = d.ts(12.5, 600, d.ink2());
    let sst = d.mono(11.0, 500, d.ink2(), 0.0);
    d.line(r.x + 10.0, ty, 16.0, if whole { "Не размечено" } else { "Свободно" }, tst);
    d.line(r.x + 10.0, ty + 17.0, 14.0, nova_words::size(size), sst);
    d.hit(r, act);
}

/// The groove of a bar `h` high with corners `radius` at `r`.
fn groove(d: &mut D, r: RectF, radius: f32) {
    let g = Thin::groove(r.h, None, &d.ground());
    let mut prims = g.prims(&format!("cap-{}-{}", r.x, r.y), r);
    for p in &mut prims {
        match p {
            Prim::Plate { style, .. } => style.radius = radius,
            Prim::Shadow { style, .. } => style.radius = radius,
            _ => {}
        }
    }
    d.out.extend(prims);
}

/// The bars and the summary from `y`; returns the bottom.
pub(super) fn bars(d: &mut D, f: &Frame, s: &Shown, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let (h, pad, radius) = BAR;
    groove(d, RectF::new(x, y, w, h), radius);
    let sizes: Vec<u64> = s.segments.iter().map(|g| g.size).collect();
    let ws = widths(&sizes, w - 2.0 * pad, MIN, GAP);
    let title = d.ts(12.5, 600, d.ink());
    let small = d.mono(11.0, 500, d.ink2(), 0.0);
    let mut px = x + pad;
    for (i, (seg, &pw)) in s.segments.iter().zip(&ws).enumerate() {
        let r = RectF::new(px, y + pad, pw, h - 2.0 * pad);
        match seg.piece {
            Piece::Part(p) => {
                let v = &s.drive.volumes[p];
                let fsv = names::inner(f.snap, v);
                let kind = names::content_kind(v);
                let shown_kind = if kind == "lvm" || kind == "luks" { kind.clone() } else { names::content_kind(fsv) };
                let text = labels(&names::part_name(v), &shown_kind, seg.size, pw, m, &title, &small);
                plate(d, r, radius - 5.0, &shown_kind, share(fsv), text, s.seg == Some(i), Act::Piece(i));
            }
            Piece::Free | Piece::Unallocated => free(d, r, radius - 5.0, seg.piece == Piece::Unallocated, seg.size, Act::Piece(i)),
        }
        px += pw + GAP;
    }
    let mut y = y + h;
    if !s.holders.is_empty() {
        y += 10.0;
        let (h, pad, radius) = NEST;
        let part = s.part();
        let tag = part.map(|p| names::group_tag(f.snap, p)).unwrap_or_default();
        let tst = d.mono(10.5, 500, d.ink2(), 0.08);
        let tag = tag.to_uppercase();
        let tw = m.text_width(&tag, &tst);
        d.line(x, y, h, tag, tst);
        let gx = x + tw + 10.0;
        let gw = (x + w - gx).max(0.0);
        groove(d, RectF::new(gx, y, gw, h), radius);
        let sizes: Vec<u64> = s.holders.iter().map(|v| v.size).collect();
        let ws = widths(&sizes, gw - 2.0 * pad, MIN, GAP);
        let mut px = gx + pad;
        for (i, (v, &pw)) in s.holders.iter().zip(&ws).enumerate() {
            let fsv = names::inner(f.snap, v);
            let kind = names::content_kind(fsv);
            let root = fsv.mount_points.iter().any(|p| p == "/");
            let name = format!("{}{}", names::volume_name(v), if root { " · корень Ubuntu" } else { "" });
            let mut sub = format!("{} · {}", words::fs_name(&kind), nova_words::size(v.size));
            if let Some(at) = fsv.mount_points.first() {
                sub = format!("{sub} · смонтирован в {at}");
            }
            let room = pw - 18.0;
            let text = (m.ellipsize(&name, room, &title), m.ellipsize(&sub, room, &small));
            plate(d, RectF::new(px, y + pad, pw, h - 2.0 * pad), radius - 4.0, &kind, share(fsv), text, s.holder == Some(i), Act::Holder(i));
            px += pw + GAP;
        }
        y += h;
    }
    y += 10.0;
    y + summary(d, f, s, x, y, w, m)
}

/// From one line of the summary to the next, and between two of its parts.
const SUM_LINE: f32 = 18.0;
const SUM_GAP: f32 = 18.0;

/// Where the summary's parts (`widths` px each, after `lead` px of its
/// dot) go in a line `w` wide: each one's x from the line's start and its
/// line, the next part going to a line of its own when it does not fit
/// (`flex-wrap`). A part wider than a line keeps one to itself.
fn summary_flow(widths: &[f32], lead: f32, w: f32) -> Vec<(f32, usize)> {
    let (mut x, mut line) = (lead, 0);
    widths
        .iter()
        .map(|&pw| {
            if x > lead && x + pw > w {
                line += 1;
                x = 0.0;
            }
            let at = (x, line);
            x += pw + SUM_GAP;
            at
        })
        .collect()
}

/// «● Занято 696 ГБ  Свободно в томах 1,32 ТБ  Всего 2,05 ТБ  Разметка GPT»
/// in `w` px, over as many lines as it takes; returns their height.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn summary(d: &mut D, f: &Frame, s: &Shown, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let drive = s.drive;
    let mut parts: Vec<(&str, String)> = Vec::new();
    let dot = drive.table.is_some() || !drive.volumes.is_empty();
    if dot {
        let (used, total) = names::usage(f.snap, drive).unwrap_or((0, 0));
        parts.push(("Занято ", nova_words::size(used)));
        parts.push(("Свободно в томах ", nova_words::size(total.saturating_sub(used))));
        parts.push(("Всего ", nova_words::size(drive.size)));
        if drive.table.is_some() {
            parts.push(("Разметка ", words::table(drive.table.as_ref())));
        }
    } else {
        parts.push(("Всего ", nova_words::size(drive.size)));
        parts.push(("Разметки нет", String::new()));
    }
    let normal = d.ts(12.5, 500, d.ink2());
    let bold = d.ts(12.5, 600, d.ink());
    let lead = if dot { 14.0 } else { 0.0 };
    if dot {
        let a = d.acc[1];
        d.fill("sum-dot", RectF::new(x, y + 5.0, 8.0, 8.0), 4.0, a);
    }
    let widths: Vec<f32> = parts.iter().map(|(label, value)| m.text_width(label, &normal) + m.text_width(value, &bold)).collect();
    let at = summary_flow(&widths, lead, w);
    let lines = at.last().map_or(1, |&(_, line)| line + 1);
    for ((label, value), (px, line)) in parts.into_iter().zip(at) {
        let (mut cx, ly) = (x + px, y + line as f32 * SUM_LINE);
        // A part alone on a line too narrow for it: its value is cut with «…».
        let room = x + w - cx;
        let lw = m.text_width(label, &normal);
        d.line(cx, ly, SUM_LINE, m.ellipsize(label, room, &normal), normal);
        cx += lw;
        if !value.is_empty() && room > lw {
            let v = m.ellipsize(&value, room - lw, &bold);
            d.line(cx, ly, SUM_LINE, v, bold);
        }
    }
    lines as f32 * SUM_LINE
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::TextStyle;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    #[test]
    fn small_partitions_keep_the_minimum_and_the_rest_share() {
        // The system NVMe: EFI 1.1 GB, boot 2.1 GB, LVM 2 TB in 842 px.
        let ws = widths(&[1_127_219_200, 2_147_483_648, 2_045_131_096_064], 842.0, MIN, GAP);
        assert_eq!(&ws[..2], &[MIN, MIN]);
        assert!((ws.iter().sum::<f32>() + 2.0 * GAP - 842.0).abs() < 0.01, "they fill the groove");
        // Two halves stay halves; none at all is none.
        assert_eq!(widths(&[5, 5], 104.0, MIN / 2.0, GAP), [50.0, 50.0]);
        assert!(widths(&[], 100.0, MIN, GAP).is_empty());
        // Too many for the minimum: equal.
        let many = widths(&[1; 20], 400.0, MIN, GAP);
        assert!(many.iter().all(|w| (*w - many[0]).abs() < 0.001) && many[0] < MIN);
        // A piece pushed under the minimum by others' minimums gets it too.
        let ws = widths(&[10, 10, 300], 300.0, 90.0, 0.0);
        assert_eq!(ws, [90.0, 90.0, 120.0]);
    }

    #[test]
    fn the_summary_wraps_where_a_part_does_not_fit() {
        // «● Занято 61 ГБ  Свободно в томах 1,99 ТБ  Всего 2,05 ТБ  Разметка GPT».
        let parts = [90.0, 170.0, 100.0, 95.0];
        let one = summary_flow(&parts, 14.0, 700.0);
        assert!(one.iter().all(|&(_, line)| line == 0), "{one:?}");
        assert_eq!(one[1].0, 14.0 + 90.0 + SUM_GAP);
        let two = summary_flow(&parts, 14.0, 330.0);
        assert_eq!(two.iter().map(|a| a.1).collect::<Vec<_>>(), [0, 0, 1, 1], "{two:?}");
        assert_eq!(two[2].0, 0.0, "a new line starts at the left edge");
        for (&pw, &(px, _)) in parts.iter().zip(&two) {
            assert!(px + pw <= 330.0, "every part in the line");
        }
        // Too narrow for any two: one a line, the first after the dot.
        let narrow = summary_flow(&parts, 14.0, 120.0);
        assert_eq!(narrow, [(14.0, 0), (0.0, 1), (0.0, 2), (0.0, 3)]);
    }

    #[test]
    fn labels_fit_their_plates() {
        let title = TextStyle { size: 12.5, weight: 600, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let small = TextStyle { size: 11.0, weight: 500, color: Color::WHITE, mono: true, read: 0, tracking: 0.0, italic: false };
        let (t, s) = labels("LVM", "lvm", 2_045_131_096_064, 600.0, &mut Mono, &title, &small);
        assert_eq!((t.as_str(), s.as_str()), ("LVM", "LVM · 2,05 ТБ"));
        let (t, s) = labels("EFI", "vfat", 1_127_219_200, MIN, &mut Mono, &title, &small);
        assert_eq!((t.as_str(), s.as_str()), ("EFI", "1,13 ГБ"), "a narrow plate: the size alone");
        let (t, _) = labels("Macintosh HD", "apfs", 1, MIN, &mut Mono, &title, &small);
        assert!(t.ends_with('…') && t.chars().count() <= 9, "{t}");
        let (t, _) = labels("Очень длинное имя", "ntfs", 1, 26.0, &mut Mono, &title, &small);
        assert!(!t.is_empty());
    }
}

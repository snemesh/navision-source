// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The question of a running copy or move about a taken name, as a sheet
//! over a dimmed window like `confirm`: «… уже есть в …», what replacing
//! does, «Для всех» when more items follow, and the choices — «Пропустить»,
//! «Оставить оба» in the accent (Enter keeps both), «Объединить» for
//! folders, «Заменить» — red when the old one would be deleted for good (no
//! trash on its disk). Esc cancels the job (said under the box).

use super::{FileAction, F};
use nova_anim::RectF;
use nova_app::Measure;
use nova_files::{choice_label, clash_text, ops::Choice, FilesApp};
use nova_paint::button::{self, Button, Size};
use nova_paint::{Icon, PlateStyle, Tint};
use nova_theme::Color;

const W: f32 = 580.0;
/// The «Для всех» box.
const BOX: f32 = 18.0;
/// The line saying what Esc does, above the buttons.
const HINT: f32 = 34.0;

pub(super) fn clash_sheet(f: &mut F, app: &FilesApp, area: RectF, m: &mut dyn Measure) {
    let Some(q) = app.clash() else { return };
    let dest = q.dst.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
    let (title, sub) = clash_text(q, &dest);
    let scrim = Color::rgba(0.05, 0.05, 0.12, if f.dark { 0.45 } else { 0.25 });
    f.plate("scrim", area, PlateStyle::fill(0.0, scrim, scrim));
    f.hit(area, FileAction::Nothing);
    let w = W.min(area.w - 24.0);
    let ss = f.ts(13.0, 400, f.text2());
    let lines = super::text::label_lines(&sub, w - 48.0, &ss, m);
    let lines = &lines[..lines.len().min(3)];
    let all_row = if q.more { 18.0 + BOX } else { 0.0 };
    let h = 20.0 + 44.0 + 14.0 + 22.0 + 10.0 + lines.len() as f32 * 18.0 + all_row + HINT + Size::L.height() + 20.0;
    let r = RectF::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    f.panel("clash", r, 26.0);
    f.hit(r, FileAction::Nothing);
    let accent = f.accent[1];
    let ic = RectF::new(r.x + (w - 44.0) / 2.0, r.y + 20.0, 44.0, 44.0);
    f.plate("clash-ico", ic, PlateStyle::fill(22.0, accent.with_alpha(0.14), accent.with_alpha(0.14)));
    f.icon(RectF::new(ic.x + 13.0, ic.y + 13.0, 18.0, 18.0), Icon::Copy, accent);
    let ts = f.ts(15.0, 600, f.text1());
    let title = m.ellipsize(&title, w - 40.0, &ts);
    let tw = m.text_width(&title, &ts);
    let ty = ic.y + 44.0 + 14.0;
    f.line(r.x + (w - tw) / 2.0, ty, 22.0, title, ts);
    let mut y = ty + 22.0 + 10.0;
    for l in lines {
        let lw = m.text_width(l, &ss);
        f.line(r.x + (w - lw) / 2.0, y, 18.0, l.clone(), ss);
        y += 18.0;
    }
    if q.more {
        y += 18.0;
        let on = app.clash_all();
        let label = "Для всех следующих";
        let ls = f.ts(13.0, 500, f.text1());
        let row_w = BOX + 8.0 + m.text_width(label, &ls);
        let bx = RectF::new(r.x + (w - row_w) / 2.0, y, BOX, BOX);
        let (fill, edge) = if on { (accent, accent) } else { (Color::rgba(1.0, 1.0, 1.0, if f.dark { 0.08 } else { 0.6 }), f.text2().with_alpha(0.5)) };
        f.plate("clash-all", bx, PlateStyle::fill(5.0, fill, edge));
        if on {
            f.icon(RectF::new(bx.x + 3.0, bx.y + 3.0, 12.0, 12.0), Icon::Check, Color::rgba(1.0, 1.0, 1.0, 1.0));
        }
        f.line(bx.x + BOX + 8.0, y, BOX, label, ls);
        f.hit(RectF::new(bx.x - 4.0, y - 4.0, row_w + 8.0, BOX + 8.0), FileAction::Clash(None));
    }
    let by = r.y + r.h - 20.0 - Size::L.height();
    let hs = f.ts(11.5, 400, f.text2());
    let hint = "Esc — отменить всю операцию";
    f.line(r.x + (w - m.text_width(hint, &hs)) / 2.0, by - HINT + 6.0, 18.0, hint, hs);
    let buttons: Vec<Button> = q
        .choices()
        .iter()
        .map(|&c| {
            let b = Button::new(choice_label(c), Size::L).pressed(f.press(&FileAction::Clash(Some(c))));
            match c {
                // The accent marks what Enter does, as in `confirm`.
                Choice::KeepBoth => b.tint(Tint::Accent(accent)),
                // As «Удалить» in `confirm`: nothing to get back.
                Choice::Replace if q.forever => b.tint(Tint::Accent(Color::hex(0xE5566B))),
                _ => b,
            }
        })
        .collect();
    let ground = f.ground();
    let id = f.id("clash-buttons");
    let rects = button::row(f.out, &id, r.x + w - 20.0, by, &buttons, &ground, m);
    for (rect, &c) in rects.iter().zip(q.choices()) {
        f.hit(*rect, FileAction::Clash(Some(c)));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, texts};
    use super::*;
    use std::fs;

    #[test]
    fn the_question_offers_merge_for_folders_and_for_all_when_more_follow() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-clash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for side in ["src", "dest"] {
            fs::create_dir_all(d.join(side).join("photos")).unwrap();
            fs::write(d.join(side).join("x.txt"), side).unwrap();
        }
        let mut app = FilesApp::new(&d.join("dest"));
        app.wait_idle();
        app.transfer(&[d.join("src/photos"), d.join("src/x.txt")], &d.join("dest"), true);
        app.wait_idle();
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"Папка «photos» уже есть в «dest»"), "{t:?}");
        for label in ["Пропустить", "Оставить оба", "Объединить", "Заменить", "Для всех следующих", "Esc — отменить всю операцию"] {
            assert!(t.contains(&label), "{label}: {t:?}");
        }
        assert!(b.hits.iter().any(|h| h.action == FileAction::Clash(Some(Choice::Merge))));
        let last = b.hits.iter().rev().find(|h| !matches!(h.action, FileAction::Clash(_))).unwrap();
        assert!(last.action == FileAction::Nothing, "the sheet is on top of everything");
        // The file after it: no merge on offer, and no «для всех» for the last one.
        app.answer_clash(Choice::Skip);
        app.wait_idle();
        assert!(app.clash().is_some_and(|q| q.dst.ends_with("x.txt")));
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(!t.contains(&"Объединить") && !t.contains(&"Для всех следующих"), "{t:?}");
        app.cancel_clash();
        app.wait_idle();
        fs::remove_dir_all(d).unwrap();
    }
}

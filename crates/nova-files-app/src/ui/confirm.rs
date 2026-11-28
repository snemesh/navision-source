// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A question before what cannot be undone, as a sheet over a dimmed
//! window: the question, what it means, «Отмена» and the red «Удалить».
//! Nothing under the scrim can be clicked while it is open.

use super::{FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::FilesApp;
use nova_paint::button::{self, Button, Size};
use nova_paint::{Icon, PlateStyle, Tint};
use nova_theme::Color;

const W: f32 = 420.0;

pub(super) fn confirm_sheet(f: &mut F, app: &FilesApp, area: RectF, m: &mut dyn Measure) {
    let Some(q) = app.confirm() else { return };
    let (title, sub) = q.text();
    let scrim = Color::rgba(0.05, 0.05, 0.12, if f.dark { 0.45 } else { 0.25 });
    f.plate("scrim", area, PlateStyle::fill(0.0, scrim, scrim));
    f.hit(area, FileAction::Nothing);
    let w = W.min(area.w - 24.0);
    let h = 20.0 + 44.0 + 14.0 + 22.0 + 6.0 + 36.0 + 18.0 + Size::L.height() + 20.0;
    let r = RectF::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    f.panel("confirm", r, 26.0);
    f.hit(r, FileAction::Nothing);
    let red = Color::hex(0xE5566B);
    let mic = RectF::new(r.x + (w - 44.0) / 2.0, r.y + 20.0, 44.0, 44.0);
    f.plate("confirm-ico", mic, PlateStyle::fill(22.0, red.with_alpha(0.14), red.with_alpha(0.14)));
    f.icon(RectF::new(mic.x + 13.0, mic.y + 13.0, 18.0, 18.0), Icon::Trash, red);
    let ts = f.ts(15.0, 600, f.text1());
    let title = m.ellipsize(&title, w - 40.0, &ts);
    let tw = m.text_width(&title, &ts);
    let ty = mic.y + 44.0 + 14.0;
    f.line(r.x + (w - tw) / 2.0, ty, 22.0, title, ts);
    // The explanation on up to two lines.
    let ss = f.ts(13.0, 400, f.text2());
    let lines = super::text::label_lines(sub, w - 48.0, &ss, m);
    for (k, l) in lines.iter().take(2).enumerate() {
        let lw = m.text_width(l, &ss);
        f.line(r.x + (w - lw) / 2.0, ty + 28.0 + k as f32 * 18.0, 18.0, l.clone(), ss);
    }
    let by = r.y + r.h - 20.0 - Size::L.height();
    let buttons = [
        Button::new("Отмена", Size::L).pressed(f.press(&FileAction::Answer(false))),
        Button::new(q.yes(), Size::L).tint(Tint::Accent(red)).pressed(f.press(&FileAction::Answer(true))),
    ];
    let ground = f.ground();
    let id = f.id("confirm-buttons");
    let rects = button::row(f.out, &id, r.x + w - 20.0, by, &buttons, &ground, m);
    f.hit(rects[0], FileAction::Answer(false));
    f.hit(rects[1], FileAction::Answer(true));
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, texts};
    use super::*;

    #[test]
    fn the_question_covers_the_window() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-confirm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.ask_empty_trash();
        let b = body(&mut app);
        assert!(texts(&b.prims).contains(&"Очистить корзину?"));
        assert!(b.hits.iter().any(|h| h.action == FileAction::Answer(true)));
        let last = b.hits.iter().rev().find(|h| !matches!(h.action, FileAction::Answer(_))).unwrap();
        assert!(last.action == FileAction::Nothing, "the sheet is on top of everything");
        std::fs::remove_dir_all(d).unwrap();
    }
}

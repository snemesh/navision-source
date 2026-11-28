// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Sudo без пароля» on the «Агенты» page: a row with its switch and what
//! it means ([`nova_brain::full_access`], Settings → Помощник's full access).

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::full_access::FullAccess;
use nova_paint::Toggle;
use nova_theme::Color;

/// «Sudo без пароля»: a row with its switch and what it means, wrapped;
/// returns the y below (`r.y` when it does not fit).
pub(super) fn row(b: &mut B, access: &FullAccess, r: RectF, m: &mut dyn Measure) -> f32 {
    let (tw, th) = nova_paint::toggle::SIZE;
    let x = r.x + 16.0;
    let text_w = r.w - 16.0 - tw - 28.0;
    let ss = b.ts(12.0, 400, b.text2());
    let said = access.said();
    let lines = nova_paint::wrap::ranges(&said, text_w, &ss, m);
    let h = 9.0 + 22.0 + lines.len() as f32 * 17.0 + 12.0;
    if h > r.h {
        return r.y;
    }
    let row = RectF::new(r.x, r.y, r.w, h);
    b.frost("rt-sudo", row, 14.0);
    let tx = row.x + row.w - 14.0 - tw;
    let ty = row.y + (h - th) / 2.0;
    toggle(b, tx, ty, access.on);
    if !access.pending {
        b.hit(Toggle::rect(tx, ty), BrainAction::Sudo(!access.on));
    }
    let ns = b.ts(14.0, 600, b.text1());
    b.line(x, row.y + 9.0, 20.0, crate::words::access::sudo_free(), ns);
    let mut y = row.y + 31.0;
    for line in lines {
        b.line(x, y, 17.0, said[line].trim(), ss);
        y += 17.0;
    }
    row.y + h + 8.0
}

/// A switch with its top-left at (`x`, `y`).
pub(super) fn toggle(b: &mut B, x: f32, y: f32, on: bool) {
    let (id, ground) = (b.id("rt-switch"), b.ground());
    let accent = b.theme.accent.chosen;
    b.out.extend(Toggle::new(on).prims(&id, x, y, accent, Color::WHITE, &ground));
}


#[cfg(test)]
mod tests {
    use super::super::tests::{app, marks, theme, Mono};
    use super::super::{brain_body, BrainAction, Body, DraftView, FieldSpots, Mode, Selection, TranscriptRows};

    #[test]
    fn the_agents_page_has_the_sudo_switch_and_no_routines() {
        let (t, mut a) = (theme(), app());
        a.profiles.open = true;
        a.profiles.loaded = true;
        a.full_access.on = false;
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let Body { prims, hits, .. } = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 800.0), &t, Mode::Light, true, &mut Mono);
        let texts: Vec<&str> = prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&crate::words::access::sudo_free()) && texts.contains(&"Серверы моделей"), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("Дел")), "no «Дела» any more: {texts:?}");
        assert!(hits.iter().any(|h| h.action == BrainAction::Sudo(true)), "the switch turns it on");
    }
}

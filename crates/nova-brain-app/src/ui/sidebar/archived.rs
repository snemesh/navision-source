// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A closed chat the search found (`nova_brain::search`), after the open
//! ones: set in as a chat, quiet, with «в архиве» where a chat has its
//! time; the one ↑ ↓ chose is lit; a press brings it back and shows it.
//! Under the pointer, the trash in place of «в архиве» opens «Удалить
//! навсегда»'s card (`ui::erase`), as a right press on the line does.

use crate::words::side as w;
use super::{BrainAction, TEXT};
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

/// Draw the search's archived line `i` in `r`; `chosen`: the session ↑ ↓ chose.
pub(super) fn row(b: &mut B, app: &BrainApp, i: usize, chosen: Option<u64>, r: RectF, m: &mut dyn Measure) {
    let Some(s) = app.search_archived(i) else { return };
    if chosen == Some(s.id) {
        let tint = b.p.hover;
        b.plate("side-chosen", r, PlateStyle::fill(8.0, tint, tint));
    }
    super::lit(b, "side-archived-lit", r);
    b.hit(r, BrainAction::ShowArchived(s.id));
    let quiet = b.p.text_tertiary;
    let x = r.x + TEXT;
    b.icon(RectF::new(x, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0), Icon::Clock, quiet);
    let right = if super::hovered(b, r) {
        let trash = RectF::new(r.x + r.w - 30.0, r.y + (r.h - 24.0) / 2.0, 24.0, 24.0);
        b.hit(trash, BrainAction::Erase(crate::ui::erase::EraseAct::Ask(s.id)));
        b.icon(RectF::new(trash.x + 5.0, trash.y + 5.0, 14.0, 14.0), Icon::Trash, b.text2());
        trash.x
    } else {
        let ts = b.ts(11.5, 400, quiet);
        let tag = w::archived();
        let right = r.x + r.w - 10.0 - m.text_width(tag, &ts);
        b.line(right, r.y, r.h, tag, ts);
        right
    };
    let x = x + 20.0;
    let st = b.ts(13.0, 400, b.text2());
    let title = if s.title.trim().is_empty() { nova_brain::title::untitled().to_string() } else { nova_brain::title::shown(&s.title) };
    b.line(x, r.y, r.h, m.ellipsize(&title, right - 8.0 - x, &st), st);
}

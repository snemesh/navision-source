// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the agent thought before it answered or acted, as Claude Code
//! shows its thinking: a quiet line «Размышления» with ▸ that opens to
//! the thought's words, set in under it and selectable like any line. A
//! thought between the steps of a run folds with them (`steps`); an empty
//! one (a model that keeps its thoughts to itself) is not shown.

use crate::words::transcript as w;
use super::super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::{Icon, PlateStyle};

/// What opens and folds the thought of entry `seq` in `BrainApp::expanded`.
pub(super) fn key(seq: u64) -> String {
    format!("thought:{seq}")
}

/// The most lines of one thought shown open: a long one is read in the
/// CLI's own log, not scrolled through here.
pub(super) const LINES: usize = 60;

/// The thought's line in `r`: a lamp-less glyph, its word and ▸ or ▾.
pub(super) fn line(b: &mut B, key: &str, open: bool, r: RectF, m: &mut dyn Measure) {
    let c = b.text2();
    let dot = b.text2().with_alpha(0.45);
    b.plate("thought-dot", RectF::new(r.x + 9.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0), PlateStyle::fill(3.0, dot, dot));
    let ts = b.ts(13.0, 400, c);
    let word = w::thought();
    let tw = m.text_width(word, &ts);
    b.line(r.x + super::agents::INDENT, r.y, r.h, word, ts);
    let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    b.icon(RectF::new(r.x + super::agents::INDENT + tw + 6.0, r.y + (r.h - 11.0) / 2.0, 11.0, 11.0), chevron, c);
    b.hit(RectF::new(r.x, r.y, super::agents::INDENT + tw + 24.0, r.h), BrainAction::Expand(key.to_string()));
}

/// The rail left of an open thought's words, as an open subagent's.
pub(super) fn rail(b: &mut B, r: RectF) {
    let c = b.text2().with_alpha(0.3);
    b.plate("thought-rail", RectF::new(r.x + 11.0, r.y, 2.0, r.h), PlateStyle::fill(1.0, c, c));
}

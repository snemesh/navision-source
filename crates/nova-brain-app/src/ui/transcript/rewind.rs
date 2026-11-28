// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Going back to a message, as Claude Code's rewind (Esc Esc → «Restore
//! code») and Cline's checkpoints: left of the user's bubble, where the
//! column is empty, a quiet «↶ Вернуть сюда» (while the agent rests) asks
//! which files would change; the answer is a
//! card with them, what going back does not cover, and «Вернуть» /
//! «Не возвращать». After it, a line says what came of it.

use crate::words::transcript as w;
use super::super::{g, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::work::Act;
use nova_brain::Rewound;
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{Button, Tint};

/// The most files the card lists; the rest are counted.
pub(super) const FILES: usize = 6;
/// A line of the card's note.
pub(super) const NOTE_LINE: f32 = 18.0;

/// The files the card lists and how many more there are.
pub(super) fn listed(r: &Rewound) -> (Vec<String>, usize) {
    let shown = r.files.iter().take(FILES).map(|f| nova_paths::xdg::tilde(f.as_str())).collect();
    (shown, r.files.len().saturating_sub(FILES))
}

/// The card's height for its list and `note` lines.
pub(super) fn height(r: &Rewound, note: usize) -> f32 {
    let (shown, more) = listed(r);
    16.0 + 22.0 + (shown.len() + usize::from(more > 0)) as f32 * g::CODE_LINE + note as f32 * NOTE_LINE + 12.0 + Size::M.height() + 16.0
}

/// What a rewind that waits for no answer says, in a line: `None` when
/// it says nothing (a question answered or put aside).
pub(super) fn outcome(r: &Rewound) -> Option<(String, bool)> {
    match (&r.error, r.dry) {
        (Some(e), true) => Some((w::cannot_rewind(e), true)),
        (Some(e), false) => Some((w::partly(e), true)),
        (None, true) if r.files.is_empty() => Some((w::nothing_to_rewind().into(), false)),
        (None, true) => None,
        (None, false) => Some((w::rewound(&w::FILES.count(r.files.len())), false)),
    }
}

/// «↶ Вернуть сюда» left of the bubble `bubble`, `room` wide there: quiet
/// words, lit under the pointer. Always there while the agent rests (the
/// window draws anew on a move only when what is under the pointer
/// changes, so it is not a hover-only button); none where it does not fit.
pub(super) fn link(b: &mut B, checkpoint: &str, bubble: RectF, room: f32, m: &mut dyn Measure) {
    let st = b.ts(12.0, 500, b.text2().with_alpha(0.75));
    let w = m.text_width(w::rewind_link(), &st) + 16.0;
    if w + 8.0 > room {
        return;
    }
    let r = RectF::new(bubble.x - w - 6.0, bubble.y + bubble.h - 26.0, w, 24.0);
    if b.hover.is_some_and(|(x, y)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h) {
        let tint = b.p.hover;
        b.plate("rewind-link", r, nova_paint::PlateStyle::fill(8.0, tint, tint));
    }
    b.line(r.x + 8.0, r.y, r.h, w::rewind_link(), st);
    b.hit(r, BrainAction::Work(Act::Rewind(checkpoint.into(), true)));
}

/// The card asking to go back, in `r`; `note`: its note's lines.
pub(super) fn card(b: &mut B, rw: &Rewound, note: &[String], r: RectF, m: &mut dyn Measure) {
    b.raised("rewind", r, 16.0);
    let color = b.theme.accent.warning;
    b.plate("rewind-bar", RectF::new(r.x + 1.0, r.y + 14.0, 3.0, r.h - 28.0), nova_paint::PlateStyle::fill(1.5, color, color));
    let mut y = r.y + 16.0;
    let hs = b.ts(13.5, 600, b.text1());
    let n = rw.files.len();
    b.line(r.x + 18.0, y, 22.0, w::rewind_ask(&w::FILES.count(n)), hs);
    y += 22.0;
    let ms = b.mono(12.5, b.text1());
    let (shown, more) = listed(rw);
    for f in shown {
        b.line(r.x + 18.0, y, g::CODE_LINE, m.ellipsize(&f, r.w - 36.0, &ms), ms);
        y += g::CODE_LINE;
    }
    if more > 0 {
        let qs = b.ts(12.5, 400, b.text2());
        b.line(r.x + 18.0, y, g::CODE_LINE, w::and_more(more), qs);
        y += g::CODE_LINE;
    }
    let ns = b.ts(12.5, 400, b.text2());
    for l in note {
        b.line(r.x + 18.0, y, NOTE_LINE, l.clone(), ns);
        y += NOTE_LINE;
    }
    y += 12.0;
    let x = r.x + 18.0;
    let go = Button::new(w::rewind(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1]));
    let w = b.button("rewind-go", x, y, go, BrainAction::Work(Act::Rewind(rw.checkpoint.clone(), false)), m);
    let keep = Button::new(nova_brain::words::chat::keep_files(), Size::M);
    b.button("rewind-keep", x + w + ROW_GAP, y, keep, BrainAction::Work(Act::Dismiss(rw.checkpoint.clone())), m);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rw(dry: bool, files: usize, error: Option<&str>) -> Rewound {
        Rewound { checkpoint: "u1".into(), dry, files: (0..files).map(|i| format!("/p/{i}.rs")).collect(), error: error.map(String::from), note: None }
    }

    #[test]
    fn a_rewind_says_what_came_of_it() {
        assert_eq!(outcome(&rw(true, 2, None)), None, "a question: the card asks it");
        assert_eq!(outcome(&rw(true, 0, None)).map(|(_, bad)| bad), Some(false));
        assert!(outcome(&rw(false, 3, None)).is_some_and(|(t, bad)| t.ends_with("3 файла") && !bad));
        assert!(outcome(&rw(false, 1, Some("нет прав"))).is_some_and(|(t, bad)| t.contains("нет прав") && bad));
        let (shown, more) = listed(&rw(true, 9, None));
        assert_eq!((shown.len(), more), (FILES, 3));
        assert!(height(&rw(true, 9, None), 2) > height(&rw(true, 1, None), 0));
    }
}

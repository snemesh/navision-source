// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the AI arrow's card stands and what fits in it: beside the
//! picture when that leaves the picture larger (a tall screenshot), under
//! it otherwise, folded to its header when the user wants the picture back.

use super::{plain, text_style};
use crate::{
    ai::{Analyst, State},
    ui::Act,
    view::{Edges, PAD, STAGE, TOP},
};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::button::{Size, ROW_GAP};
use nova_theme::Color;

pub const HEAD: f32 = 46.0;
pub const LINE: f32 = 20.0;
/// The card under the picture is no wider.
const MAX_W: f32 = 820.0;
/// Lines of the answer the card under the picture shows at most (it scrolls).
const MAX_LINES: usize = 12;
/// Of the body's height, the most the card under the picture takes.
const BOTTOM_SHARE: f32 = 0.4;
/// The card beside the picture.
pub const SIDE_W: f32 = 360.0;
/// Between the card and the picture's room.
const GAP: f32 = 16.0;
/// Beside the card the picture keeps at least this much room across.
const SIDE_MIN_ROOM: f32 = 360.0;
/// From the card's edge to its text and its buttons.
pub const INSET: f32 = 20.0;
const BTN_INSET: f32 = 14.0;
/// The buttons: Liquid Glass of size M, the first on accent glass.
const BTN_H: f32 = Size::M.height();
/// The bottom card's gap to the window's edge.
const MARGIN: f32 = 14.0;

/// Where the card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Bottom,
    Side,
    /// Only the header, at the bottom.
    Folded,
}

/// How the card's words read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Answer,
    /// Waiting for the answer.
    Quiet,
    Failure,
}

pub struct Button {
    pub rect: RectF,
    pub label: &'static str,
    pub act: Act,
    pub live: bool,
    pub primary: bool,
}

pub struct Layout {
    pub place: Place,
    pub rect: RectF,
    /// All the lines of the text; the card shows `rows` of them at a time.
    pub lines: Vec<String>,
    pub tone: Tone,
    pub rows: usize,
    pub buttons: Vec<Button>,
}

impl Layout {
    /// What the card takes from the picture's room.
    pub fn edges(&self, body: (f32, f32)) -> Edges {
        match self.place {
            Place::Side => Edges { right: SIDE_W + GAP, bottom: 0.0 },
            Place::Bottom | Place::Folded => Edges { right: 0.0, bottom: body.1 - self.rect.y + GAP },
        }
    }

    /// Where the text lines go.
    pub fn text_top(&self) -> f32 {
        self.rect.y + HEAD
    }

    /// The first line shown, if only in part, at `scroll` px down.
    pub fn first(&self, scroll: f32) -> usize {
        ((scroll / LINE).floor().max(0.0) as usize).min(self.lines.len().saturating_sub(self.rows))
    }

    /// The farthest scroll: the last line the card's last.
    pub fn max_scroll(&self) -> f32 {
        self.lines.len().saturating_sub(self.rows) as f32 * LINE
    }
}

/// The card for a picture of `picture` (its shown part, in pixels) in a
/// body of `body`; `folded`: the user folded it.
pub fn layout(a: &Analyst, folded: bool, body: (f32, f32), picture: (f32, f32), m: &mut dyn Measure) -> Layout {
    let place = place(folded, body, picture);
    let w = match place {
        Place::Side => SIDE_W,
        Place::Bottom | Place::Folded => (body.0 - 2.0 * PAD).min(MAX_W),
    };
    if place == Place::Folded {
        let rect = RectF::new(((body.0 - w) / 2.0).round(), body.1 - MARGIN - HEAD, w, HEAD);
        return Layout { place, rect, lines: Vec::new(), tone: Tone::Answer, rows: 0, buttons: Vec::new() };
    }
    let (lines, tone) = words(a, w - 2.0 * INSET, m);
    let labels = buttons(a);
    let rows_of_buttons = flow(&labels, w - 2.0 * BTN_INSET, m);
    let n = rows_of_buttons.iter().map(|r| r.1 + 1).max().unwrap_or(1);
    let foot = 9.0 + n as f32 * BTN_H + (n - 1) as f32 * ROW_GAP + 11.0;
    let height_for = |room: f32| ((room - HEAD - foot - 8.0) / LINE).floor().max(2.0) as usize;
    let rows = match place {
        Place::Side => lines.len().clamp(2, height_for(body.1 - TOP - PAD + 2.0 * STAGE)),
        _ => lines.len().clamp(2, MAX_LINES.min(height_for(body.1 * BOTTOM_SHARE))),
    };
    let h = HEAD + rows as f32 * LINE + 8.0 + foot;
    let rect = match place {
        // Lined up with the stage under the picture.
        Place::Side => RectF::new(body.0 - PAD + STAGE - SIDE_W, TOP - STAGE, SIDE_W, h),
        _ => RectF::new(((body.0 - w) / 2.0).round(), body.1 - MARGIN - h, w, h),
    };
    let top = rect.y + rect.h - foot + 9.0;
    let buttons = labels
        .into_iter()
        .zip(rows_of_buttons)
        .map(|((label, act, live, primary), (x, row, bw))| Button { rect: RectF::new(rect.x + BTN_INSET + x, top + row as f32 * (BTN_H + ROW_GAP), bw, BTN_H), label, act, live, primary })
        .collect();
    Layout { place, rect, lines, tone, rows, buttons }
}

/// Beside the picture when that shows it larger; a picture that fits
/// either way keeps the card under it, and so does a narrow window.
/// Decided for the tallest card, so a growing answer never moves it.
pub fn place(folded: bool, body: (f32, f32), picture: (f32, f32)) -> Place {
    if folded {
        return Place::Folded;
    }
    let fit = |(w, h): (f32, f32)| (w / picture.0.max(1.0)).min(h / picture.1.max(1.0)).min(1.0);
    let under = (body.0 - 2.0 * PAD, body.1 * (1.0 - BOTTOM_SHARE) - TOP - 6.0);
    let beside = (body.0 - 2.0 * PAD - SIDE_W - GAP, body.1 - TOP - PAD);
    if beside.0 >= SIDE_MIN_ROOM && fit(beside) > fit(under) * 1.05 {
        Place::Side
    } else {
        Place::Bottom
    }
}

/// The text area's lines and how they read: the answer, why there is
/// none, or that it is coming.
fn words(a: &Analyst, w: f32, m: &mut dyn Measure) -> (Vec<String>, Tone) {
    let st = text_style(Color::WHITE);
    let mut wrap = |text: &str| nova_paint::wrap::lines(text, w, usize::MAX, &st, m).lines;
    match &a.state {
        State::Failed(why) => (wrap(why), Tone::Failure),
        _ if a.text.trim().is_empty() => {
            let who = if a.label.is_empty() { "AI" } else { &a.label };
            (wrap(&format!("{who} смотрит, на что указывают стрелки…")), Tone::Quiet)
        }
        _ => (wrap(&plain(&a.text)), Tone::Answer),
    }
}

/// The card's buttons: label, what it does, whether it works now, the
/// main one. The answer is copied by itself once it is there, so the main
/// button hands it on.
fn buttons(a: &Analyst) -> Vec<(&'static str, Act, bool, bool)> {
    let ready = a.state == State::Done;
    let busy = matches!(a.state, State::Running | State::Waiting);
    vec![("Передать Помощнику", Act::AiSend, ready, true), ("Копировать", Act::AiCopy, ready, false), ("Только текст", Act::AiText, ready, false), ("Заново", Act::AiAgain, !busy, false)]
}

/// Buttons laid in rows no wider than `w`: each one's x in its row, its
/// row and its width.
fn flow(buttons: &[(&str, Act, bool, bool)], w: f32, m: &mut dyn Measure) -> Vec<(f32, usize, f32)> {
    let (mut x, mut row) = (0.0, 0);
    buttons
        .iter()
        .map(|(label, ..)| {
            let bw = nova_paint::Button::new(label, Size::M).width(m);
            if x > 0.0 && x + bw > w {
                (x, row) = (0.0, row + 1);
            }
            let at = (x, row, bw);
            x += bw + ROW_GAP;
            at
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::TextStyle;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }

    fn answered() -> Analyst {
        let mut a = Analyst::default();
        a.text = "Проблема ".repeat(200);
        a.state = State::Done;
        a
    }

    #[test]
    fn a_tall_picture_gets_the_card_beside_it_and_a_wide_one_under_it() {
        let body = (1576.0, 850.0);
        assert_eq!(place(false, body, (656.0, 1154.0)), Place::Side, "the settings screenshot");
        assert_eq!(place(false, body, (3840.0, 800.0)), Place::Bottom, "a wide strip");
        assert_eq!(place(false, body, (300.0, 200.0)), Place::Bottom, "it fits either way");
        assert_eq!(place(false, (900.0, 520.0), (656.0, 1154.0)), Place::Side, "the smallest window still has room");
        assert_eq!(place(false, (700.0, 520.0), (656.0, 1154.0)), Place::Bottom, "no room beside it");
        assert_eq!(place(true, body, (656.0, 1154.0)), Place::Folded);
    }

    #[test]
    fn the_card_beside_the_picture_keeps_out_of_its_room() {
        let body = (1576.0, 850.0);
        let l = layout(&answered(), false, body, (656.0, 1154.0), &mut Mono);
        assert_eq!(l.place, Place::Side);
        assert!(l.rect.y >= TOP - STAGE && l.rect.y + l.rect.h <= body.1 - PAD + STAGE + 0.5, "{:?}", l.rect);
        let e = l.edges(body);
        assert!(body.0 - PAD - e.right + STAGE + GAP <= l.rect.x + 0.5, "the stage ends before the card");
        // Its buttons stay inside it, in rows.
        for b in &l.buttons {
            assert!(b.rect.x >= l.rect.x && b.rect.x + b.rect.w <= l.rect.x + l.rect.w + 0.5, "{:?}", b.rect);
            assert!(b.rect.y + b.rect.h <= l.rect.y + l.rect.h);
        }
        assert!(l.buttons.iter().any(|b| b.rect.y > l.buttons[0].rect.y), "more than one row");
        assert_eq!(l.buttons[0].act, Act::AiSend, "the main button hands the answer on");
    }

    #[test]
    fn the_card_under_the_picture_takes_at_most_its_share() {
        let body = (1000.0, 700.0);
        let l = layout(&answered(), false, body, (3840.0, 800.0), &mut Mono);
        assert_eq!(l.place, Place::Bottom);
        assert!(l.rect.h <= body.1 * BOTTOM_SHARE + 1.0, "{:?}", l.rect);
        assert!(l.lines.len() > l.rows, "the rest scrolls");
        assert_eq!(l.first(1e9), l.lines.len() - l.rows, "no scrolling past the end");
        assert!(l.buttons.iter().all(|b| b.rect.y == l.buttons[0].rect.y), "one row");
        // Folded: the header alone, and the picture gets the rest.
        let f = layout(&answered(), true, body, (3840.0, 800.0), &mut Mono);
        assert_eq!((f.rect.h, f.rows, f.buttons.len()), (HEAD, 0, 0));
        assert!(f.edges(body).bottom < l.edges(body).bottom);
    }
}

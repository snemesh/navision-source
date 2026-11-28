// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Words drawn as plain lines that are no control but still tell what is
//! going on («Ответ уйдёт в чат…», «Между делом: …», an empty group): drawn
//! like [`B::line`] and kept, with their place, for the window to hand a
//! screen reader or an agent as labels (#848: they were not in the tree).

use super::B;
use nova_anim::RectF;
use nova_paint::TextStyle;

/// A line of words told as a label: where it is and all it says (the
/// whole of it, even when the screen shows it cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub rect: RectF,
    pub text: String,
}

impl B<'_> {
    /// [`B::line`] of `shown` in the line box `at`, told as `text` — the
    /// words in full when `shown` is them cut to fit. Out of the scrolled
    /// view being drawn, it is not told.
    pub(super) fn said(&mut self, at: RectF, shown: impl Into<String>, text: impl Into<String>, style: TextStyle) {
        self.line(at.x, at.y, at.h, shown, style);
        self.tell(at, text);
    }

    /// Tell `text`, drawn at `rect` some other way (lines of a wrapped text).
    pub(super) fn tell(&mut self, rect: RectF, text: impl Into<String>) {
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        if let Some(rect) = self.clipped(rect) {
            self.said.push(Said { rect, text });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::{Mode, Theme};

    #[test]
    fn a_line_is_drawn_and_told_whole_unless_it_is_scrolled_away() {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
        let st = b.ts(12.0, 400, b.text2());
        b.said(RectF::new(10.0, 20.0, 100.0, 18.0), "Между де…", "Между делом: что такое TCB?", st);
        b.tell(RectF::new(0.0, 0.0, 10.0, 10.0), "  ");
        b.clip(Some(RectF::new(0.0, 100.0, 50.0, 50.0)));
        b.said(RectF::new(10.0, 20.0, 100.0, 18.0), "вне вида", "вне вида", st);
        assert_eq!(b.said, vec![Said { rect: RectF::new(10.0, 20.0, 100.0, 18.0), text: "Между делом: что такое TCB?".into() }]);
        assert!(out.iter().any(|p| matches!(p, nova_paint::Prim::Text { text, .. } if text == "Между де…")), "drawn as it fits");
    }
}

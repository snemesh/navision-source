// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The style of marks: colour, weight, the arrow's look and what text
//! stands on, for new marks and the selected one (one undo step each,
//! none while typing).

use super::Document;
use crate::{
    arrow::{ArrowStyle, CURVED},
    callout::{self, TextFrame},
    mark::{Mark, Rgba, Shape, Width},
};

impl Document {
    /// The colour of new marks, and of the selected one (the AI arrow
    /// keeps its own).
    pub fn set_color(&mut self, color: Rgba) {
        self.color = color;
        self.restyle(|m| {
            if !matches!(m.shape, Shape::AiArrow { .. }) {
                m.color = color;
            }
        });
    }

    /// The weight of new marks, and of the selected one.
    pub fn set_width(&mut self, width: Width) {
        self.width = width;
        self.restyle(|m| m.width = width);
    }

    /// The style of new arrows, and of the selected one: its head, and a
    /// bend when it is straight and arrows are to be curved (a curved one
    /// keeps its own bend), none when they are to be straight.
    pub fn set_arrow(&mut self, style: ArrowStyle) {
        self.arrow = style;
        self.restyle(|m| {
            if let Shape::Arrow { head, bend, .. } = &mut m.shape {
                *head = style.head;
                *bend = match (style.curved, *bend == 0.0) {
                    (true, true) => CURVED,
                    (true, false) => *bend,
                    (false, _) => 0.0,
                };
            }
        });
    }

    /// What new text stands on, and the selected text: a callout made of
    /// one that had no tail points down and left of it.
    pub fn set_text_frame(&mut self, frame: TextFrame) {
        self.text_frame = frame;
        let u = self.unit;
        self.restyle(|m| {
            let px = m.width.text(u);
            if let Shape::Text { at, size, frame: f, tip, .. } = &mut m.shape {
                *f = frame;
                if frame == TextFrame::Callout && tip.is_none() {
                    *tip = Some(callout::default_tip(*at, *size, px));
                }
            }
        });
    }

    fn restyle(&mut self, f: impl FnOnce(&mut Mark)) {
        let Some(id) = self.selected else { return };
        let before = self.state();
        let rev = self.rev();
        let Some(m) = self.mark_mut(id) else { return };
        let old = m.clone();
        f(m);
        if *m == old {
            return;
        }
        m.rev = rev;
        // Text takes another size at another weight.
        if let Shape::Text { text, .. } = &m.shape {
            let (text, width) = (text.clone(), m.width);
            let size = self.text_size(&text, width);
            if let Some(Mark { shape: Shape::Text { size: s, .. }, .. }) = self.mark_mut(id) {
                *s = size;
            }
        }
        // Typing goes on in the new style without an undo step of its own:
        // typing's step keeps the style it had.
        if self.editing != Some(id) {
            self.history.record(before);
        } else {
            self.editing_restyled = true;
        }
        self.changed();
        // A bend or a larger text may reach past the edge.
        self.grow_to(id);
    }
}

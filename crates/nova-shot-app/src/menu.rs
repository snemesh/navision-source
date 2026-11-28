// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The AI arrow's prompts as a menu hanging from the card's header: the
//! presets and the user's own (a tick on the one in use), then writing
//! the own one. Picking another prompt asks again; a click beside the
//! menu or Esc only closes it.

use crate::ui::{Act, Ui};
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::{Icon, PlateStyle};
use nova_shot::ai::{OWN, PRESETS};

const ITEM_H: f32 = 32.0;
const PAD: f32 = 6.0;
/// The line before writing the own prompt.
const SEP: f32 = 9.0;
const MIN_W: f32 = 230.0;
/// Room for the tick before a name.
const TICK: f32 = 30.0;

/// The menu's lines: the words, what a click does, whether it is the
/// prompt in use (`chosen`: an index into the presets, past them the own).
pub fn items(chosen: usize) -> Vec<(&'static str, Act, bool)> {
    let chosen = chosen.min(PRESETS.len());
    let mut out: Vec<_> = PRESETS.iter().enumerate().map(|(i, p)| (p.name, Act::Prompt(i), i == chosen)).collect();
    out.push((OWN, Act::Prompt(PRESETS.len()), chosen == PRESETS.len()));
    out.push(("Изменить свой промт…", Act::EditPrompt, false));
    out
}

/// Where the menu goes: under `anchor` when it fits in `body`, else above.
pub fn place(anchor: RectF, n: usize, w: f32, body: (f32, f32)) -> RectF {
    let h = 2.0 * PAD + n as f32 * ITEM_H + SEP;
    let x = anchor.x.clamp(6.0, (body.0 - w - 6.0).max(6.0));
    let below = anchor.y + anchor.h + 6.0;
    let y = if below + h <= body.1 - 6.0 { below } else { (anchor.y - 6.0 - h).max(6.0) };
    RectF::new(x, y, w, h)
}

impl Ui<'_> {
    /// The menu of prompts hanging from `anchor`, over everything else; a
    /// click anywhere beside it closes it.
    pub fn prompt_menu(&mut self, anchor: RectF, chosen: usize, body: (f32, f32), m: &mut dyn Measure) {
        self.hit(RectF::new(0.0, 0.0, body.0, body.1), Act::MenuAway);
        let lines = items(chosen);
        let st = self.ts(13.5, 500, self.p.text);
        let w = lines.iter().map(|(t, ..)| m.text_width(t, &st)).fold(0.0, f32::max).max(MIN_W - TICK - 16.0) + TICK + 16.0;
        let r = place(anchor, lines.len(), w.round(), body);
        // Solid, not glass: the card's text must not show through it.
        let (fill, drops) = (self.p.solid_window.with_alpha(1.0), self.glass_drops());
        let style = PlateStyle { rim: self.p.rim, ring: self.p.hair_soft, ..PlateStyle::fill(14.0, fill, fill) };
        self.raised("menu", r, style, &drops);
        // Its padding takes clicks for nothing.
        self.hit(r, Act::Bar);
        let mut y = r.y + PAD;
        let last = lines.len() - 1;
        for (i, (words, act, on)) in lines.into_iter().enumerate() {
            if i == last {
                let line = self.p.line;
                self.plate("menu-sep", RectF::new(r.x + 12.0, y + (SEP - 1.0) / 2.0, r.w - 24.0, 1.0), PlateStyle::fill(0.5, line, line));
                y += SEP;
            }
            let row = RectF::new(r.x + PAD, y, r.w - 2.0 * PAD, ITEM_H);
            self.lit(row, 8.0);
            if on {
                self.icon(RectF::new(row.x + 8.0, y + (ITEM_H - 14.0) / 2.0, 14.0, 14.0), Icon::Check, self.tick());
            }
            let color = if act == Act::EditPrompt { self.p.text_secondary } else { self.p.text };
            self.out.push(Prim::Text { pos: (row.x + TICK, y + (ITEM_H - 13.5 * 1.3) / 2.0), text: words.into(), style: nova_paint::TextStyle { color, ..st } });
            self.hit(row, act);
            y += ITEM_H;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_ticks_the_prompt_in_use_and_ends_with_writing_ones_own() {
        let it = items(1);
        assert_eq!(it.len(), PRESETS.len() + 2);
        assert_eq!(it.iter().filter(|(.., on)| *on).map(|(_, a, _)| *a).collect::<Vec<_>>(), [Act::Prompt(1)]);
        assert_eq!(it.last().unwrap().1, Act::EditPrompt);
        assert!(items(99)[PRESETS.len()].2, "past the presets: the own prompt");
    }

    #[test]
    fn the_menu_opens_upward_when_the_card_is_at_the_bottom() {
        let body = (1000.0, 700.0);
        let low = place(RectF::new(300.0, 660.0, 200.0, 28.0), 4, 260.0, body);
        assert!(low.y + low.h <= 660.0, "{low:?}");
        let high = place(RectF::new(990.0, 80.0, 200.0, 28.0), 4, 260.0, body);
        assert!(high.y > 80.0 && high.x + high.w <= body.0 - 6.0 + 0.5, "{high:?}");
    }
}

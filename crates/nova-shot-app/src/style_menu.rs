// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tool's styles as a menu hanging from it (a second click on the
//! current tool opens it): rows with a tick on the style in use, each with
//! a sample drawn as the style will look. The arrow ([`crate::arrow_menu`])
//! and the text ([`crate::text_menu`]) say what their rows are.

use crate::{
    ui::{Act, Ui},
    window::ShotWindow,
};
use nova_anim::RectF;
use nova_app::{Bitmap, Measure, Prim};
use nova_paint::{Icon, PlateStyle};
use nova_shot::{Rgba, ToolKind};
use std::{collections::HashMap, hash::Hash};

const ITEM_H: f32 = 34.0;
const PAD: f32 = 6.0;
const SEP: f32 = 9.0;
/// Room for the tick before a row.
const TICK: f32 = 28.0;
/// A row's sample, logical px.
pub const SAMPLE: (f32, f32) = (72.0, 26.0);
const NAME_GAP: f32 = 12.0;

/// One row of a menu.
pub struct Row {
    pub act: Act,
    pub name: &'static str,
    /// The style in use: ticked.
    pub on: bool,
    pub sample: Bitmap,
    /// A line above it: a choice of another kind.
    pub apart: bool,
}

/// Samples of a menu's rows by their style, kept while their colour and
/// the screen's scale stay.
pub struct Samples<K> {
    drawn: HashMap<K, Bitmap>,
    key: Option<([u8; 4], u64)>,
}

impl<K> Default for Samples<K> {
    fn default() -> Self {
        Self { drawn: HashMap::new(), key: None }
    }
}

impl<K: Hash + Eq> Samples<K> {
    /// The sample of `style` in `color` at `scale`, drawn by `draw` (into
    /// a pixmap of [`SAMPLE`] logical px) the first time.
    pub fn get(&mut self, style: K, color: Rgba, scale: f64, draw: impl FnOnce(&mut tiny_skia::Pixmap)) -> Bitmap {
        let key = Some((color.0, scale.to_bits()));
        if self.key != key {
            self.drawn.clear();
            self.key = key;
        }
        self.drawn
            .entry(style)
            .or_insert_with(|| {
                let s = scale as f32;
                let mut pm = tiny_skia::Pixmap::new((SAMPLE.0 * s).round().max(1.0) as u32, (SAMPLE.1 * s).round().max(1.0) as u32).expect("a sample is never empty");
                draw(&mut pm);
                Bitmap::new(pm.width(), pm.height(), pm.take())
            })
            .clone()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.drawn.len()
    }
}

/// A tool whose styles a menu offers.
pub fn has_menu(tool: ToolKind) -> bool {
    matches!(tool, ToolKind::Arrow | ToolKind::Text)
}

/// What hangs open from the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Popover {
    /// A tool's styles.
    Tool(ToolKind),
    /// The colours, under the colour well.
    Colors,
    /// The weights, under their button.
    Widths,
    /// What did not fit the toolbar, under «»».
    More,
}

impl ShotWindow {
    /// A click on a tool: the current one with styles opens its menu (or
    /// closes it), any other is picked and closes a menu.
    pub(crate) fn tool_act(&mut self, tool: ToolKind) {
        let Some(doc) = self.doc.as_mut() else { return };
        if doc.tool == tool && has_menu(tool) {
            self.toggle(Popover::Tool(tool));
            return;
        }
        doc.set_tool(tool);
        self.style_menu = None;
    }

    /// Open `p`, or close it when it is open.
    pub(crate) fn toggle(&mut self, p: Popover) {
        self.style_menu = if self.style_menu == Some(p) { None } else { Some(p) };
    }
}

impl Ui<'_> {
    /// The menu of `rows` under the tool at `anchor`, over everything else;
    /// a click beside it closes it.
    pub fn style_menu(&mut self, anchor: RectF, rows: Vec<Row>, body: (f32, f32), m: &mut dyn Measure) {
        self.hit(RectF::new(0.0, 0.0, body.0, body.1), Act::MenuAway);
        let st = self.ts(13.5, 500, self.p.text);
        let text_w = rows.iter().map(|r| m.text_width(r.name, &st)).fold(0.0, f32::max);
        let w = (2.0 * PAD + TICK + SAMPLE.0 + NAME_GAP + text_w + 14.0).round();
        let seps = rows.iter().filter(|r| r.apart).count() as f32;
        let h = 2.0 * PAD + rows.len() as f32 * ITEM_H + seps * SEP;
        let x = (anchor.x - 8.0).clamp(6.0, (body.0 - w - 6.0).max(6.0));
        let r = RectF::new(x, anchor.y + anchor.h + 10.0, w, h);
        let (fill, drops) = (self.p.solid_window.with_alpha(1.0), self.glass_drops());
        let plate = PlateStyle { rim: self.p.rim, ring: self.p.hair_soft, ..PlateStyle::fill(14.0, fill, fill) };
        self.raised("style-menu", r, plate, &drops);
        self.hit(r, Act::Bar);
        let mut y = r.y + PAD;
        for row in rows {
            if row.apart {
                let line = self.p.line;
                self.plate("style-menu-sep", RectF::new(r.x + 12.0, y + (SEP - 1.0) / 2.0, r.w - 24.0, 1.0), PlateStyle::fill(0.5, line, line));
                y += SEP;
            }
            let at = RectF::new(r.x + PAD, y, r.w - 2.0 * PAD, ITEM_H);
            self.lit(at, 8.0);
            if row.on {
                self.icon(RectF::new(at.x + 8.0, y + (ITEM_H - 14.0) / 2.0, 14.0, 14.0), Icon::Check, self.tick());
            }
            let sample = RectF::new(at.x + TICK, y + (ITEM_H - SAMPLE.1) / 2.0, SAMPLE.0, SAMPLE.1);
            self.out.push(Prim::Bitmap { rect: sample, bitmap: row.sample, src: None });
            self.out.push(Prim::Text { pos: (sample.x + SAMPLE.0 + NAME_GAP, y + (ITEM_H - 13.5 * 1.3) / 2.0), text: row.name.into(), style: st });
            self.hit(at, row.act);
            y += ITEM_H;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_drawn_once_per_colour_and_scale() {
        let mut s: Samples<u8> = Samples::default();
        let red = nova_shot::PALETTE[0].1;
        let mut drawn = 0;
        let a = s.get(1, red, 2.0, |_| drawn += 1);
        assert_eq!((a.width, a.height), ((SAMPLE.0 * 2.0) as u32, (SAMPLE.1 * 2.0) as u32));
        s.get(1, red, 2.0, |_| drawn += 1);
        s.get(2, red, 2.0, |_| drawn += 1);
        assert_eq!((drawn, s.len()), (2, 2));
        s.get(1, nova_shot::PALETTE[3].1, 2.0, |_| drawn += 1);
        assert_eq!((drawn, s.len()), (3, 1), "another colour: drawn anew");
        assert!(has_menu(ToolKind::Text) && has_menu(ToolKind::Arrow) && !has_menu(ToolKind::Spot));
    }
}

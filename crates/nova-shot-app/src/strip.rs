// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The toolbar is the title bar, as in macOS Preview: «Разметка» takes the
//! title strip of the compositor's frame ([`nova_app::Config::strip`]),
//! its toolbar stands in it, the picture's name and what it is (its size,
//! or that it was changed) at its left where there is room, and the
//! window's controls stay the compositor's at its right. A press on the
//! strip where nothing is — the toolbar's glass between its buttons too —
//! moves the window; a double click maximizes it.

use crate::{
    ui::{Act, Ui},
    window::ShotWindow,
};
use nova_anim::RectF;
use nova_app::{Measure, Prim, Strip};

/// The strip's height, logical px: the toolbar's 48 and 8 above and under.
pub const STRIP: u32 = 64;
/// The toolbar's top without a strip, under the compositor's title bar.
const BAR_Y: f32 = 14.0;
/// Room between the title and the toolbar, and at the edges.
const GAP: f32 = 16.0;

/// What the title says: the picture's name, and under it what it is.
pub struct Title {
    pub name: String,
    pub detail: String,
}

/// Where a toolbar `w` wide goes in a body `body_w` wide: centred under
/// the strip's middle where it may, clear of the controls (`strip`) and
/// of a title `title_w` wide at the left; the title's left edge when it
/// fits beside it.
pub fn place(body_w: f32, w: f32, h: f32, strip: Option<Strip>, title_w: f32) -> (RectF, Option<f32>) {
    let Some(s) = strip else {
        return (RectF::new(((body_w - w) / 2.0).round().max(8.0), BAR_Y, w, h), None);
    };
    let y = ((s.height - h) / 2.0).round();
    let right = body_w - s.controls - 8.0 - w;
    let centred = ((body_w - w) / 2.0).round();
    let after_title = GAP + title_w + GAP;
    if right >= after_title {
        (RectF::new(centred.clamp(after_title, right), y, w, h), Some(GAP))
    } else {
        // No room for the title: the toolbar alone, clear of the controls.
        (RectF::new(centred.min(right).max(8.0), y, w, h), None)
    }
}

impl Ui<'_> {
    /// How wide `title` is drawn.
    pub(crate) fn title_width(&self, title: &Title, m: &mut dyn Measure) -> f32 {
        let (name, detail) = (self.ts(13.5, 650, self.p.text), self.ts(11.5, 500, self.p.text_secondary));
        m.text_width(&title.name, &name).max(m.text_width(&title.detail, &detail)).min(240.0)
    }

    /// `title` at `x` in a strip `h` high: the name over what it is.
    pub(crate) fn title(&mut self, title: &Title, x: f32, h: f32, m: &mut dyn Measure) {
        let (name, detail) = (self.ts(13.5, 650, self.p.text), self.ts(11.5, 500, self.p.text_secondary));
        let top = (h - (13.5 + 11.5) * 1.3 - 1.0) / 2.0;
        let shown = m.ellipsize(&title.name, 240.0, &name);
        self.out.push(Prim::Text { pos: (x, top), text: shown, style: name });
        self.out.push(Prim::Text { pos: (x, top + 13.5 * 1.3 + 1.0), text: title.detail.clone(), style: detail });
    }
}

impl ShotWindow {
    /// What the title says now.
    pub(crate) fn heading(&self) -> Title {
        let name = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Снимок".into());
        let detail = match &self.doc {
            Some(doc) if doc.dirty() => "Изменён".to_owned(),
            Some(doc) => {
                let c = doc.crop();
                format!("{} × {}", c.w.round(), c.h.round())
            }
            None => String::new(),
        };
        Title { name, detail }
    }

    /// Whether a press at `pos` on the strip moves the window: nothing is
    /// there but the strip, or the toolbar's own glass.
    pub(crate) fn strip_moves(&self, pos: (f32, f32), hit: Option<Act>) -> bool {
        pos.1 < STRIP as f32 && matches!(hit, None | Some(Act::Bar))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Strip = Strip { height: STRIP as f32, controls: 106.0 };

    #[test]
    fn the_toolbar_stands_in_the_strip_clear_of_the_controls_and_the_title() {
        // Wide: centred, the title at the left.
        let (bar, title) = place(1600.0, 760.0, 48.0, Some(S), 140.0);
        assert_eq!((bar.x, bar.y, title), (420.0, 8.0, Some(GAP)));
        // Narrow: no room for the title, the toolbar left of the controls.
        let (bar, title) = place(960.0, 760.0, 48.0, Some(S), 140.0);
        assert!(title.is_none() && bar.x + bar.w <= 960.0 - 106.0 - 8.0 + 0.5, "{bar:?}");
        // In between: the title stays, the toolbar moves right of it.
        let (bar, title) = place(1060.0, 760.0, 48.0, Some(S), 100.0);
        assert!(title.is_some() && bar.x >= GAP + 100.0 + GAP && bar.x + bar.w <= 1060.0 - 106.0 - 8.0 + 0.5, "{bar:?}");
        // Without a strip, under the compositor's title bar as before.
        assert_eq!(place(1000.0, 760.0, 48.0, None, 140.0).0, RectF::new(120.0, BAR_Y, 760.0, 48.0));
    }

    #[test]
    fn the_title_says_the_name_and_the_strip_moves_the_window_where_nothing_is() {
        use crate::window::tests::{drag, draw_with, window};
        use nova_app::App;
        let (mut w, path) = window();
        let prims = draw_with(&mut w, Some(S), (1600.0, 900.0));
        let texts: Vec<&str> = prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"shot") && texts.contains(&"800 × 450"), "{texts:?}");
        assert!(w.moves_window((5.0, 30.0)), "the empty strip");
        let arrow = w.hits_for(Act::Tool(nova_shot::ToolKind::Arrow)).unwrap();
        assert!(arrow.y + arrow.h <= STRIP as f32, "the toolbar is in the strip");
        assert!(!w.moves_window((arrow.x + 5.0, arrow.y + 5.0)), "a button presses");
        assert!(!w.moves_window((5.0, STRIP as f32 + 20.0)), "under the strip: the stage");
        // Changed: the title says so.
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 40.0, v.rect.y + 40.0), (v.rect.x + 200.0, v.rect.y + 100.0));
        let prims = draw_with(&mut w, Some(S), (1600.0, 900.0));
        assert!(prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "Изменён")));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

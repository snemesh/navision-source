// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The arrow's styles in its menu ([`crate::style_menu`]): the four heads,
//! each drawn as it will look, and whether new arrows bend. A pick styles
//! new arrows and the selected one.

use crate::{
    style_menu::{Row, Samples, SAMPLE},
    ui::Act,
    window::ShotWindow,
};
use nova_shot::{arrow::CURVED, raster::draw_arrow, ArrowStyle, Document, Head, Mark, Rgba, Shape, Width, Xf};

const CURVED_NAME: &str = "Изогнутая";

/// The style the menu ticks and the colour it draws in: the selected
/// arrow's, else new arrows'.
pub fn shown(doc: &Document) -> (ArrowStyle, Rgba) {
    match doc.selected() {
        Some(Mark { shape: Shape::Arrow { head, bend, .. }, color, .. }) => (ArrowStyle { head: *head, curved: *bend != 0.0 }, *color),
        _ => (doc.arrow, doc.color),
    }
}

/// The menu's rows: a head each (drawn as the style bends), then bending
/// (drawn in the style's head).
pub fn rows(doc: &Document, samples: &mut Samples<(Head, bool)>, scale: f64) -> Vec<Row> {
    let (style, color) = shown(doc);
    let mut rows: Vec<Row> = Head::ALL
        .into_iter()
        .map(|head| Row { act: Act::Head(head), name: head.name(), on: style.head == head, sample: sample(samples, head, style.curved, color, scale), apart: false })
        .collect();
    rows.push(Row { act: Act::Curved, name: CURVED_NAME, on: style.curved, sample: sample(samples, style.head, true, color, scale), apart: true });
    rows
}

/// An arrow in `head`'s style across a row.
fn sample(samples: &mut Samples<(Head, bool)>, head: Head, curved: bool, color: Rgba, scale: f64) -> nova_app::Bitmap {
    samples.get((head, curved), color, scale, |pm| {
        let y = SAMPLE.1 / 2.0 + if curved { 4.0 } else { 0.0 };
        let shape = Shape::Arrow { from: (8.0, y), to: (SAMPLE.0 - 6.0, y), head, bend: if curved { CURVED } else { 0.0 } };
        let mark = Mark { id: 0, rev: 0, shape, color, width: Width::Medium };
        // Half the unit of a screenshot: a stroke of two points.
        draw_arrow(pm, &mark, 0.5, Xf { k: scale as f32, dx: 0.0, dy: 0.0 });
    })
}

impl ShotWindow {
    /// A row of the menu: the style for new arrows and the selected one.
    pub(crate) fn arrow_act(&mut self, act: Act) {
        let Some(doc) = self.doc.as_mut() else { return };
        let (style, _) = shown(doc);
        match act {
            Act::Head(head) => doc.set_arrow(ArrowStyle { head, ..style }),
            Act::Curved => doc.set_arrow(ArrowStyle { curved: !style.curved, ..style }),
            _ => return,
        }
        self.style_menu = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shot::ToolKind;

    #[test]
    fn every_head_has_a_row_and_bending_comes_last_apart() {
        let doc = Document::new(nova_shot::Image { width: 4, height: 4, rgba: vec![255; 64] }, "Inter");
        let r = rows(&doc, &mut Samples::default(), 1.0);
        assert_eq!(r.len(), Head::ALL.len() + 1);
        assert!(r.last().is_some_and(|r| r.act == Act::Curved && r.apart));
        assert_eq!(r.iter().filter(|r| r.on).count(), 1, "filled, straight");
    }

    #[test]
    fn a_second_click_on_the_arrow_opens_the_styles_and_a_pick_styles_arrows() {
        use crate::window::tests::{drag, draw, window};
        use nova_app::{App, Cx};
        let (mut w, path) = window();
        draw(&mut w);
        assert_eq!(w.doc.as_ref().unwrap().tool, ToolKind::Arrow);
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Arrow));
        assert_eq!(w.style_menu, Some(crate::style_menu::Popover::Tool(ToolKind::Arrow)));
        draw(&mut w);
        let wedge = w.hits_for(Act::Head(Head::Wedge)).expect("the row is drawn");
        w.act(&mut Cx::default(), Act::Head(Head::Wedge));
        assert!(w.style_menu.is_none(), "a pick closes it");
        w.act(&mut Cx::default(), Act::Curved);
        // A frame without the menu, as one follows every event.
        draw(&mut w);
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 50.0, v.rect.y + 50.0), (v.rect.x + 300.0, v.rect.y + 60.0));
        let doc = w.doc.as_ref().unwrap();
        assert!(matches!(doc.marks()[0].shape, Shape::Arrow { head: Head::Wedge, bend, .. } if bend == CURVED));
        // The selected arrow is what the menu shows and changes.
        assert_eq!(shown(doc).0, ArrowStyle { head: Head::Wedge, curved: true });
        w.act(&mut Cx::default(), Act::Head(Head::Double));
        assert!(matches!(w.doc.as_ref().unwrap().marks()[0].shape, Shape::Arrow { head: Head::Double, .. }));
        // Another tool closes the menu; the arrow tool picks the tool first.
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Arrow));
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Box));
        assert!(w.style_menu.is_none());
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Arrow));
        assert!(w.style_menu.is_none() && w.doc.as_ref().unwrap().tool == ToolKind::Arrow);
        assert!(wedge.w > SAMPLE.0 && w.title().ends_with("изменён"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What text stands on, in its menu ([`crate::style_menu`]): plain letters,
//! a plate, a callout with a tail — each drawn as it will look. A pick
//! styles new text and the selected one.

use crate::{
    style_menu::{Row, Samples, SAMPLE},
    ui::Act,
    window::ShotWindow,
};
use nova_shot::{raster::draw_mark, Document, Fonts, Mark, Rgba, Shape, TextFrame, Width, Xf};

/// The words of a sample.
const WORD: &str = "Текст";
/// Its unit: text of 12 points.
const UNIT: f32 = 12.0 / 22.0;

/// The frame the menu ticks and the colour it draws in: the selected
/// text's, else new text's.
pub fn shown(doc: &Document) -> (TextFrame, Rgba) {
    match doc.selected() {
        Some(Mark { shape: Shape::Text { frame, .. }, color, .. }) => (*frame, *color),
        _ => (doc.text_frame, doc.color),
    }
}

/// The menu's rows, one a frame.
pub fn rows(doc: &Document, samples: &mut Samples<TextFrame>, scale: f64) -> Vec<Row> {
    let (on, color) = shown(doc);
    TextFrame::ALL
        .into_iter()
        .map(|frame| {
            let sample = samples.get(frame, color, scale, |pm| draw(pm, doc, frame, color, scale));
            Row { act: Act::TextFrame(frame), name: frame.name(), on: on == frame, sample, apart: false }
        })
        .collect()
}

/// A word in `frame` across a row; a callout's tail to the row's left.
fn draw(pm: &mut tiny_skia::Pixmap, doc: &Document, frame: TextFrame, color: Rgba, scale: f64) {
    let fonts = doc.fonts();
    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
    let fonts = fonts.get_or_insert_with(|| Fonts::new(doc.family()));
    let size = fonts.text_size(WORD, Width::Medium.text(UNIT));
    let (at, tip) = match frame {
        TextFrame::Callout => ((SAMPLE.0 - size.0 - 8.0, 3.0), Some((4.0, SAMPLE.1 - 1.0))),
        _ => (((SAMPLE.0 - size.0) / 2.0, (SAMPLE.1 - size.1) / 2.0), None),
    };
    let shape = Shape::Text { at, text: WORD.into(), size, frame, tip };
    let mark = Mark { id: 0, rev: 0, shape, color, width: Width::Medium };
    let blank = nova_shot::Image { width: 1, height: 1, rgba: vec![0; 4] };
    draw_mark(pm, &mark, UNIT, Xf { k: scale as f32, dx: 0.0, dy: 0.0 }, &blank, fonts);
}

impl ShotWindow {
    /// A row of the menu: what new text and the selected one stand on.
    pub(crate) fn text_act(&mut self, frame: TextFrame) {
        if let Some(doc) = self.doc.as_mut() {
            doc.set_text_frame(frame);
        }
        self.style_menu = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::tests::{drag, draw, window};
    use nova_app::{App, Cx};
    use nova_shot::ToolKind;

    #[test]
    fn a_second_click_on_text_offers_plates_and_callouts() {
        let (mut w, path) = window();
        draw(&mut w);
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Text));
        assert!(w.style_menu.is_none(), "the first click picks the tool");
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Text));
        assert_eq!(w.style_menu, Some(crate::style_menu::Popover::Tool(ToolKind::Text)));
        draw(&mut w);
        assert!(w.hits_for(Act::TextFrame(TextFrame::Callout)).is_some());
        w.act(&mut Cx::default(), Act::TextFrame(TextFrame::Callout));
        assert!(w.style_menu.is_none());
        draw(&mut w);
        // A drag from what it points at to where the words go.
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 100.0, v.rect.y + 300.0), (v.rect.x + 300.0, v.rect.y + 100.0));
        w.event(&mut Cx::default(), nova_app::Event::Text("Тут".into()));
        let doc = w.doc.as_ref().unwrap();
        assert!(matches!(&doc.marks()[0].shape, Shape::Text { frame: TextFrame::Callout, tip: Some(_), text, .. } if text == "Тут"));
        assert_eq!(shown(doc).0, TextFrame::Callout);
        // The selected text takes another frame.
        w.act(&mut Cx::default(), Act::TextFrame(TextFrame::Plate));
        assert!(matches!(w.doc.as_ref().unwrap().marks()[0].shape, Shape::Text { frame: TextFrame::Plate, .. }));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

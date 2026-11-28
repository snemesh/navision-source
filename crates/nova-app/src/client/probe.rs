// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! For layout checks (`NOVA_LAYOUT_PROBE=<file>`, `scripts/check-app-layouts`):
//! what the last frame laid out, written to the file whenever it changes —
//! the body size, scale, theme and the smallest size the app declared, every
//! line of text with its measured box and the clip it is drawn in, and the
//! window's controls as assistive clients get them ([`crate::App::access`]).
//! All in logical px from the body's top left. A thread of its own writes
//! the file, started only when the variable is set; otherwise this is
//! nothing at all.

use crate::{access::Node, Prim};
use nova_anim::RectF;
use nova_paint::Measure;
use nova_theme::Mode;
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Sender};

/// A line's height for its box, in font sizes: the glyphs of a line
/// `size` px high go from its top to about 1.25 × size (ascent and descent
/// of the UI font), the span `words_in` takes the line's middle from.
const LINE: f32 = 1.25;
/// A plate this opaque hides what was drawn under it: a card or a menu
/// over the text of a list is not two texts on each other.
const DENSE: f32 = 0.6;

#[derive(Default)]
pub(super) struct Probe {
    tx: Option<Sender<String>>,
    last: String,
}

/// What one frame is, for [`describe`].
pub(super) struct Frame<'a> {
    pub size: (f32, f32),
    pub scale: f64,
    pub min_size: (u32, u32),
    pub mode: Mode,
    pub prims: &'a [Prim],
    pub nodes: &'a [Node],
}

impl Probe {
    pub fn from_env() -> Probe {
        let Some(path) = std::env::var_os("NOVA_LAYOUT_PROBE") else { return Probe::default() };
        let (tx, rx) = channel::<String>();
        let spawned = std::thread::Builder::new().name("nova-app layout probe".into()).spawn(move || {
            for text in rx {
                if nova_paths::file::write_atomic(std::path::Path::new(&path), text.as_bytes()).is_err() {
                    break;
                }
            }
        });
        Probe { tx: spawned.ok().map(|_| tx), ..Probe::default() }
    }

    pub fn on(&self) -> bool {
        self.tx.is_some()
    }

    /// Writes the frame, if it differs from the last one written.
    pub fn show(&mut self, frame: &Frame<'_>, m: &mut dyn Measure) {
        let Some(tx) = &self.tx else { return };
        let text = describe(frame, m).to_string();
        if text != self.last {
            self.last = text.clone();
            let _ = tx.send(text);
        }
    }
}

fn rect(r: RectF) -> Value {
    json!([r.x, r.y, r.w, r.h])
}

/// The frame as JSON: `size`, `scale`, `min_size`, `mode`, `texts` (each
/// `text`, `rect`, `clip` or null, `size`, `alpha`, `order`), `covers` (the
/// dense plates and frosted backdrops that hide what is under them: `rect`,
/// `order`; `order` is the place in the drawing) and `nodes` (each `key`,
/// `role`, `label`, `rect`, `clickable`).
pub(super) fn describe(frame: &Frame<'_>, m: &mut dyn Measure) -> Value {
    let mut clip: Option<RectF> = None;
    let mut texts = Vec::new();
    let mut covers = Vec::new();
    for (order, p) in frame.prims.iter().enumerate() {
        match p {
            Prim::Clip(c) => clip = *c,
            Prim::Plate { rect: r, style, .. } if style.top.a.min(style.bottom.a) >= DENSE => covers.push(json!({ "rect": rect(*r), "order": order })),
            Prim::Backdrop { rect: r, .. } => covers.push(json!({ "rect": rect(*r), "order": order })),
            Prim::Text { pos, text, style } if !text.trim().is_empty() => {
                let w = m.text_width(text, style);
                texts.push(json!({
                    "text": text,
                    "rect": rect(RectF::new(pos.0, pos.1, w, style.size * LINE)),
                    "clip": clip.map(rect),
                    "size": style.size,
                    "alpha": style.color.a,
                    "order": order,
                }));
            }
            _ => {}
        }
    }
    let nodes: Vec<Value> = frame
        .nodes
        .iter()
        .map(|n| json!({ "key": n.key, "role": n.role.atspi(), "label": n.label, "rect": rect(n.rect), "clickable": n.role.clickable() }))
        .collect();
    json!({
        "size": [frame.size.0, frame.size.1],
        "scale": frame.scale,
        "min_size": [frame.min_size.0, frame.min_size.1],
        "mode": match frame.mode { Mode::Dark => "dark", Mode::Light => "light" },
        "texts": texts,
        "covers": covers,
        "nodes": nodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::{access::Role, TextStyle};
    use nova_theme::Color;

    struct Half;
    impl Measure for Half {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }

    fn text(x: f32, y: f32, s: &str) -> Prim {
        Prim::Text { pos: (x, y), text: s.into(), style: TextStyle { size: 10.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false } }
    }

    #[test]
    fn texts_get_their_measured_box_and_the_clip_they_are_drawn_in() {
        let prims = [text(1.0, 2.0, "abcd"), Prim::Clip(Some(RectF::new(0.0, 0.0, 50.0, 20.0))), text(5.0, 6.0, "ab"), Prim::Clip(None), text(0.0, 0.0, "  ")];
        let nodes = [Node::new("open", Role::Button, "Открыть", RectF::new(1.0, 1.0, 30.0, 20.0))];
        let frame = Frame { size: (300.0, 200.0), scale: 1.5, min_size: (100, 80), mode: Mode::Dark, prims: &prims, nodes: &nodes };
        let v = describe(&frame, &mut Half);
        assert_eq!(v["mode"], "dark");
        assert_eq!(v["min_size"], json!([100, 80]));
        let texts = v["texts"].as_array().unwrap();
        assert_eq!(texts.len(), 2, "blank text is left out");
        assert_eq!(texts[0]["rect"], json!([1.0, 2.0, 20.0, 12.5]));
        assert!(texts[0]["clip"].is_null());
        assert_eq!(texts[1]["clip"], json!([0.0, 0.0, 50.0, 20.0]));
        assert_eq!(v["nodes"][0]["role"], "button");
        assert_eq!(v["nodes"][0]["clickable"], true);
    }

    #[test]
    fn without_the_variable_nothing_is_written() {
        let mut p = Probe::default();
        assert!(!p.on());
        let frame = Frame { size: (1.0, 1.0), scale: 1.0, min_size: (1, 1), mode: Mode::Light, prims: &[], nodes: &[] };
        p.show(&frame, &mut Half);
        assert!(p.last.is_empty());
    }
}

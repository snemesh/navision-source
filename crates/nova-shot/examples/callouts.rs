// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A spotlight on a button of a small picture, and text plain, on a plate
//! and as a callout pointing at it: saved as a PNG, to look at what the
//! editor draws without a window.
//!
//! ```text
//! cargo run -p nova-shot --example callouts -- OUT.png
//! ```

use nova_shot::{export, image::encode_png, Document, Edit, Fonts, Image, TextFrame, ToolKind, PALETTE};

fn main() {
    let Some(output) = std::env::args().nth(1) else {
        eprintln!("usage: callouts OUT.png");
        std::process::exit(2);
    };
    let (w, h) = (640u32, 360u32);
    let mut rgba = [246u8, 246, 248, 255].repeat((w * h) as usize);
    for (x0, x1, c) in [(120, 240, [40, 90, 220, 255]), (300, 420, [60, 170, 90, 255]), (480, 600, [120, 120, 130, 255])] {
        for y in 150..200 {
            for x in x0..x1 {
                let i = ((y * w + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&c);
            }
        }
    }
    let mut doc = Document::new(Image { width: w, height: h, rgba }, "Inter");
    let drag = |doc: &mut Document, from, to| {
        doc.press(from, 4.0, 1);
        doc.drag(to, false);
        doc.release();
    };
    doc.set_tool(ToolKind::Spot);
    drag(&mut doc, (290.0, 140.0), (430.0, 210.0));
    doc.set_tool(ToolKind::Text);
    for (i, frame) in TextFrame::ALL.into_iter().enumerate() {
        doc.escape();
        doc.set_text_frame(frame);
        doc.set_color(PALETTE[[0, 3, 0][i]].1);
        let (from, to) = match frame {
            TextFrame::Callout => ((360.0, 200.0), (420.0, 290.0)),
            _ => ((40.0 + 200.0 * i as f32, 40.0), (40.0 + 200.0 * i as f32, 40.0)),
        };
        drag(&mut doc, from, to);
        doc.edit(Edit::Insert(frame.name().into()));
        doc.edit(Edit::Done);
    }
    let (ow, oh, px) = export::render(&doc.export(), &mut Fonts::new("Inter"));
    std::fs::write(&output, encode_png(ow, oh, &px).expect("encodes")).expect("writes");
    println!("{output}: {ow}×{oh}");
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Every arrow style, straight and curved, over a small picture, and an
//! arrow from outside it that grows the canvas: saved as a PNG, to look
//! at what the editor draws without a window.
//!
//! ```text
//! cargo run -p nova-shot --example arrows -- OUT.png
//! ```

use nova_shot::{export, image::encode_png, ArrowStyle, Document, Fonts, Head, Image, ToolKind, PALETTE};

fn main() {
    let Some(output) = std::env::args().nth(1) else {
        eprintln!("usage: arrows OUT.png");
        std::process::exit(2);
    };
    // A light window with a dark button, as a small screenshot is.
    let (w, h) = (640u32, 360u32);
    let mut rgba = [246u8, 246, 248, 255].repeat((w * h) as usize);
    for y in 150..210 {
        for x in 250..390 {
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[40, 90, 220, 255]);
        }
    }
    let mut doc = Document::new(Image { width: w, height: h, rgba }, "Inter");
    let arrow = |doc: &mut Document, head, curved, from, to| {
        // Nothing selected: the style is for the new arrow alone.
        doc.escape();
        doc.set_tool(ToolKind::Arrow);
        doc.set_arrow(ArrowStyle { head, curved });
        doc.press(from, 4.0, 1);
        doc.drag(to, false);
        doc.release();
    };
    for (i, head) in Head::ALL.into_iter().enumerate() {
        let y = 40.0 + i as f32 * 30.0;
        arrow(&mut doc, head, false, (20.0, y), (200.0, y));
        arrow(&mut doc, head, true, (430.0, y + 10.0), (620.0, y + 10.0));
    }
    doc.escape();
    doc.set_color(PALETTE[3].1);
    // From above the picture down onto the button: the canvas grows.
    arrow(&mut doc, Head::Wedge, true, (120.0, -140.0), (255.0, 160.0));
    let mut fonts = Fonts::new("Inter");
    let (ow, oh, px) = export::render(&doc.export(), &mut fonts);
    std::fs::write(&output, encode_png(ow, oh, &px).expect("encodes")).expect("writes");
    println!("{output}: {ow}×{oh}");
}

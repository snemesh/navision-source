// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Every kind of mark over a picture, saved as a PNG: to look at what the
//! editor draws without a window.
//!
//! ```text
//! cargo run -p nova-shot --example marks -- IN.png OUT.png
//! ```

use nova_shot::{export, image::load_png, Document, Edit, Fonts, ToolKind, Width, PALETTE};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: marks IN.png OUT.png");
        std::process::exit(2);
    };
    let image = load_png(input.as_ref()).unwrap_or_else(|e| panic!("{e}"));
    let (w, h) = (image.width as f32, image.height as f32);
    let mut doc = Document::new(image, "Inter");
    let at = |fx: f32, fy: f32| (w * fx, h * fy);
    let stroke = |doc: &mut Document, tool, from, to| {
        doc.set_tool(tool);
        doc.press(from, 4.0, 1);
        doc.drag(to, false);
        doc.release();
    };
    stroke(&mut doc, ToolKind::Arrow, at(0.10, 0.15), at(0.30, 0.32));
    doc.set_color(PALETTE[3].1);
    stroke(&mut doc, ToolKind::Oval, at(0.36, 0.10), at(0.56, 0.30));
    doc.set_color(PALETTE[2].1);
    doc.set_width(Width::Thick);
    stroke(&mut doc, ToolKind::Box, at(0.62, 0.10), at(0.90, 0.32));
    doc.set_color(PALETTE[0].1);
    doc.set_width(Width::Medium);
    stroke(&mut doc, ToolKind::Line, at(0.10, 0.45), at(0.40, 0.45));
    doc.set_color(PALETTE[1].1);
    doc.set_tool(ToolKind::Marker);
    doc.press(at(0.45, 0.45), 4.0, 1);
    for i in 0..40 {
        let t = i as f32 / 39.0;
        doc.drag(at(0.45 + 0.4 * t, 0.45 + 0.03 * (t * 12.0).sin()), false);
    }
    doc.release();
    doc.set_color(PALETTE[0].1);
    doc.set_tool(ToolKind::Text);
    doc.press(at(0.10, 0.58), 4.0, 1);
    doc.edit(Edit::Insert("Кнопка съехала".into()));
    doc.edit(Edit::Newline);
    doc.edit(Edit::Insert("на 4 px".into()));
    doc.edit(Edit::Done);
    doc.set_tool(ToolKind::Step);
    for fx in [0.50, 0.58, 0.66] {
        doc.press(at(fx, 0.62), 4.0, 1);
        doc.release();
    }
    doc.set_color(PALETTE[5].1);
    doc.press(at(0.74, 0.62), 4.0, 1);
    doc.release();
    stroke(&mut doc, ToolKind::Blur, at(0.10, 0.75), at(0.45, 0.92));
    doc.set_color(PALETTE[4].1);
    stroke(&mut doc, ToolKind::Arrow, at(0.85, 0.90), at(0.60, 0.80));
    let mut fonts = Fonts::new("Inter");
    let png = export::png(&doc.export(), &mut fonts).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(output, png).unwrap_or_else(|e| panic!("{output}: {e}"));
    println!("{} marks → {output}", doc.marks().len());
}

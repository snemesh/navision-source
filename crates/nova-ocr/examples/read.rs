// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The text on a PNG, as NovaOS reads it, with each word's box and how sure
//! the engine is: to see what recognition gives on a screenshot.
//!
//! ```text
//! cargo run -p nova-ocr --example read -- PICTURE.png [--words]
//! ```

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: read PICTURE.png [--words]");
        std::process::exit(2);
    };
    match nova_ocr::read_png(path.as_ref()) {
        Ok(page) if args.iter().any(|a| a == "--words") => {
            for w in &page.words {
                let (x, y, ww, h) = w.rect;
                println!("{x:6.0} {y:6.0} {ww:5.0}×{h:<4.0} {:3.0}%  {}", w.confidence, w.text);
            }
        }
        Ok(page) => println!("{}", page.text()),
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}

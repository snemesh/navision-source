// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An ```svg block of an answer as a picture: parsed and rasterised with
//! resvg (pure Rust, already in NovaOS for the orb) on a worker thread,
//! never on the window's. Nothing outside the block is read: pictures it
//! links to by path are refused (embedded `data:` ones are drawn), and SVG
//! has no scripts to run here. Sizes are capped; a block that does not
//! parse is an error the transcript answers by showing the code.

use crate::words::ui as w;
use nova_app::Bitmap;
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

/// Bigger sources are not drawn (shown as code).
pub const MAX_SOURCE: usize = 512 * 1024;
/// A picture's logical height at most; wider than the transcript it shrinks.
pub const MAX_HEIGHT: f32 = 560.0;
/// Pixels per side and in all, at most.
const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u64 = 12_000_000;

/// A picture made: premultiplied pixels and its logical size.
#[derive(Debug, Clone, PartialEq)]
pub struct Pic {
    pub bitmap: Bitmap,
    pub w: f32,
    pub h: f32,
}

/// The fonts SVG text is set in: the system's, indexed once per process.
fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            db.set_sans_serif_family("Inter");
            db.set_monospace_family("JetBrains Mono");
            Arc::new(db)
        })
        .clone()
}

fn options() -> usvg::Options<'static> {
    let mut opt = usvg::Options { font_family: "Inter".into(), fontdb: fonts(), ..usvg::Options::default() };
    // Only pictures inside the block: no files, no network.
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    opt
}

/// The picture of `svg` at most `max_w` logical px wide (never bigger than
/// it asks to be), for a window of `scale` pixels per logical px.
pub fn render(svg: &str, max_w: f32, scale: f32) -> Result<Pic, String> {
    if svg.len() > MAX_SOURCE {
        return Err(w::svg_too_big(svg.len() >> 10));
    }
    let tree = usvg::Tree::from_str(svg, &options()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let (sw, sh) = (size.width(), size.height());
    if sw <= 0.0 || sh <= 0.0 {
        return Err(w::empty_picture().into());
    }
    let k = (max_w / sw).min(MAX_HEIGHT / sh).min(1.0);
    let (w, h) = (sw * k, sh * k);
    let mut px = scale.max(1.0);
    let (mut pw, mut ph) = ((w * px).ceil() as u32, (h * px).ceil() as u32);
    if pw > MAX_SIDE || ph > MAX_SIDE || pw as u64 * ph as u64 > MAX_PIXELS {
        let shrink = (MAX_SIDE as f32 / pw as f32).min(MAX_SIDE as f32 / ph as f32).min(((MAX_PIXELS as f64 / (pw as f64 * ph as f64)).sqrt()) as f32);
        px *= shrink;
        (pw, ph) = ((w * px).ceil() as u32, (h * px).ceil() as u32);
    }
    let mut pixmap = tiny_skia::Pixmap::new(pw.max(1), ph.max(1)).ok_or(w::no_pixmap())?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k * px, k * px), &mut pixmap.as_mut());
    let (bw, bh) = (pixmap.width(), pixmap.height());
    Ok(Pic { bitmap: Bitmap::new(bw, bh, pixmap.take()), w, h })
}

/// The width and height an SVG asks for, read from its root tag without
/// parsing it (`width`/`height`, else the `viewBox`): what the transcript
/// keeps room for until the picture is made.
pub fn asked_size(svg: &str) -> Option<(f32, f32)> {
    let start = svg.find("<svg")?;
    let tag = &svg[start..start + svg[start..].find('>')?];
    let attr = |name: &str| {
        let at = tag.find(&format!(" {name}="))? + name.len() + 2;
        let q = tag[at..].chars().next()?;
        // The quote may be a typographic one (`«`, `“`), longer than a byte.
        let rest = &tag[at + q.len_utf8()..];
        Some(rest[..rest.find(q)?].to_string())
    };
    let num = |s: String| s.trim().trim_end_matches("px").parse::<f32>().ok().filter(|v| *v > 0.0);
    if let (Some(w), Some(h)) = (attr("width").and_then(num), attr("height").and_then(num)) {
        return Some((w, h));
    }
    let vb: Vec<f32> = attr("viewBox")?.split([' ', ',']).filter_map(|v| v.parse().ok()).collect();
    (vb.len() == 4 && vb[2] > 0.0 && vb[3] > 0.0).then(|| (vb[2], vb[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BARS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">
        <rect x="10" y="40" width="30" height="60" fill="#4B5DDF"/><rect x="60" y="10" width="30" height="90" fill="#02A37D"/>
        <text x="10" y="20" font-size="12">CPU</text></svg>"##;

    /// #2505: a model's typographic quotes around a size once cut the tag
    /// inside a letter, and the window fell at every showing of the answer.
    #[test]
    fn a_size_in_typographic_quotes_is_read_too() {
        assert_eq!(asked_size("<svg xmlns=\"http://www.w3.org/2000/svg\" width=«200» height=«100»><rect/></svg>"), None, "no pair of `«`");
        assert_eq!(asked_size("<svg width=”200” height=”100px”>"), Some((200.0, 100.0)));
        assert_eq!(asked_size("<svg width='20' height=\"10\">"), Some((20.0, 10.0)));
        assert_eq!(asked_size("<svg width="), None);
    }

    #[test]
    fn a_chart_is_drawn_at_its_size_and_shrinks_to_the_width() {
        let pic = render(BARS, 600.0, 2.0).unwrap();
        assert_eq!((pic.w, pic.h), (200.0, 100.0), "never bigger than it asks");
        assert_eq!((pic.bitmap.width, pic.bitmap.height), (400, 200), "in the window's pixels");
        let px = |x: u32, y: u32| {
            let i = ((y * pic.bitmap.width + x) * 4) as usize;
            pic.bitmap.rgba[i..i + 4].to_vec()
        };
        assert_eq!(px(50, 150), [0x4B, 0x5D, 0xDF, 255], "the first bar");
        assert_eq!(px(390, 10)[3], 0, "transparent around");
        let narrow = render(BARS, 100.0, 1.0).unwrap();
        assert_eq!((narrow.w, narrow.h), (100.0, 50.0));
    }

    #[test]
    fn broken_huge_and_outside_pictures_do_not_draw() {
        assert!(render("<svg><rect", 300.0, 1.0).is_err(), "does not parse: the code shows instead");
        assert!(render("not svg at all", 300.0, 1.0).is_err());
        let big = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><!--{}--></svg>", "x".repeat(MAX_SOURCE));
        assert!(render(&big, 300.0, 1.0).is_err());
        let file = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image width="10" height="10" xlink:href="/etc/hostname"/></svg>"#;
        let pic = render(file, 300.0, 1.0).expect("the picture draws without what it links to");
        assert!(pic.bitmap.rgba.iter().all(|b| *b == 0), "nothing was read from outside");
        let tall = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="5000"><rect width="100" height="5000"/></svg>"#;
        let pic = render(tall, 600.0, 1.0).unwrap();
        assert!(pic.h <= MAX_HEIGHT && (pic.w - 100.0 * MAX_HEIGHT / 5000.0).abs() < 0.01);
    }

    #[test]
    fn the_size_asked_comes_from_the_root_tag() {
        assert_eq!(asked_size(BARS), Some((200.0, 100.0)));
        assert_eq!(asked_size(r#"<svg viewBox="0 0 640 320"><g/></svg>"#), Some((640.0, 320.0)));
        assert_eq!(asked_size(r#"<svg width="100%" viewBox="0,0,30,10">"#), Some((30.0, 10.0)));
        assert_eq!(asked_size("<svg>"), None);
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An SVG drawn into pixels by `resvg`, at its own size, or larger when
//! it is small: a drawing has no pixels of its own, and a viewer that
//! zooms in wants enough of them.

use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

/// How long a side of a drawing at least comes out, px.
const LEAST_SIDE: f32 = 2048.0;
/// How far into the file its `<svg` tag is looked for.
const HEAD: usize = 4096;

/// Families the generic names of SVG text (`sans-serif`, `serif`,
/// `monospace`) go to, the first one installed; fontdb's own defaults
/// (Arial, Times New Roman) are rarely on Linux.
const SANS: [&str; 5] = ["Inter", "Noto Sans", "DejaVu Sans", "Liberation Sans", "Cantarell"];
const SERIF: [&str; 3] = ["Noto Serif", "DejaVu Serif", "Liberation Serif"];
const MONO: [&str; 4] = ["JetBrains Mono", "Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono"];

/// The system's fonts, read once per process (SVG text needs them).
fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            let has = |db: &usvg::fontdb::Database, name: &str| db.faces().any(|f| f.families.iter().any(|(n, _)| n == name));
            if let Some(f) = SANS.iter().find(|n| has(&db, n)) {
                db.set_sans_serif_family(*f);
            }
            if let Some(f) = SERIF.iter().find(|n| has(&db, n)) {
                db.set_serif_family(*f);
            }
            if let Some(f) = MONO.iter().find(|n| has(&db, n)) {
                db.set_monospace_family(*f);
            }
            Arc::new(db)
        })
        .clone()
}

/// Whether `bytes` are an SVG: XML whose head has an `<svg` tag.
pub(crate) fn is_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(HEAD)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with('<') && text.contains("<svg")
}

/// The drawing as straight RGBA.
pub(crate) fn render(bytes: &[u8], max_pixels: u64) -> Result<(u32, u32, Vec<u8>), String> {
    let options = usvg::Options { fontdb: fonts(), ..usvg::Options::default() };
    let tree = usvg::Tree::from_data(bytes, &options).map_err(|e| super::broken("SVG", e))?;
    let size = tree.size();
    let (w0, h0) = (size.width().max(1.0), size.height().max(1.0));
    let mut k = (LEAST_SIDE / w0.max(h0)).max(1.0);
    // Never past the caller's limit: smaller, as large as it allows.
    let room = (max_pixels as f64 / (w0 as f64 * h0 as f64)).sqrt() as f32;
    k = k.min(room);
    let side = |s: f32, whole: fn(f32) -> f32| whole(s * k).max(1.0) as u32;
    let (mut w, mut h) = (side(w0, f32::round), side(h0, f32::round));
    if w as u64 * h as u64 > max_pixels {
        // Rounded up past the limit: whole pixels down instead, still inside it.
        (w, h) = (side(w0, f32::floor), side(h0, f32::floor));
    }
    super::check(w, h, max_pixels)?;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or(super::TOO_BIG)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    // tiny-skia's pixels are premultiplied; ours are straight.
    let mut rgba = pixmap.take();
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &[u8] = br##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8" fill="#ff0000"/></svg>"##;

    #[test]
    fn a_small_drawing_comes_out_large_and_in_its_colours() {
        assert!(is_svg(SQUARE) && is_svg(b"  <svg/>") && !is_svg(b"<html></html>") && !is_svg(b"svg"));
        let (w, h, px) = render(SQUARE, 100_000_000).unwrap();
        assert_eq!((w, h), (2048, 1024));
        assert_eq!(&px[..4], [255, 0, 0, 255]);
        let (w, h, _) = render(SQUARE, 20_000).unwrap();
        assert!(w * h <= 20_000 && w == 2 * h, "{w}×{h}: as large as the limit lets it be");
        assert_eq!(crate::kind(SQUARE), Some("image/svg+xml"));
    }

    /// A drawing past the limit whose scale rounds a side up past it is
    /// still drawn smaller, not refused.
    #[test]
    fn a_big_drawing_rounded_past_the_limit_is_drawn_inside_it() {
        let big = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12651" height="9489"><rect width="10" height="10" fill="red"/></svg>"#;
        let (w, h, _) = render(big, 120_000_000).expect("drawn smaller");
        assert!(w as u64 * h as u64 <= 120_000_000 && w > 12_000, "{w}×{h}");
    }
}

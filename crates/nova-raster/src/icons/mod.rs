// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Icons as pixels on the CPU: the line icons and art of [`Icon`]
//! ([`pixmap`]), any SVG on their grid ([`svg_pixmap`]) and app icons read
//! from files ([`file_bitmap`]). Whoever draws them keeps the pixels as
//! textures of its own GPU.

mod svg;

use nova_paint::Icon;
use nova_theme::Color;
use resvg::{tiny_skia, usvg};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};
use svg::{battery, branch, sweep, Svg};

/// `icon` of `px`×`px` pixels in `color`, premultiplied RGBA.
pub fn pixmap(icon: Icon, px: u32, color: Color) -> tiny_skia::Pixmap {
    if let Some(svg) = icon.image() {
        // A full-colour image takes only the colour's alpha: faded art.
        if color.a < 1.0 {
            let faded = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g opacity="{}">{svg}</g></svg>"#, color.a);
            return svg_pixmap(&faded, px);
        }
        return svg_pixmap(&svg, px);
    }
    let [r, g, b, _] = color.to_rgba8();
    let paths: std::borrow::Cow<str> = match icon {
        // The top quarter of the ring, as a CSS `border-top-color` paints it.
        Icon::Arc(deg) => format!(r#"<path d="M4 4A11.3 11.3 0 0 1 20 4" stroke-width="1.4" transform="rotate({deg} 12 12)"/>"#).into(),
        Icon::Sweep(deg) => sweep(deg).into(),
        Icon::Branch(last) => branch(last).into(),
        Icon::Battery(level) => battery(level).into(),
        _ => icon.paths().into(),
    };
    let svg = format!(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" color="#{r:02x}{g:02x}{b:02x}" "##,
            r##"stroke="#{r:02x}{g:02x}{b:02x}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<g opacity="{a}">{paths}</g></svg>"##
        ),
        r = r,
        g = g,
        b = b,
        paths = paths,
        a = color.a,
    );
    svg_pixmap(&svg, px)
}

/// An SVG document on the 24 × 24 grid of icons as `px`×`px` pixels,
/// premultiplied RGBA; empty when it does not parse (said in the log).
pub fn svg_pixmap(svg: &str, px: u32) -> tiny_skia::Pixmap {
    let mut pixmap = tiny_skia::Pixmap::new(px.max(1), px.max(1)).expect("icon size is non-zero");
    match usvg::Tree::from_str(svg, &usvg::Options::default()) {
        Ok(tree) => {
            let s = px as f32 / 24.0;
            resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pixmap.as_mut());
        }
        Err(err) => tracing::warn!(%err, "svg failed to parse"),
    }
    pixmap
}

/// An SVG or PNG file fit into `px`×`px` pixels, or `None` when it cannot
/// be read or draws nothing (the launcher then shows its letter tile).
/// Reads and decodes: for a worker thread, never the frame's path.
pub fn file_bitmap(path: &Path, px: u32) -> Option<nova_paint::Bitmap> {
    let data = std::fs::read(path).ok()?;
    let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    rasterize_data(&data, svg, px).map(|p| nova_paint::Bitmap::new(px, px, p.take()))
}

fn rasterize_data(data: &[u8], svg: bool, px: u32) -> Option<tiny_skia::Pixmap> {
    let mut out = tiny_skia::Pixmap::new(px, px)?;
    if svg {
        let tree = usvg::Tree::from_data(data, &file_svg_options(data)).ok()?;
        let size = tree.size();
        let s = px as f32 / size.width().max(size.height());
        let (dx, dy) = ((px as f32 - size.width() * s) / 2.0, (px as f32 - size.height() * s) / 2.0);
        resvg::render(&tree, tiny_skia::Transform::from_row(s, 0.0, 0.0, s, dx, dy), &mut out.as_mut());
    } else {
        let img = tiny_skia::Pixmap::decode_png(data).ok()?;
        let s = px as f32 / img.width().max(img.height()) as f32;
        let (dx, dy) = ((px as f32 - img.width() as f32 * s) / 2.0, (px as f32 - img.height() as f32 * s) / 2.0);
        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
        out.draw_pixmap(0, 0, img.as_ref(), &paint, tiny_skia::Transform::from_row(s, 0.0, 0.0, s, dx, dy), None);
    }
    out.pixels().iter().any(|p| p.alpha() > 0).then_some(out)
}

/// Options for an SVG file: with the system's fonts when it draws text
/// (XTerm's icon is the letters «XT»), read once, on the first such file.
fn file_svg_options(data: &[u8]) -> usvg::Options<'static> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let mut options = usvg::Options::default();
    if data.windows(5).any(|w| w == b"<text") {
        options.fontdb = FONTS
            .get_or_init(|| {
                let mut db = usvg::fontdb::Database::new();
                db.load_system_fonts();
                generic_families(&mut db);
                Arc::new(db)
            })
            .clone();
    }
    options
}

/// `serif`, `sans-serif` and `monospace` as fonts this system has: usvg
/// falls back to `serif` for a font that is missing (XTerm's «T» asks for
/// URW Bookman), and fontdb's own choice, Times New Roman, is rarely there.
fn generic_families(db: &mut usvg::fontdb::Database) {
    let first = |db: &usvg::fontdb::Database, names: &[&str]| {
        names.iter().find(|name| db.faces().any(|f| f.families.iter().any(|(n, _)| n == *name))).map(|n| n.to_string())
    };
    if let Some(serif) = first(db, &["DejaVu Serif", "Noto Serif", "Liberation Serif", "FreeSerif"]) {
        db.set_serif_family(serif);
    }
    if let Some(sans) = first(db, &["DejaVu Sans", "Noto Sans", "Liberation Sans", "Ubuntu", "FreeSans"]) {
        db.set_sans_serif_family(sans);
    }
    if let Some(mono) = first(db, &["DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono", "Ubuntu Mono"]) {
        db.set_monospace_family(mono);
    }
}

/// tiny-skia's premultiplied RGBA bytes as ARGB8888 (little-endian B, G, R, A).
pub fn argb(mut rgba: Vec<u8>) -> Vec<u8> {
    for p in rgba.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_runs_its_thread_from_edge_to_edge_and_the_last_ends_in_its_bend() {
        // A 30 px row at 2×: the thread at x 4 (2 px in), the twig at y 30.
        let alpha = |p: &tiny_skia::Pixmap, x: u32, y: u32| p.pixel(x, y).map_or(0u32, |c| u32::from(c.alpha()));
        let mid = pixmap(Icon::Branch(false), 60, Color::WHITE);
        assert!((0..60).all(|y| alpha(&mid, 3, y) + alpha(&mid, 4, y) > 200), "no gap in the thread: the next row's picks it up");
        let last = pixmap(Icon::Branch(true), 60, Color::WHITE);
        assert!(alpha(&last, 3, 0) + alpha(&last, 4, 0) > 200 && alpha(&last, 3, 50) + alpha(&last, 4, 50) == 0, "the last one's thread stops");
        // The bend leaves the thread inward, never out past it.
        assert!((0..60).all(|y| alpha(&last, 1, y) == 0), "nothing left of the thread");
        assert!(alpha(&last, 16, 29) + alpha(&last, 16, 30) > 200 && alpha(&last, 26, 30) == 0, "the twig at the middle ends 12 px in");
    }

    #[test]
    fn argb_swaps_red_and_blue() {
        assert_eq!(argb(vec![1, 2, 3, 4, 5, 6, 7, 8]), vec![3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn a_file_icon_drawn_with_text_shows_and_an_empty_one_is_none() {
        let text = br#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><text x="4" y="40" font-family="DejaVu Sans" font-size="40">X</text></svg>"#;
        let pixmap = rasterize_data(text, true, 32).expect("the letter is drawn with a system font");
        assert!(pixmap.pixels().iter().any(|p| p.alpha() > 0));
        let empty = br#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><rect width="48" height="48" fill="none"/></svg>"#;
        assert!(rasterize_data(empty, true, 32).is_none(), "nothing drawn: no icon");
    }
}

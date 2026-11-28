// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An icon file (SVG or PNG) drawn into a square, centred, keeping its
//! proportions. SVG text gets the system's fonts, loaded once, and only
//! for a file that has text.

use resvg::{
    tiny_skia::{self, FilterQuality, Pixmap, PixmapPaint, Transform},
    usvg,
};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

/// Files larger than this are not icons.
const MAX_FILE: u64 = 4 << 20;

/// The file at `path` drawn `px` square; `None` when it cannot be read,
/// is of another format, or draws nothing.
pub fn file(path: &Path, px: u32) -> Option<Pixmap> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    data_of(&data, ext == "svg" || ext == "svgz", px)
}

/// `data` drawn `px` square.
pub fn data_of(data: &[u8], svg: bool, px: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(px, px)?;
    if svg {
        let tree = usvg::Tree::from_data(data, &options(data)).ok()?;
        let size = tree.size();
        let s = px as f32 / size.width().max(size.height());
        let (dx, dy) = ((px as f32 - size.width() * s) / 2.0, (px as f32 - size.height() * s) / 2.0);
        resvg::render(&tree, Transform::from_row(s, 0.0, 0.0, s, dx, dy), &mut out.as_mut());
    } else {
        let img = tiny_skia::Pixmap::decode_png(data).ok()?;
        let s = px as f32 / img.width().max(img.height()) as f32;
        let (dx, dy) = ((px as f32 - img.width() as f32 * s) / 2.0, (px as f32 - img.height() as f32 * s) / 2.0);
        let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() };
        out.draw_pixmap(0, 0, img.as_ref(), &paint, Transform::from_row(s, 0.0, 0.0, s, dx, dy), None);
    }
    out.pixels().iter().any(|p| p.alpha() > 0).then_some(out)
}

/// SVG options: the system's fonts when the file draws text.
fn options(data: &[u8]) -> usvg::Options<'static> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let mut options = usvg::Options::default();
    if data.windows(5).any(|w| w == b"<text") {
        options.fontdb = FONTS
            .get_or_init(|| {
                let mut db = usvg::fontdb::Database::new();
                db.load_system_fonts();
                Arc::new(db)
            })
            .clone();
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#3D7EFF"/></svg>"##;

    #[test]
    fn svg_fills_the_square() {
        let out = data_of(SQUARE.as_bytes(), true, 36).unwrap();
        let p = out.pixel(18, 18).unwrap();
        assert_eq!((out.width(), p.red(), p.green(), p.blue(), p.alpha()), (36, 0x3D, 0x7E, 0xFF, 255));
    }

    #[test]
    fn png_round_trips_through_a_file() {
        let mut src = Pixmap::new(8, 8).unwrap();
        src.fill(tiny_skia::Color::from_rgba8(255, 59, 48, 255));
        let dir = std::env::temp_dir().join(format!("nova-trayd-raster-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("red.png");
        src.save_png(&path).unwrap();
        let out = file(&path, 24).unwrap();
        let p = out.pixel(12, 12).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (255, 59, 48));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_drawn_is_none() {
        let empty = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#;
        assert!(data_of(empty.as_bytes(), true, 16).is_none());
        assert!(data_of(b"not an image", false, 16).is_none());
        assert!(file(Path::new("/nonexistent/icon.png"), 16).is_none());
    }
}

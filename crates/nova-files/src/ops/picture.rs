// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture for Quick Look: a file `nova-image` reads (told by its first
//! bytes, not its name), turned upright and made small enough for the
//! panel with Lanczos, or a PDF's first page drawn by `nova-pdf` at that
//! size; premultiplied for the screen.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

/// Bigger files are not read for a preview: they would hold up the pool.
const MAX_FILE: u64 = 200 << 20;
/// Nor pictures of more pixels (a small file can claim a huge picture).
const MAX_PIXELS: u64 = 120_000_000;

/// Premultiplied RGBA rows.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture {}×{}", self.width, self.height)
    }
}

/// The picture at `path` fitted into a square of `side` px (never made
/// larger); none when it is no picture or cannot be read.
pub fn picture_head(path: &Path, side: u32) -> Option<Picture> {
    let mut file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    // The first bytes say whether it is a picture: a text file is not read whole.
    let mut head = [0u8; 4096];
    let n = file.read(&mut head).ok()?;
    let pdf = nova_pdf::is_pdf(&head[..n]);
    if !pdf {
        nova_image::kind(&head[..n])?;
    }
    let mut bytes = head[..n].to_vec();
    file.read_to_end(&mut bytes).ok()?;
    if pdf {
        return first_page(bytes, side);
    }
    let (w, h, mut rgba) = nova_image::decode(&bytes, MAX_PIXELS).ok()?;
    nova_image::premultiply(&mut rgba);
    Some(fit(Picture { width: w, height: h, rgba: Arc::new(rgba) }, side))
}

/// `p` fitted into a square of `side` px with Lanczos, never made larger.
pub(crate) fn fit(p: Picture, side: u32) -> Picture {
    let (w, h) = (p.width, p.height);
    let k = (side as f64 / w.max(h) as f64).min(1.0);
    if k >= 1.0 {
        return p;
    }
    let (tw, th) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
    let whole = nova_image::Region { x: 0.0, y: 0.0, w: w as f64, h: h as f64 };
    Picture { width: tw, height: th, rgba: Arc::new(nova_image::resample(&p.rgba, w, h, whole, tw, th)) }
}

/// A PDF's first page fitted into `side` px (a locked one shows nothing).
fn first_page(bytes: Vec<u8>, side: u32) -> Option<Picture> {
    let doc = nova_pdf::open(std::sync::Arc::new(bytes), "").ok()?;
    let (w, h) = doc.size(0)?;
    let (width, height, rgba) = nova_pdf::page(&*doc, 0, side as f32 / w.max(h))?;
    Some(Picture { width, height, rgba: Arc::new(rgba) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 200×100 pt page filled red (xref offsets left to the reader's repair).
    const PAGE: &[u8] = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>\nendobj\n4 0 obj\n<< /Length 24 >>\nstream\n1 0 0 rg 0 0 200 100 re f\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";

    #[test]
    fn a_picture_is_fitted_and_text_is_not_one() {
        let dir = std::env::temp_dir().join(format!("nova-files-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("wide.svg");
        std::fs::write(&svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="10"><rect width="40" height="10" fill="red"/></svg>"#).unwrap();
        let p = picture_head(&svg, 400).unwrap();
        assert_eq!((p.width, p.height), (400, 100));
        assert_eq!(&p.rgba[..4], [255, 0, 0, 255]);
        let text = dir.join("notes.txt");
        std::fs::write(&text, "hello").unwrap();
        assert!(picture_head(&text, 400).is_none());
        assert!(picture_head(&dir, 400).is_none(), "a folder");
        let pdf = dir.join("page.pdf");
        std::fs::write(&pdf, PAGE).unwrap();
        let p = picture_head(&pdf, 400).unwrap();
        assert_eq!((p.width, p.height), (400, 200), "the first page, fitted");
        assert_eq!(&p.rgba[..4], [255, 0, 0, 255], "drawn: its fill");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

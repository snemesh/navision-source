// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! PDF pages to pixels: a document behind [`Document`], so the engine is
//! an adapter (now `hayro`, pure Rust: [`hayro_doc`]). Any part of a page
//! is drawn at any size, so a zoomed page stays sharp. A file locked by a
//! password says so ([`OpenError::Password`]); one locked only against
//! printing or copying opens as it is. Blocks: draw off the main thread.

mod hayro_doc;

use std::sync::Arc;

/// A part of a page, in its points (1/72 inch), from the top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// An open PDF.
pub trait Document: Send + Sync {
    /// How many pages.
    fn pages(&self) -> usize;
    /// Page `i`'s size as it is shown (turned as the file says), points.
    fn size(&self, i: usize) -> Option<(f32, f32)>;
    /// Premultiplied RGBA of `area` of page `i` on white, `w`×`h` px; none
    /// for no such page or one the engine could not draw.
    fn draw(&self, i: usize, area: Area, w: u32, h: u32) -> Option<Vec<u8>>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpenError {
    /// The file opens only with a password (this one, if one was given, is not it).
    Password,
    /// Not a PDF, or one broken past reading.
    Broken,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            OpenError::Password => "PDF защищён паролем",
            OpenError::Broken => "PDF повреждён",
        })
    }
}

/// A PDF, by its first bytes: `%PDF-` near the start (some files have a
/// little before it, as readers allow).
pub fn is_pdf(head: &[u8]) -> bool {
    head[..head.len().min(1024)].windows(5).any(|w| w == b"%PDF-")
}

/// The PDF in `bytes`, opened with `password` ("" for none).
pub fn open(bytes: Arc<Vec<u8>>, password: &str) -> Result<Arc<dyn Document>, OpenError> {
    hayro_doc::HayroDoc::open(bytes, password).map(|d| Arc::new(d) as Arc<dyn Document>)
}

/// Page `i` of `doc` whole, `scale` px per point: its width, height and
/// premultiplied RGBA.
pub fn page(doc: &dyn Document, i: usize, scale: f32) -> Option<(u32, u32, Vec<u8>)> {
    let (pw, ph) = doc.size(i)?;
    let (w, h) = (((pw * scale).round() as u32).max(1), ((ph * scale).round() as u32).max(1));
    Some((w, h, doc.draw(i, Area { x: 0.0, y: 0.0, w: pw, h: ph }, w, h)?))
}

#[cfg(test)]
mod tests;

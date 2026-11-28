// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Text on a picture: its words, where each is and which line it is on,
//! and the text they make, line by line. An OCR engine reads it behind
//! [`Reader`]; the one NovaOS has is Tesseract ([`Tesseract`]), run as a
//! process of its own, so a crash or a hang there takes nothing down.
//! Reading blocks: callers run it on a worker thread.

mod page;
mod prepare;
mod tesseract;

pub use page::{Page, Word};
pub use prepare::prepare;
pub use tesseract::Tesseract;

use std::fmt;

/// Why there is no text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No engine is installed: [`INSTALL`] puts one in place.
    Missing,
    /// The engine ran and failed; its words.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Missing => write!(f, "text recognition is not installed (tesseract-ocr)"),
            Error::Failed(why) => write!(f, "text recognition failed: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// An OCR engine.
pub trait Reader: Send + Sync {
    /// The words on `rgba` (straight or premultiplied RGBA rows of `size`),
    /// in its pixels.
    fn read(&self, rgba: &[u8], size: (u32, u32)) -> Result<Page, Error>;
}

/// The engine there is: Tesseract when installed (or named by
/// `NOVA_TESSERACT`), else none.
pub fn reader() -> Option<Box<dyn Reader>> {
    Tesseract::find().map(|t| Box::new(t) as Box<dyn Reader>)
}

/// Read `rgba` with the engine there is.
pub fn read(rgba: &[u8], size: (u32, u32)) -> Result<Page, Error> {
    reader().ok_or(Error::Missing)?.read(rgba, size)
}

/// The words of the PNG at `path`.
pub fn read_png(path: &std::path::Path) -> Result<Page, Error> {
    let (size, rgba) = prepare::load_png(path).map_err(Error::Failed)?;
    read(&rgba, size)
}

/// The words of a PNG held in memory, as a screenshot comes over the
/// control socket.
pub fn read_png_bytes(png: &[u8]) -> Result<Page, Error> {
    let (size, rgba) = prepare::decode_png_bytes(png).map_err(Error::Failed)?;
    read(&rgba, size)
}

/// What installs an engine as root (`apt-get`; run through `nova-sudo`,
/// which asks the user): Tesseract with Russian and English.
pub const INSTALL: [&str; 6] = ["apt-get", "install", "-y", "tesseract-ocr", "tesseract-ocr-rus", "tesseract-ocr-eng"];

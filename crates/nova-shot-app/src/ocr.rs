// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ⇧⌘C: the picture's text to the clipboard. The kept part of the picture,
//! without the marks, is read by OCR ([`nova_ocr`]) on a thread; the text
//! wakes the window.

use crate::window::ShotWindow;
use nova_app::{Cx, Waker};
use nova_shot::{Document, Image};
use std::sync::mpsc;

/// What reading the picture gave.
pub type Read = Result<nova_ocr::Page, nova_ocr::Error>;

#[derive(Default)]
pub struct Ocr {
    pending: Option<mpsc::Receiver<Read>>,
}

impl Ocr {
    /// Read `doc`'s kept part (the picture's pixels within it); [`Self::poll`]
    /// has the words. Another read waits for this one.
    pub fn start(&mut self, doc: &Document, waker: &Waker) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (rgba, size) = kept(doc.image(), doc.crop());
        let (tx, rx) = mpsc::channel();
        let waker = waker.clone();
        let spawned = std::thread::Builder::new().name("nova-shot-ocr".into()).spawn(move || {
            let _ = tx.send(nova_ocr::read(&rgba, size));
            waker();
        });
        match spawned {
            Ok(_) => self.pending = Some(rx),
            Err(err) => tracing::warn!(%err, "cannot read the picture's text"),
        }
        self.pending.is_some()
    }

    pub fn poll(&mut self) -> Option<Read> {
        let done = self.pending.as_ref()?.try_recv().ok()?;
        self.pending = None;
        Some(done)
    }
}

/// The picture's pixels within `area` (the crop; past the picture there
/// is no text): RGBA rows and their size.
fn kept(img: &Image, area: nova_anim::RectF) -> (Vec<u8>, (u32, u32)) {
    // A crop past the picture's edge (the grown canvas alone) has none of it.
    let x0 = (area.x.max(0.0).round() as u32).min(img.width);
    let y0 = (area.y.max(0.0).round() as u32).min(img.height);
    let x1 = ((area.x + area.w).round().max(0.0) as u32).min(img.width);
    let y1 = ((area.y + area.h).round().max(0.0) as u32).min(img.height);
    let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y0 + h {
        let row = ((y * img.width + x0) * 4) as usize;
        px.extend_from_slice(&img.rgba[row..row + (w * 4) as usize]);
    }
    (px, (w, h))
}

impl ShotWindow {
    /// ⇧⌘C: read the picture's text.
    pub(crate) fn copy_text(&mut self) {
        let Some(doc) = self.doc.as_ref() else { return };
        if self.ocr.start(doc, &self.waker) {
            self.say("Читаю текст…");
        }
    }

    /// The text is read: to the clipboard.
    pub(crate) fn text_read(&mut self, cx: &mut Cx, read: Read) {
        match read {
            Ok(page) if page.is_empty() => self.say("Текста на снимке не нашлось"),
            Ok(page) => {
                cx.copy(page.text());
                self.say(format!("Текст скопирован · {}", nova_words::count(page.lines(), ["строка", "строки", "строк"])));
            }
            Err(nova_ocr::Error::Missing) => self.say("Нет распознавания текста — ⇧⊞2 предложит его поставить"),
            Err(err) => {
                tracing::warn!(%err, "the picture's text");
                self.say("Текст не распознан");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;

    #[test]
    fn only_the_kept_part_of_the_picture_is_read() {
        let mut rgba = vec![0u8; 4 * 3 * 4];
        rgba[(5 * 4)..(5 * 4 + 4)].copy_from_slice(&[9, 9, 9, 255]);
        let img = Image { width: 4, height: 3, rgba };
        let (px, size) = kept(&img, RectF::new(1.0, 1.0, 2.0, 2.0));
        assert_eq!(size, (2, 2));
        assert_eq!(&px[..4], &[9, 9, 9, 255], "the picture's (1, 1) first");
        // A canvas grown past the picture: only the picture's part.
        assert_eq!(kept(&img, RectF::new(-50.0, -50.0, 500.0, 500.0)).1, (4, 3));
    }

    /// A crop of the canvas grown past the picture, none of the picture in
    /// it, reads nothing (and does not slice past the pixels).
    #[test]
    fn a_crop_past_the_picture_reads_nothing() {
        let img = Image { width: 4, height: 3, rgba: vec![255; 4 * 3 * 4] };
        assert_eq!(kept(&img, RectF::new(6.0, 0.0, 10.0, 3.0)), (Vec::new(), (0, 3)));
        assert_eq!(kept(&img, RectF::new(0.0, 5.0, 4.0, 3.0)).0, Vec::<u8>::new());
    }
}

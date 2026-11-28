// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The [`Document`] adapter over `hayro` (LaurenzV/hayro): a pure Rust
//! PDF reader and rasterizer tested on the pdf.js and PDFBox corpora,
//! with its decryption (RC4, AES-128, AES-256) ported from pdf.js. A
//! panic inside it is caught: one bad page is a page not drawn.

use crate::{Area, Document, OpenError};
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfData};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{render_into, RenderCache, RenderSettings};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// The most pixels a side may have: `vello_cpu` counts them in `u16`.
const MAX_SIDE: u32 = u16::MAX as u32;

pub struct HayroDoc {
    pdf: Pdf,
}

impl HayroDoc {
    pub fn open(bytes: Arc<Vec<u8>>, password: &str) -> Result<Self, OpenError> {
        let data = PdfData::from(bytes);
        match catch_unwind(AssertUnwindSafe(move || Pdf::new_with_password(data, password))) {
            Ok(Ok(pdf)) => Ok(Self { pdf }),
            Ok(Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected))) => Err(OpenError::Password),
            Ok(Err(err)) => {
                tracing::debug!(?err, "pdf: cannot open");
                Err(OpenError::Broken)
            }
            Err(_) => Err(OpenError::Broken),
        }
    }
}

impl Document for HayroDoc {
    fn pages(&self) -> usize {
        self.pdf.pages().len()
    }

    fn size(&self, i: usize) -> Option<(f32, f32)> {
        self.pdf.pages().get(i).map(|p| p.render_dimensions())
    }

    fn draw(&self, i: usize, area: Area, w: u32, h: u32) -> Option<Vec<u8>> {
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || area.w <= 0.0 || area.h <= 0.0 {
            return None;
        }
        let pages = self.pdf.pages();
        let page = pages.get(i)?;
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            let mut ctx = RenderContext::new(w as u16, h as u16);
            // The area onto the pixmap; the page's own turn and crop first.
            let transform = Affine::scale_non_uniform(w as f64 / area.w as f64, h as f64 / area.h as f64)
                * Affine::translate((-area.x as f64, -area.y as f64))
                * page.initial_transform(true).to_kurbo();
            let cache = RenderCache::new();
            render_into(page, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &mut ctx, transform);
            ctx.flush();
            let mut pixmap = Pixmap::new(w as u16, h as u16);
            ctx.render_with(&mut pixmap, &mut Resources::default(), RasterizerSettings { target_init: TargetInit::Clear(WHITE), ..Default::default() });
            pixmap.data_as_u8_slice().to_vec()
        }));
        match drawn {
            Ok(px) => Some(px),
            Err(_) => {
                tracing::warn!(page = i, "pdf: the page could not be drawn");
                None
            }
        }
    }
}

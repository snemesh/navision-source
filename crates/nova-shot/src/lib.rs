// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshot markup editor (`nova-shot`) as a model, free of Wayland
//! and the GPU: a picture, the marks drawn over it (arrows in four styles,
//! straight or curved, ovals, boxes, lines, the highlighter, text plain, on
//! a plate or as a callout, numbered steps, blur, spotlights), a crop, a
//! canvas that grows when marks go past the picture, the tools that make
//! marks from a press and a drag, and undo.
//!
//! Marks are drawn on pixels by one implementation ([`raster`]) for the
//! window, where each mark becomes a small bitmap at the screen's
//! resolution, and for the PNG ([`export`]) at the picture's: what the
//! user sees is what is saved.
//!
//! Coordinates are the picture's pixels; sizes of strokes and text grow
//! with the picture ([`Document::unit`]), so a mark looks the same on a 4K
//! screenshot as on a small one.

pub mod ai;
pub mod arrow;
pub mod callout;
pub mod caret;
pub mod doc;
pub mod export;
pub mod geom;
mod history;
pub mod image;
pub mod mark;
pub mod raster;
pub mod tool;

pub use arrow::{ArrowStyle, Head};
pub use callout::TextFrame;
pub use doc::{Document, Edit, Typed};
pub use geom::Pt;
pub use image::Image;
pub use mark::{Mark, Rgba, Shape, Width, PALETTE};
pub use raster::{Fonts, Xf};
pub use tool::ToolKind;

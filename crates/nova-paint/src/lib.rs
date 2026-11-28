// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the NovaOS shell paints, as plain data: the primitives of a frame,
//! text, plate and shadow styles, icons, the voice orb's and the
//! wallpaper's looks, text measurement and word wrap ([`wrap`]), and the controls the shell and the
//! apps share: buttons of Liquid Glass and the springs of their press
//! ([`press`]), the frosted glass of menus ([`Frost`]), keycaps, grooves and toggles of thin glass, sliders and accent
//! swatches, with the accent kept legible whichever the user picks; ids
//! that name a prim from frame to frame ([`Ids`]) and the apps' shared
//! shadow recipes ([`recipe`]); what a place is to a screen reader ([`access`]); the
//! wallpaper's star dust ([`stars`]).
//!
//! The chrome (`nova-shell-ui`) and NovaOS's apps describe a frame with
//! these types and the GPU renderer (`nova-render`) draws them. Keeping
//! them here, free of Smithay and the GPU, lets the chrome and the apps be
//! built and tested without either.

pub mod accent;
pub mod access;
mod bitmap;
pub mod button;
mod frost;
pub mod hint;
pub mod kit;
mod icon;
mod ids;
mod liquid;
mod orb;
mod prim;
pub mod press;
pub mod recipe;
pub mod slide;
pub mod slider;
mod style;
pub mod stars;
mod swatch;
mod text;
pub mod text_effect;
mod thin;
pub mod toast;
pub mod toggle;
mod wallpaper;
pub mod wrap;

pub use bitmap::Bitmap;
pub use button::Button;
pub use frost::Frost;
pub use icon::Icon;
pub use ids::{churn, Ids};
pub use liquid::{Glass, Ground, Press, Tint, GROOVE_INSET};
pub use orb::{OrbChannels, OrbPhase, OrbView};
pub use press::Presses;
pub use prim::{LayerSlot, Prim};
pub use slide::{SlideAt, Slides};
pub use slider::Slider;
pub use style::{BackdropStyle, PlateStyle, ShadowStyle};
pub use swatch::Swatch;
pub use text::{ellipsize_with, field_span, Measure, TextStyle};
pub use thin::Thin;
pub use toggle::Toggle;
pub use wallpaper::{WallpaperLook, WAVES};

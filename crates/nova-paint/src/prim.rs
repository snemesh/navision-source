// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::{BackdropStyle, Bitmap, Icon, OrbView, PlateStyle, ShadowStyle, TextStyle, WallpaperLook};
use nova_anim::RectF;
use nova_core::WindowId;
use nova_theme::Color;

/// Something to draw, back to front. The shell's chrome and every NovaOS
/// app's window are lists of these; `nova-render` turns them into GPU
/// elements with one implementation for both.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Prim {
    Shadow { id: String, frame: RectF, style: ShadowStyle },
    Plate { id: String, rect: RectF, style: PlateStyle },
    /// Frosted glass's backdrop: what was drawn before it inside `rect`,
    /// its corners rounded, shown blurred (an app's menu over its own list).
    /// Its plate, translucent, comes after it. Drawn where the renderer
    /// can see what lies under it (NovaOS's apps); elsewhere nothing, and
    /// the plate must be dense enough on its own.
    Backdrop { id: String, rect: RectF, style: BackdropStyle },
    /// Where the client's content goes (drawn by the compositor).
    Content { window: WindowId },
    Text { pos: (f32, f32), text: String, style: TextStyle },
    Icon { rect: RectF, icon: Icon, color: Color },
    Orb { rect: RectF, view: OrbView },
    /// Pixels the app made, stretched over `rect` (the GPU scales them);
    /// `src`: only this part of them (in their pixels), all without it.
    /// Not in serde: Remote Navision sends its pixels once, by hash.
    #[cfg_attr(feature = "serde", serde(skip))]
    Bitmap { rect: RectF, bitmap: Bitmap, src: Option<RectF> },
    /// A wallpaper in miniature with rounded corners, drawn by the
    /// desktop's own shader: still (no drift, no star dust).
    Wallpaper { id: String, rect: RectF, radius: f32, look: WallpaperLook },
    /// Where other programs' layer surfaces of this slot go (drawn by the compositor).
    Layers(LayerSlot),
    /// The prims after it, up to the next `Opacity`, are drawn at this
    /// opacity (1: as they are): a part of the chrome fading in or out
    /// (the dock sliding away) without a colour of it changing. Other
    /// programs' surfaces in its span ([`Prim::Content`], [`Prim::Layers`])
    /// are drawn as they are.
    Opacity(f32),
    /// Gaussian sigma in logical pixels for subsequent Text prims, until
    /// the next TextEffect. Zero restores the original drawing path.
    /// Does not affect shaping, measurement, accessibility or other prims.
    /// Renderers normalize invalid values with `text_effect::blur`.
    TextEffect { blur: f32 },
    /// The prims after it, up to the next `Clip`, are drawn only inside
    /// this rect; `None`: everywhere again. A scrolled list's rows end where
    /// its view does, cut through. NovaOS's apps honour it (`nova-app`);
    /// the compositor's chrome does not yet and draws them whole.
    Clip(Option<RectF>),
}

impl Prim {
    /// The id of shadow `i` cast by the shape `id`. The shadows of one
    /// shape share it as their group ([`Prim::shadow_group`]), and the
    /// renderer bakes a group's consecutive shadows into one texture.
    pub fn shadow_id(id: &str, i: usize) -> String {
        format!("{id}-sh{i}")
    }

    /// The shape whose shadow `id` is ([`Prim::shadow_id`]).
    pub fn shadow_group(id: &str) -> &str {
        id.rsplit_once("-sh").map_or(id, |(group, _)| group)
    }
}

/// Where surfaces of other programs' panels, docks, launchers and
/// wallpapers (wlr-layer-shell) go in the stack. NovaOS's own top bar and
/// dock count as panels of the shell: they sit under the top layer, and
/// exclusive zones push them inwards (`ShellInput::zone` in
/// `nova-shell-ui`), so the two never cover each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LayerSlot {
    /// Background, then bottom layer: over NovaOS's wallpaper, under the windows.
    Below,
    /// The top layer: over the windows, NovaOS's top bar and dock; under
    /// NovaOS's panels (Settings, «Программы», the power menu) and the Vox
    /// orb, which the user opened or which answers the user right now.
    /// A focused fullscreen window covers it, as the protocol suggests.
    Top,
    /// The overlay layer: over everything NovaOS draws; only the cursor is higher.
    Overlay,
}

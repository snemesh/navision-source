// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Design tokens (`design/tokens.json`) as a typed theme.
//!
//! The same file drives the HTML prototype and the compositor, so a token
//! changed by the designer shows up in both without touching code.

mod appearance;
mod choice;
mod color;
mod material;
mod mix;
mod raw;
mod recolor;

pub use appearance::{glass_alpha, Appearance, GlassPrefs};
pub use choice::Choice;
pub use color::{Color, ParseColorError};
pub use material::{GrooveGlass, Hover, Lens, LiquidGlass, PressLight, ThinGlass};
pub use recolor::Recolor;

use serde::Deserialize;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("cannot read tokens file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid tokens file: {0}")]
    Json(#[from] serde_json::Error),
    #[error("bad color `{value}` in {field}: {source}")]
    Color { field: &'static str, value: String, source: ParseColorError },
    #[error("the tokens offer no accents")]
    NoAccents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Mode {
    Light,
    Dark,
}

/// Colors and materials that differ between light and dark mode.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Palette {
    pub text: Color,
    pub text_secondary: Color,
    /// Placeholders and hints (the kit's `--ink-3`).
    pub text_tertiary: Color,
    pub window: Color,
    pub window_dim: Color,
    pub tile_top: Color,
    pub tile_bottom: Color,
    pub edge: Color,
    pub hair: Color,
    pub shadow: Color,
    pub shadow_soft: Color,
    pub edge_in: Color,
    pub hair_soft: Color,
    pub rim: Color,
    pub rim_low: Color,
    pub line: Color,
    pub track: Color,
    pub tile_strong_top: Color,
    pub tile_strong_bottom: Color,
    pub ring_gap: Color,
    pub solid_window: Color,
    pub wallpaper_base: Color,
    /// Colors of the wallpaper in use, in the order of [`Wallpaper::light`]:
    /// the first of [`Theme::wallpapers`] until [`Theme::choose_wallpaper`].
    pub wallpaper: Vec<Color>,
    /// Frame of terminal windows without backdrop blur, top to bottom.
    pub terminal_frame: [Color; 2],
    /// A battery's charge meter (the kit's `--success-top` → `--success`).
    pub charge: [Color; 2],
    /// A sheet over the control centre's tiles (the kit's `--sheet`).
    pub sheet: Color,
    /// The night mode's warm layer, multiplied over the frame (the kit's `--warm`).
    pub warm: Color,
    /// Title-bar sheen of shell windows (Settings), fading to transparent.
    pub sheen: Color,
    /// Shade over the desktop behind a modal dialog.
    pub scrim: Color,
    /// Under a hovered button of the bars and window controls (`--hover`).
    pub hover: Color,
    /// Liquid glass of buttons and chosen segments on this ground (`glass.liquid`).
    pub liquid: LiquidGlass,
    /// Thin glass of keycaps, grooves and the bead on this ground (`glass.thinPlate`).
    pub thin: ThinGlass,
}

impl Palette {
    /// Window glass `fill` over the wallpaper as glass without a backdrop
    /// blur shows it: opaque, tinted by the wallpaper's mean colour as much
    /// as `fill` lets it through. The shell's window frames are this, and
    /// an app's frosted glass blurs over it.
    pub fn frosted(&self, fill: Color) -> Color {
        let n = self.wallpaper.len().max(1) as f32;
        let mean = |f: fn(&Color) -> f32| self.wallpaper.iter().map(f).sum::<f32>() / n;
        let (r, g, b) = (mean(|c| c.r), mean(|c| c.g), mean(|c| c.b));
        let k = fill.a;
        Color::rgba(fill.r * k + r * (1.0 - k), fill.g * k + g * (1.0 - k), fill.b * k + b * (1.0 - k), 1.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Accent {
    pub nova: Color,
    pub agent_from: Color,
    pub agent_to: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    /// The user's accent, one of [`Theme::accents`] (the first until
    /// [`Theme::styled`] picks another): switches that are on, main
    /// buttons, chosen segments, ticks, the active desktop.
    pub chosen: [Color; 2],
    /// Violet gradient: Nova and Помощник, NovaOS itself in the power menu.
    pub focus_on: [Color; 2],
    /// Red gradient: rebooting and powering off.
    pub danger_soft: [Color; 2],
    /// Settings section icons.
    pub sky: [Color; 2],
    pub slate: [Color; 2],
    pub peach: [Color; 2],
    pub mint: [Color; 2],
    pub rose: [Color; 2],
    /// Warm orange: the night mode's button and layer (the kit's `--night`).
    pub night: [Color; 2],
    /// Ring of the Vox caption after an error.
    pub error: Color,
    /// Text and icons on accent gradients.
    pub on_accent: Color,
}

/// Fixed colors of the shell chrome, the same in both modes.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChromeColors {
    /// `--glass-strong`: discs under white dock icons in the dark theme.
    pub glass_strong: Color,
    /// Inner top highlight of gradient buttons.
    pub button_rim: Color,
    /// Inner top highlight of dock icons.
    pub dock_icon_rim: Color,
    /// Glass over the theme previews in Settings.
    pub preview_glaze: Color,
    pub knob: Color,
    pub knob_shadow: Color,
}

/// Terminal windows: a dark frame in both modes.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TerminalColors {
    /// The frame over blurred wallpaper.
    pub frame_blur: Color,
    pub rim: Color,
    pub rim_low: Color,
    /// Title bar text: app name, then the window title.
    pub title: Color,
    pub title_secondary: Color,
    /// Fill of the title bar buttons.
    pub control: Color,
    /// The prompt color, also the terminal's icon.
    pub prompt: Color,
    /// The top bar's app badge for a terminal.
    pub app_dot: Color,
    /// The text on a terminal's screen.
    pub text: Color,
    /// The screen of a terminal drawn inside an app (Помощник's
    /// «Терминал»): light theme, dark theme.
    pub screen: [Color; 2],
    /// The 16 colours programs name: 0–7 and their bright 8–15.
    pub ansi: [Color; 16],
}

/// A dock app's icon: gradient fill and glyph color.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AppColors {
    pub fill: [Color; 2],
    pub fg: Color,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Apps {
    pub files: AppColors,
    pub browser: AppColors,
    pub terminal: AppColors,
    pub claude: AppColors,
    pub editor: AppColors,
    pub monitor: AppColors,
    pub settings: AppColors,
    /// «Диски»: its face in the dock and «Программы».
    pub disks: AppColors,
}

/// The round icon of a drive in «Диски» (`color.drive`), by what it is.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DriveColors {
    pub nvme: [Color; 2],
    pub hdd: [Color; 2],
    pub ssd: [Color; 2],
    /// USB sticks and disks, memory cards.
    pub usb: [Color; 2],
}

/// What a filesystem's part of a disk bar is filled with in «Диски»
/// (`color.fs`): a gradient, light end first.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FsColors {
    pub ext4: [Color; 2],
    pub vfat: [Color; 2],
    pub lvm: [Color; 2],
    pub apfs: [Color; 2],
    pub ntfs: [Color; 2],
    pub exfat: [Color; 2],
    pub luks: [Color; 2],
}

impl FsColors {
    /// The colours of a filesystem as udisks names it (`ext4`, `vfat`,
    /// `crypto_LUKS`, `LVM2_member`…); other ext*, xfs and btrfs read as
    /// Linux's ext4; `None` for what has no colour of its own.
    pub fn of(&self, kind: &str) -> Option<[Color; 2]> {
        Some(match kind.to_ascii_lowercase().as_str() {
            "ext2" | "ext3" | "ext4" | "xfs" | "btrfs" | "f2fs" | "nilfs2" => self.ext4,
            "vfat" | "fat" | "fat16" | "fat32" | "msdos" => self.vfat,
            "lvm" | "lvm2_member" => self.lvm,
            "apfs" | "hfs" | "hfsplus" => self.apfs,
            "ntfs" => self.ntfs,
            "exfat" => self.exfat,
            "luks" | "crypto_luks" => self.luks,
            _ => return None,
        })
    }
}

/// How a wallpaper is drawn: each style is a picture of its own, painted
/// from the wallpaper's colors (`nova-render`'s painter has one baker per
/// style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[serde(rename_all = "lowercase")]
pub enum WallStyle {
    /// «Атлас»: satin in long folds that drift while the desktop is open.
    #[default]
    Satin,
    /// Glass hills: overlapping translucent peaks with a lit rim, still.
    Hills,
}

impl WallStyle {
    /// Whether the picture moves (the satin's folds drift): a still one
    /// never asks the ambient tick for a step.
    pub fn drifts(self) -> bool {
        self == Self::Satin
    }
}

/// Wallpaper the user can choose in Settings → Внешний вид: a picture of
/// its [`WallStyle`], in its own colors in each mode.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Wallpaper {
    /// What `settings.json` keeps (`dawn`, `aurora`…).
    pub id: String,
    /// Shown under its preview (`Рассвет`).
    pub name: String,
    pub style: WallStyle,
    /// In the order the wave shader takes them: the fields top left,
    /// bottom right and top right, then the waves' own colors down the
    /// screen (each of the five waves is filled with one of them).
    pub light: Vec<Color>,
    pub dark: Vec<Color>,
}

impl Wallpaper {
    pub fn colors(&self, mode: Mode) -> &[Color] {
        match mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        }
    }
}

/// Colored glow under gradient buttons, a CSS `box-shadow: 0 y blur
/// spread` in the button's bottom color at [`Glow::alpha`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Glow {
    pub alpha: f32,
    /// Small pills of the top bar.
    pub pill: (f32, f32, f32),
    /// Switches and buttons.
    pub button: (f32, f32, f32),
    /// Option icons and the dock's Nova.
    pub icon: (f32, f32, f32),
    pub avatar: (f32, f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Radius {
    pub outer: f32,
    pub inner: f32,
    pub row: f32,
    pub control: f32,
}

/// One of the accents Settings offers: a gradient, light top to deep base.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AccentOption {
    /// What `settings.json` keeps.
    pub id: String,
    pub name: String,
    pub gradient: [Color; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Glass {
    pub window_blur: f32,
    pub saturate: f32,
    pub noise: f32,
    pub rim_width: f32,
    /// «Прозрачность» of Settings → Внешний вид, 0 (matte) to 100 %.
    pub transparency: f32,
    /// «Размытие»: the backdrop blur of glass, 0 to `blur_max` px.
    pub blur: f32,
    pub blur_max: f32,
    /// The transparency the palettes are designed at.
    pub designed: f32,
}

impl Glass {
    /// How dense glass is against its design: the kit's `--ga` now over
    /// `--ga` at [`Glass::designed`]. 1 as designed, more toward matte.
    pub fn density(&self) -> f32 {
        glass_alpha(self.transparency) / glass_alpha(self.designed)
    }

    /// How far frosted glass blurs what is under it, logical px: as
    /// «Размытие» says, and at nought still enough that sharp text under
    /// a bar or a menu does not read through.
    pub fn frost(&self) -> f32 {
        self.blur.max(FROST_MIN)
    }
}

/// The least blur of frosted glass, logical px.
const FROST_MIN: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TypeScale {
    pub display: (f32, f32),
    pub title: (f32, f32),
    pub body: (f32, f32),
    pub caption: (f32, f32),
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Fonts {
    pub ui: String,
    pub mono: String,
    pub scale: TypeScale,
}

/// Geometry of the shell chrome in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShellMetrics {
    pub top_bar_height: f32,
    pub top_bar_inset: f32,
    pub dock_height: f32,
    pub dock_bottom: f32,
    pub work_area_top: f32,
    pub work_area_bottom: f32,
    pub tiling_gap: f32,
    pub screen_inset: f32,
    pub workspaces: usize,
    /// Close and maximize buttons of title bars.
    pub window_control: f32,
    /// The power button at the right end of the top bar.
    pub power_button: f32,
    pub dock_icon: f32,
    pub dock_gap: f32,
    pub dock_pad: f32,
    pub dock_radius: f32,
    /// Invisible band around a window frame that starts a resize.
    pub resize_band: f32,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Theme {
    pub light: Palette,
    pub dark: Palette,
    /// Every wallpaper there is, the default first; never empty.
    pub wallpapers: Vec<Wallpaper>,
    /// The chosen one's place in [`Self::wallpapers`] ([`Self::choose_wallpaper`]).
    pub wallpaper: usize,
    /// What the lock and login screens show, whatever the desktop's:
    /// the tokens' `lockWallpaper`, else the chosen one.
    pub lock_wallpaper: Option<usize>,
    pub accent: Accent,
    /// The accents Settings offers; the first is the default.
    pub accents: Vec<AccentOption>,
    pub chrome: ChromeColors,
    pub terminal: TerminalColors,
    pub apps: Apps,
    pub fs: FsColors,
    pub drive: DriveColors,
    pub glow: Glow,
    pub radius: Radius,
    pub glass: Glass,
    pub fonts: Fonts,
    pub shell: ShellMetrics,
}

impl Theme {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ThemeError> {
        Self::from_json(&std::fs::read_to_string(path)?)
    }

    pub fn from_json(json: &str) -> Result<Self, ThemeError> {
        let raw: raw::Tokens = serde_json::from_str(json)?;
        raw.theme()
    }

    pub fn palette(&self, mode: Mode) -> &Palette {
        match mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        }
    }

    /// Where the wallpaper `id` is in [`Self::wallpapers`]; the default's
    /// place (0) for an id the tokens do not know.
    pub fn wallpaper_index(&self, id: &str) -> usize {
        self.wallpapers.iter().position(|w| w.id == id).unwrap_or(0)
    }

    /// Both palettes take the colors of the wallpaper `id` (the default's
    /// for an unknown id); returns its place in [`Self::wallpapers`].
    pub fn choose_wallpaper(&mut self, id: &str) -> usize {
        let i = self.wallpaper_index(id);
        if let Some(w) = self.wallpapers.get(i) {
            self.light.wallpaper = w.light.clone();
            self.dark.wallpaper = w.dark.clone();
        }
        self.wallpaper = i;
        i
    }

    /// The wallpaper the desktop shows.
    pub fn chosen_wallpaper(&self) -> &Wallpaper {
        &self.wallpapers[self.wallpaper.min(self.wallpapers.len() - 1)]
    }

    /// The wallpaper of the lock and login screens.
    pub fn lock_screen_wallpaper(&self) -> &Wallpaper {
        self.lock_wallpaper.and_then(|i| self.wallpapers.get(i)).unwrap_or_else(|| self.chosen_wallpaper())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENS: &str = include_str!("../../../design/tokens.json");

    #[test]
    fn loads_project_tokens() {
        let t = Theme::from_json(TOKENS).expect("design/tokens.json must parse");
        assert_eq!(t.radius.outer, 26.0);
        assert_eq!(t.radius.inner, 16.0);
        assert_eq!(t.fonts.ui, "Inter");
        assert_eq!(t.fonts.scale.body, (15.0, 22.0));
        assert_eq!(t.shell.workspaces, 3);
        assert_eq!(t.light.wallpaper.len(), 5);
        assert!(t.dark.window.a > 0.5);
        assert_eq!(t.accent.chosen, [Color::hex(0x7F97F8), Color::hex(0x4B5DDF)], "Индиго until the user picks");
        assert_eq!(t.accents.len(), 6);
        assert_eq!((t.glass.transparency, t.glass.blur, t.glass.blur_max), (60.0, 36.0, 60.0));
        assert_eq!(t.glass.density(), 1.0);
        assert_eq!(t.terminal.frame_blur, Color::rgba(0.07, 0.08, 0.14, 0.82), "exact floats survive the tokens");
        assert_eq!(t.chrome.glass_strong, Color::rgba(0.141, 0.149, 0.243, 0.85));
        assert_eq!(t.apps.browser.fg, t.accent.nova);
        assert_eq!(t.glow.button, (6.0, 14.0, -6.0));
        assert_eq!((t.shell.dock_icon, t.shell.top_bar_height, t.shell.window_control), (48.0, 34.0, 28.0));
        assert_ne!(t.light.terminal_frame, t.dark.terminal_frame);
    }

    /// Motion's numbers live in `nova-anim`'s roles (`docs/MOTION.md`), not
    /// in the tokens; tokens that still carry the old springs read as before.
    #[test]
    fn tokens_with_the_old_springs_still_load() {
        let mut v: serde_json::Value = serde_json::from_str(TOKENS).unwrap();
        v["motion"] = serde_json::json!({ "standard": { "response": 0.35, "damping": 0.86 }, "gentle": { "response": 0.6, "damping": 0.9 } });
        let t = Theme::from_json(&v.to_string()).expect("old tokens must parse");
        assert_eq!(t, Theme::from_json(TOKENS).unwrap());
    }

    /// The shell drew these as literals before they became tokens; the
    /// screen must not change by the move.
    /// The terminal pane and foot windows show programs the same colours.
    #[test]
    fn terminal_colours_are_foots() {
        let t = Theme::from_json(TOKENS).unwrap().terminal;
        let foot = include_str!("../../../session/foot.ini");
        let key = |k: &str| foot.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(|v| Color::hex(u32::from_str_radix(v.trim(), 16).unwrap())).unwrap_or_else(|| panic!("{k} in foot.ini"));
        for i in 0..8 {
            assert_eq!(t.ansi[i], key(&format!("regular{i}")), "regular{i}");
            assert_eq!(t.ansi[8 + i], key(&format!("bright{i}")), "bright{i}");
        }
        assert_eq!(t.text, key("foreground"));
        let old = TOKENS.replace("\"screen\"", "\"x-screen\"").replace("\"ansi\"", "\"x-ansi\"");
        assert_eq!(Theme::from_json(&old).unwrap().terminal.ansi, t.ansi, "older tokens get foot's");
    }

    #[test]
    fn chrome_tokens_keep_the_former_literals() {
        let t = Theme::from_json(TOKENS).unwrap();
        let h = Color::hex;
        let w = |a: f32| Color::WHITE.with_alpha(a);
        let a = &t.accent;
        assert_eq!(a.focus_on, [h(0xA890F2), h(0x7255D8)]);
        assert_eq!(a.danger_soft, [h(0xF07A8C), h(0xE5566B)]);
        assert_eq!((a.sky, a.slate, a.peach), ([h(0x86CDF5), h(0x3B95D6)], [h(0xB9BED3), h(0x7D839F)], [h(0xF2B8A0), h(0xD9805F)]));
        assert_eq!((a.mint, a.rose), ([h(0x7FDDB3), h(0x2FA57C)], [h(0xF4A3C4), h(0xD6588E)]));
        assert_eq!((a.error, a.on_accent), (h(0xED6C83), Color::WHITE));
        let k = &t.chrome;
        assert_eq!((k.button_rim, k.dock_icon_rim, k.preview_glaze, k.knob, k.knob_shadow), (w(0.45), w(0.5), w(0.6), Color::WHITE, Color::rgba(0.0, 0.0, 0.0, 0.25)));
        let term = &t.terminal;
        assert_eq!((term.rim, term.rim_low, term.control), (w(0.28), w(0.02), w(0.06)));
        assert_eq!((term.title, term.title_secondary, term.prompt, term.app_dot), (h(0xECEEFA), h(0xA3A8C3), h(0x8EA2FF), h(0x1E2036)));
        assert_eq!((t.light.terminal_frame, t.dark.terminal_frame), ([h(0x383A55), h(0x3F3F57)], [h(0x22243F), h(0x272743)]));
        assert_eq!((t.light.sheen, t.dark.sheen), (w(0.42), w(0.07)));
        assert_eq!((t.light.scrim, t.dark.scrim), (Color::rgba(0.04, 0.05, 0.12, 0.22), Color::rgba(0.04, 0.05, 0.12, 0.45)));
        assert_eq!((t.light.hover.a, t.dark.hover.a), (0.10, 0.18));
        let apps = &t.apps;
        for (app, fill, fg) in [
            (&apps.files, (0xA9D2F5, 0x7FA8EE), 0xFFFFFF),
            (&apps.browser, (0xFFFFFF, 0xF1F3FF), 0x5B5BF0),
            (&apps.terminal, (0x2A2D48, 0x1A1C30), 0x8EA2FF),
            (&apps.claude, (0xDDA181, 0xC57858), 0xFFFFFF),
            (&apps.editor, (0xCDB8F5, 0x9B87F0), 0xFFFFFF),
            (&apps.monitor, (0xBFE9D8, 0x84D1B5), 0x155E4B),
            (&apps.settings, (0xFFFFFF, 0xF1F3FF), 0x6B7088),
            (&apps.disks, (0x9EE3E6, 0x3FA9B8), 0xFFFFFF),
        ] {
            assert_eq!(*app, AppColors { fill: [h(fill.0), h(fill.1)], fg: h(fg) });
        }
        let g = t.glow;
        assert_eq!((g.alpha, g.pill, g.icon, g.avatar), (0.6, (4.0, 10.0, -4.0), (8.0, 18.0, -6.0), (8.0, 18.0, -8.0)));
        let s = t.shell;
        assert_eq!((s.power_button, s.dock_gap, s.dock_pad, s.dock_radius, s.resize_band), (24.0, 8.0, 12.0, 30.0, 6.0));
    }

    /// `nova-paint` held these as constants before they became tokens;
    /// buttons, segments, keycaps and toggles must not change by the move.
    #[test]
    fn glass_tokens_keep_the_former_constants() {
        let t = Theme::from_json(TOKENS).unwrap();
        let look = |g: &LiquidGlass| (g.body, g.rim, g.bloom, g.glow, g.glow_accent, g.shadow, g.ring, g.in_groove);
        assert_eq!(look(&t.light.liquid), (0.14, 0.9, 0.5, 0.4, 0.16, 0.08, 0.09, 0.72));
        assert_eq!(look(&t.dark.liquid), (0.063, 0.56, 0.35, 0.2, 0.08, 0.19, 0.32, 0.12));
        for g in [&t.light.liquid, &t.dark.liquid] {
            assert_eq!((g.accent_body, g.accent_rim, g.over_content, g.disabled), (0.88, 0.7, 1.8, 0.45));
            assert_eq!(g.hover, Hover { body: 0.04, rim: 0.15, spot: (0.10, 0.03) });
            assert_eq!(g.press, PressLight { spot: (0.42, 0.12), rim: 0.3, bloom: 0.4, glow: 0.5, grow: 0.035, drop: 0.04, blur: 0.15, shadow: 0.3 });
            assert_eq!(g.lens, Lens { bend: 5.0, blur: 2.5, saturate: 1.8 });
        }
        let look = |g: &ThinGlass| (g.body, g.light, g.shade, g.rim, g.edge, g.ring, g.hair, g.contact, g.soft);
        assert_eq!(look(&t.light.thin), (0.42, 1.0, 1.0, 0.92, 0.40, 0.45, 0.10, 0.12, 0.14));
        assert_eq!(look(&t.dark.thin), (0.08, 0.6, 1.8, 0.42, 0.14, 0.12, 0.42, 0.32, 0.38));
        assert_eq!(t.light.thin.groove, GrooveGlass { fill: 0.085, top: 0.16, lip: 0.65, out: 0.6 });
        assert_eq!(t.dark.thin.groove, GrooveGlass { fill: 0.30, top: 0.45, lip: 0.10, out: 0.07 });
        assert_eq!((t.light.thin.bead, t.dark.thin.bead), (None, Some(Color::rgba(238.0 / 255.0, 240.0 / 255.0, 250.0 / 255.0, 1.0))));
        for g in [&t.light.thin, &t.dark.thin] {
            assert_eq!((g.groove_depth, g.bead_depth, g.key_depth()), (1.0, 1.5, 1.5 * 0.65));
        }
        // And they are the materials as designed, which older tokens get.
        assert_eq!((t.light.liquid, t.dark.liquid), (LiquidGlass::LIGHT, LiquidGlass::DARK));
        assert_eq!((t.light.thin, t.dark.thin), (ThinGlass::LIGHT, ThinGlass::DARK));
        let mut old: serde_json::Value = serde_json::from_str(TOKENS).unwrap();
        let glass = old["glass"].as_object_mut().unwrap();
        glass.remove("liquid");
        glass.remove("thinPlate");
        let older = Theme::from_json(&old.to_string()).unwrap();
        assert_eq!((older.light.liquid, older.dark.thin), (t.light.liquid, t.dark.thin));
    }

    #[test]
    fn filesystems_have_their_colours_for_the_disk_bars() {
        let t = Theme::from_json(TOKENS).unwrap();
        let h = Color::hex;
        assert_eq!(t.fs.of("ext4"), Some([h(0x7F97F8), h(0x4B5DDF)]));
        assert_eq!(t.fs.of("xfs"), t.fs.of("ext4"), "Linux filesystems read alike");
        assert_eq!(t.fs.of("crypto_LUKS"), Some([h(0xF28CB4), h(0xE3578E)]));
        assert_eq!(t.fs.of("vfat"), Some([h(0xF9AE78), h(0xF27F3D)]));
        assert_eq!(t.fs.of("squashfs"), None);
        // Tokens from before «Диски» still load, with its colours.
        let mut old: serde_json::Value = serde_json::from_str(TOKENS).unwrap();
        let color = old["color"].as_object_mut().unwrap();
        color.remove("fs");
        color["app"].as_object_mut().unwrap().remove("disks");
        color.remove("drive");
        let older = Theme::from_json(&old.to_string()).unwrap();
        assert_eq!((older.fs, older.apps.disks, older.drive), (t.fs, t.apps.disks, t.drive));
    }

    #[test]
    fn five_wallpapers_with_both_modes_and_the_former_one_first() {
        let t = Theme::from_json(TOKENS).unwrap();
        let ids: Vec<&str> = t.wallpapers.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["dawn", "aurora", "dusk", "night", "hills"]);
        let names: Vec<&str> = t.wallpapers.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Рассвет", "Аврора", "Сумерки", "Ночь", "Холмы"]);
        let styles: Vec<WallStyle> = t.wallpapers.iter().map(|w| w.style).collect();
        assert_eq!(styles, [WallStyle::Satin, WallStyle::Satin, WallStyle::Satin, WallStyle::Satin, WallStyle::Hills]);
        for w in &t.wallpapers {
            assert_eq!((w.light.len(), w.dark.len()), (5, 5), "{}: a color per wave", w.id);
            assert_ne!(w.light, w.dark, "{}", w.id);
        }
        // Рассвет is the former «Туманность»: the screen does not change.
        let h = Color::hex;
        assert_eq!(t.light.wallpaper, [h(0xA7BCF8), h(0xD7B3F5), h(0xF8C2AE), h(0xA6DAF6), h(0xE7C3F4)]);
        assert_eq!(t.wallpapers[0].light, t.light.wallpaper);
        assert_eq!(t.wallpapers[0].dark, t.dark.wallpaper);
        // The kit's fields sit where the shader puts them: Аврора's top
        // left is its mint, top right its blue, bottom right its lilac.
        assert_eq!(t.wallpapers[1].light[..4], [h(0x86D7C8), h(0xCDBDF3), h(0x93AEF2), h(0xBDE9DC)]);
    }

    #[test]
    fn choosing_a_wallpaper_recolors_both_palettes() {
        let mut t = Theme::from_json(TOKENS).unwrap();
        assert_eq!(t.chosen_wallpaper().id, "dawn");
        assert_eq!(t.choose_wallpaper("dusk"), 2);
        assert_eq!(t.chosen_wallpaper().id, "dusk");
        assert_eq!(t.light.wallpaper, t.wallpapers[2].light);
        assert_eq!(t.dark.wallpaper, t.wallpapers[2].dark);
        assert_eq!(t.wallpaper_index("night"), 3);
        // A wallpaper the tokens do not have (any more): the default.
        assert_eq!(t.choose_wallpaper("nebula"), 0);
        assert_eq!(t.light.wallpaper, t.wallpapers[0].light);
    }

    /// The lock and login screens show the hills whatever the desktop's
    /// wallpaper; tokens without `lockWallpaper` show the chosen one there.
    #[test]
    fn the_lock_screen_has_its_own_wallpaper() {
        let mut t = Theme::from_json(TOKENS).unwrap();
        assert_eq!(t.lock_screen_wallpaper().id, "hills");
        t.choose_wallpaper("aurora");
        assert_eq!(t.lock_screen_wallpaper().id, "hills");
        assert!(!t.lock_screen_wallpaper().style.drifts() && t.chosen_wallpaper().style.drifts());
        let mut v: serde_json::Value = serde_json::from_str(TOKENS).unwrap();
        v["color"].as_object_mut().unwrap().remove("lockWallpaper");
        let mut older = Theme::from_json(&v.to_string()).unwrap();
        older.choose_wallpaper("dusk");
        assert_eq!(older.lock_screen_wallpaper().id, "dusk");
        // An id the tokens do not have: the chosen one too.
        v["color"]["lockWallpaper"] = "nebula".into();
        assert_eq!(Theme::from_json(&v.to_string()).unwrap().lock_screen_wallpaper().id, "dawn");
    }

    /// Tokens from before `color.wallpapers` still load: one wallpaper,
    /// the palettes' own.
    #[test]
    fn older_tokens_have_their_one_wallpaper() {
        let mut v: serde_json::Value = serde_json::from_str(TOKENS).unwrap();
        v["color"].as_object_mut().unwrap().remove("wallpapers");
        let t = Theme::from_json(&v.to_string()).unwrap();
        assert_eq!(t.wallpapers.len(), 1);
        assert_eq!((t.wallpapers[0].id.as_str(), &t.wallpapers[0].light), ("dawn", &t.light.wallpaper));
        // And a wallpaper without a name shows its id.
        let mut v: serde_json::Value = serde_json::from_str(TOKENS).unwrap();
        v["color"]["wallpapers"][1].as_object_mut().unwrap().remove("name");
        assert_eq!(Theme::from_json(&v.to_string()).unwrap().wallpapers[1].name, "aurora");
    }

    #[test]
    fn palettes_differ_by_mode() {
        let t = Theme::from_json(TOKENS).unwrap();
        assert_ne!(t.palette(Mode::Light).text, t.palette(Mode::Dark).text);
    }

    #[test]
    fn reports_bad_color_field() {
        let broken = TOKENS.replacen("\"nova\": \"#5B5BF0\"", "\"nova\": \"blue-ish\"", 1);
        match Theme::from_json(&broken) {
            Err(ThemeError::Color { field, .. }) => assert_eq!(field, "nova"),
            other => panic!("expected color error, got {other:?}"),
        }
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Serde mirror of `tokens.json`; kept private so the public types stay
//! stable.

use super::*;
use std::collections::HashMap;

#[derive(Deserialize)]
pub struct Tokens {
    color: Colors,
    glass: GlassRaw,
    font: FontRaw,
    space: Space,
    radius: HashMap<String, f32>,
    shell: ShellRaw,
    glow: GlowRaw,
}

#[derive(Deserialize)]
struct Colors {
    accent: AccentRaw,
    accents: Vec<AccentOptionRaw>,
    light: PaletteRaw,
    dark: PaletteRaw,
    /// Tokens older than it have one wallpaper, the palettes' `wallpaper`.
    #[serde(default)]
    wallpapers: Vec<WallpaperRaw>,
    /// The id of what the lock and login screens show.
    #[serde(default, rename = "lockWallpaper")]
    lock_wallpaper: Option<String>,
    chrome: ChromeRaw,
    terminal: TerminalRaw,
    app: AppsRaw,
    #[serde(default)]
    fs: FsRaw,
    #[serde(default)]
    drive: DriveRaw,
}

#[derive(Deserialize)]
struct DriveRaw {
    nvme: [String; 2],
    hdd: [String; 2],
    ssd: [String; 2],
    usb: [String; 2],
}

impl Default for DriveRaw {
    /// What tokens older than «Диски» get: the ones it shipped with.
    fn default() -> Self {
        let p = |a: &str, b: &str| [a.to_string(), b.to_string()];
        DriveRaw { nvme: p("#A68AF7", "#7A4AE6"), hdd: p("#8C93A6", "#5B6272"), ssd: p("#8FE0C4", "#33B386"), usb: p("#F9AE78", "#F27F3D") }
    }
}

#[derive(Deserialize)]
struct WallpaperRaw {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    style: WallStyle,
    light: Vec<String>,
    dark: Vec<String>,
}

impl WallpaperRaw {
    fn wallpaper(&self) -> Result<Wallpaper, ThemeError> {
        let colors = |v: &[String]| v.iter().map(|v| c("wallpapers", v)).collect::<Result<Vec<_>, _>>();
        Ok(Wallpaper {
            id: self.id.clone(),
            name: self.name.clone().unwrap_or_else(|| self.id.clone()),
            style: self.style,
            light: colors(&self.light)?,
            dark: colors(&self.dark)?,
        })
    }
}

#[derive(Deserialize)]
struct AccentOptionRaw {
    id: String,
    name: String,
    top: String,
    base: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChromeRaw {
    glass_strong: String,
    button_rim: String,
    dock_icon_rim: String,
    preview_glaze: String,
    knob: String,
    knob_shadow: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalRaw {
    /// The text on a terminal's screen (foot's `foreground`).
    #[serde(default = "terminal_text")]
    text: String,
    /// A terminal drawn inside an app: its screen, light and dark theme.
    #[serde(default = "terminal_screen")]
    screen: [String; 2],
    /// The 16 colours programs name (foot's `regular0…7`, `bright0…7`).
    #[serde(default = "terminal_ansi")]
    ansi: [String; 16],
    frame_blur: String,
    rim: String,
    rim_low: String,
    title: String,
    title_secondary: String,
    control: String,
    prompt: String,
    app_dot: String,
}

/// What tokens older than the terminal pane get: foot's own colours
/// (`session/foot.ini`).
fn terminal_text() -> String {
    "#D8DCF0".into()
}

fn terminal_screen() -> [String; 2] {
    ["#1A1C30".into(), "#12131F".into()]
}

fn terminal_ansi() -> [String; 16] {
    ["#262A44", "#E5566B", "#6FDCAA", "#F2C46D", "#8EA2FF", "#B79CFF", "#7FD3E6", "#D8DCF0", "#5D6178", "#F08A98", "#95E8C2", "#F7D796", "#B0BFFF", "#CDB8FF", "#A6E3F0", "#FFFFFF"].map(String::from)
}

#[derive(Deserialize)]
struct AppRaw {
    fill: [String; 2],
    fg: String,
}

#[derive(Deserialize)]
struct AppsRaw {
    files: AppRaw,
    browser: AppRaw,
    terminal: AppRaw,
    claude: AppRaw,
    editor: AppRaw,
    monitor: AppRaw,
    settings: AppRaw,
    /// Tokens older than «Диски» have none: its teal then.
    #[serde(default)]
    disks: Option<AppRaw>,
}

#[derive(Deserialize)]
struct FsRaw {
    ext4: [String; 2],
    vfat: [String; 2],
    lvm: [String; 2],
    apfs: [String; 2],
    ntfs: [String; 2],
    exfat: [String; 2],
    luks: [String; 2],
}

impl Default for FsRaw {
    /// What tokens older than «Диски» get: the ones it shipped with.
    fn default() -> Self {
        let p = |a: &str, b: &str| [a.to_string(), b.to_string()];
        FsRaw {
            ext4: p("#7F97F8", "#4B5DDF"),
            vfat: p("#F9AE78", "#F27F3D"),
            lvm: p("#A68AF7", "#7A4AE6"),
            apfs: p("#8C93A6", "#5B6272"),
            ntfs: p("#8EC3F5", "#2E86D6"),
            exfat: p("#3FD0A4", "#02A37D"),
            luks: p("#F28CB4", "#E3578E"),
        }
    }
}

impl FsRaw {
    fn colors(&self) -> Result<FsColors, ThemeError> {
        Ok(FsColors {
            ext4: g("fs.ext4", &self.ext4)?,
            vfat: g("fs.vfat", &self.vfat)?,
            lvm: g("fs.lvm", &self.lvm)?,
            apfs: g("fs.apfs", &self.apfs)?,
            ntfs: g("fs.ntfs", &self.ntfs)?,
            exfat: g("fs.exfat", &self.exfat)?,
            luks: g("fs.luks", &self.luks)?,
        })
    }
}

#[derive(Deserialize)]
struct GlowRaw {
    alpha: f32,
    pill: (f32, f32, f32),
    button: (f32, f32, f32),
    icon: (f32, f32, f32),
    avatar: (f32, f32, f32),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccentRaw {
    nova: String,
    agent_from: String,
    agent_to: String,
    success: String,
    warning: String,
    danger: String,
    focus_on: [String; 2],
    danger_soft: [String; 2],
    sky: [String; 2],
    slate: [String; 2],
    peach: [String; 2],
    mint: [String; 2],
    rose: [String; 2],
    night: [String; 2],
    error: String,
    on_accent: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PaletteRaw {
    text: String,
    text_secondary: String,
    text_tertiary: String,
    window: String,
    window_dim: String,
    tile_top: String,
    tile_bottom: String,
    edge: String,
    hair: String,
    shadow: String,
    shadow_soft: String,
    edge_in: String,
    hair_soft: String,
    rim: String,
    rim_low: String,
    line: String,
    track: String,
    tile_strong_top: String,
    tile_strong_bottom: String,
    ring_gap: String,
    solid_window: String,
    wallpaper_base: String,
    wallpaper: Vec<String>,
    terminal_frame: [String; 2],
    charge: [String; 2],
    sheet: String,
    warm: String,
    sheen: String,
    scrim: String,
    hover: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GlassRaw {
    window: GlassWindow,
    rim: Rim,
    user: GlassUser,
    /// Tokens older than them have the kit's materials.
    #[serde(default)]
    liquid: material::LiquidRaw,
    #[serde(default)]
    thin_plate: material::ThinRaw,
}

/// What Settings' glass sliders start at, and how far blur goes.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GlassUser {
    transparency: f32,
    blur: f32,
    blur_max: f32,
}

#[derive(Deserialize)]
struct GlassWindow {
    blur: f32,
    saturate: f32,
    noise: f32,
}

#[derive(Deserialize)]
struct Rim {
    width: f32,
}

#[derive(Deserialize)]
struct FontRaw {
    ui: String,
    mono: String,
    scale: HashMap<String, (f32, f32)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Space {
    tiling_gap: f32,
    screen_inset: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShellRaw {
    top_bar_height: f32,
    top_bar_inset: f32,
    dock_height: f32,
    dock_bottom: f32,
    work_area_top: f32,
    work_area_bottom: f32,
    workspaces: usize,
    window_control: f32,
    power_button: f32,
    dock_icon: f32,
    dock_gap: f32,
    dock_pad: f32,
    dock_radius: f32,
    resize_band: f32,
}

fn c(field: &'static str, v: &str) -> Result<Color, ThemeError> {
    v.parse().map_err(|source| ThemeError::Color { field, value: v.to_owned(), source })
}

/// A two-stop gradient, top to bottom.
fn g(field: &'static str, v: &[String; 2]) -> Result<[Color; 2], ThemeError> {
    Ok([c(field, &v[0])?, c(field, &v[1])?])
}

impl AppRaw {
    fn colors(&self, field: &'static str) -> Result<AppColors, ThemeError> {
        Ok(AppColors { fill: g(field, &self.fill)?, fg: c(field, &self.fg)? })
    }
}

impl PaletteRaw {
    fn to_palette(&self, liquid: LiquidGlass, thin: ThinGlass) -> Result<Palette, ThemeError> {
        Ok(Palette {
            text: c("text", &self.text)?,
            text_secondary: c("textSecondary", &self.text_secondary)?,
            text_tertiary: c("textTertiary", &self.text_tertiary)?,
            window: c("window", &self.window)?,
            window_dim: c("windowDim", &self.window_dim)?,
            tile_top: c("tileTop", &self.tile_top)?,
            tile_bottom: c("tileBottom", &self.tile_bottom)?,
            edge: c("edge", &self.edge)?,
            hair: c("hair", &self.hair)?,
            shadow: c("shadow", &self.shadow)?,
            shadow_soft: c("shadowSoft", &self.shadow_soft)?,
            edge_in: c("edgeIn", &self.edge_in)?,
            hair_soft: c("hairSoft", &self.hair_soft)?,
            rim: c("rim", &self.rim)?,
            rim_low: c("rimLow", &self.rim_low)?,
            line: c("line", &self.line)?,
            track: c("track", &self.track)?,
            tile_strong_top: c("tileStrongTop", &self.tile_strong_top)?,
            tile_strong_bottom: c("tileStrongBottom", &self.tile_strong_bottom)?,
            ring_gap: c("ringGap", &self.ring_gap)?,
            solid_window: c("solidWindow", &self.solid_window)?,
            wallpaper_base: c("wallpaperBase", &self.wallpaper_base)?,
            wallpaper: self
                .wallpaper
                .iter()
                .map(|v| c("wallpaper", v))
                .collect::<Result<_, _>>()?,
            terminal_frame: g("terminalFrame", &self.terminal_frame)?,
            charge: g("charge", &self.charge)?,
            sheet: c("sheet", &self.sheet)?,
            warm: c("warm", &self.warm)?,
            sheen: c("sheen", &self.sheen)?,
            scrim: c("scrim", &self.scrim)?,
            hover: c("hover", &self.hover)?,
            liquid,
            thin,
        })
    }
}

impl Tokens {
    pub fn theme(&self) -> Result<Theme, ThemeError> {
        let a = &self.color.accent;
        let accents = self
            .color
            .accents
            .iter()
            .map(|o| Ok(AccentOption { id: o.id.clone(), name: o.name.clone(), gradient: [c("accents.top", &o.top)?, c("accents.base", &o.base)?] }))
            .collect::<Result<Vec<_>, ThemeError>>()?;
        let scale = |k: &str, d: (f32, f32)| self.font.scale.get(k).copied().unwrap_or(d);
        let r = |k: &str, d: f32| self.radius.get(k).copied().unwrap_or(d);
        let (liquid, thin) = (&self.glass.liquid, &self.glass.thin_plate);
        let light = self.color.light.to_palette(liquid.glass(Mode::Light), thin.glass(Mode::Light)?)?;
        let dark = self.color.dark.to_palette(liquid.glass(Mode::Dark), thin.glass(Mode::Dark)?)?;
        let mut wallpapers = self.color.wallpapers.iter().map(WallpaperRaw::wallpaper).collect::<Result<Vec<_>, _>>()?;
        if wallpapers.is_empty() {
            wallpapers.push(Wallpaper { id: "dawn".into(), name: "Рассвет".into(), style: WallStyle::Satin, light: light.wallpaper.clone(), dark: dark.wallpaper.clone() });
        }
        let lock_wallpaper = self.color.lock_wallpaper.as_ref().and_then(|id| wallpapers.iter().position(|w| &w.id == id));
        let mut theme = Theme {
            light,
            dark,
            wallpapers,
            wallpaper: 0,
            lock_wallpaper,
            accent: Accent {
                nova: c("nova", &a.nova)?,
                agent_from: c("agentFrom", &a.agent_from)?,
                agent_to: c("agentTo", &a.agent_to)?,
                success: c("success", &a.success)?,
                warning: c("warning", &a.warning)?,
                danger: c("danger", &a.danger)?,
                chosen: accents.first().ok_or(ThemeError::NoAccents)?.gradient,
                focus_on: g("focusOn", &a.focus_on)?,
                danger_soft: g("dangerSoft", &a.danger_soft)?,
                sky: g("sky", &a.sky)?,
                slate: g("slate", &a.slate)?,
                peach: g("peach", &a.peach)?,
                mint: g("mint", &a.mint)?,
                rose: g("rose", &a.rose)?,
                night: g("night", &a.night)?,
                error: c("error", &a.error)?,
                on_accent: c("onAccent", &a.on_accent)?,
            },
            accents,
            chrome: {
                let k = &self.color.chrome;
                ChromeColors {
                    glass_strong: c("glassStrong", &k.glass_strong)?,
                    button_rim: c("buttonRim", &k.button_rim)?,
                    dock_icon_rim: c("dockIconRim", &k.dock_icon_rim)?,
                    preview_glaze: c("previewGlaze", &k.preview_glaze)?,
                    knob: c("knob", &k.knob)?,
                    knob_shadow: c("knobShadow", &k.knob_shadow)?,
                }
            },
            terminal: {
                let t = &self.color.terminal;
                TerminalColors {
                    frame_blur: c("frameBlur", &t.frame_blur)?,
                    rim: c("terminal.rim", &t.rim)?,
                    rim_low: c("terminal.rimLow", &t.rim_low)?,
                    title: c("terminal.title", &t.title)?,
                    title_secondary: c("terminal.titleSecondary", &t.title_secondary)?,
                    control: c("terminal.control", &t.control)?,
                    prompt: c("terminal.prompt", &t.prompt)?,
                    app_dot: c("terminal.appDot", &t.app_dot)?,
                    text: c("terminal.text", &t.text)?,
                    screen: [c("terminal.screen", &t.screen[0])?, c("terminal.screen", &t.screen[1])?],
                    ansi: {
                        let mut ansi = [Color::WHITE; 16];
                        for (out, v) in ansi.iter_mut().zip(&t.ansi) {
                            *out = c("terminal.ansi", v)?;
                        }
                        ansi
                    },
                }
            },
            apps: {
                let p = &self.color.app;
                Apps {
                    files: p.files.colors("app.files")?,
                    browser: p.browser.colors("app.browser")?,
                    terminal: p.terminal.colors("app.terminal")?,
                    claude: p.claude.colors("app.claude")?,
                    editor: p.editor.colors("app.editor")?,
                    monitor: p.monitor.colors("app.monitor")?,
                    settings: p.settings.colors("app.settings")?,
                    disks: match &p.disks {
                        Some(d) => d.colors("app.disks")?,
                        None => AppColors { fill: [Color::hex(0x9EE3E6), Color::hex(0x3FA9B8)], fg: Color::WHITE },
                    },
                }
            },
            fs: self.color.fs.colors()?,
            drive: DriveColors {
                nvme: g("drive.nvme", &self.color.drive.nvme)?,
                hdd: g("drive.hdd", &self.color.drive.hdd)?,
                ssd: g("drive.ssd", &self.color.drive.ssd)?,
                usb: g("drive.usb", &self.color.drive.usb)?,
            },
            glow: Glow { alpha: self.glow.alpha, pill: self.glow.pill, button: self.glow.button, icon: self.glow.icon, avatar: self.glow.avatar },
            radius: Radius {
                outer: r("outer", 26.0),
                inner: r("inner", 16.0),
                row: r("row", 12.0),
                control: r("control", 10.0),
            },
            glass: Glass {
                window_blur: self.glass.window.blur,
                saturate: self.glass.window.saturate,
                noise: self.glass.window.noise,
                rim_width: self.glass.rim.width,
                transparency: self.glass.user.transparency,
                blur: self.glass.user.blur,
                blur_max: self.glass.user.blur_max,
                designed: self.glass.user.transparency,
            },
            fonts: Fonts {
                scale: TypeScale {
                    display: scale("display", (40.0, 46.0)),
                    title: scale("title", (22.0, 28.0)),
                    body: scale("body", (15.0, 22.0)),
                    caption: scale("caption", (11.0, 14.0)),
                },
                ui: self.font.ui.clone(),
                mono: self.font.mono.clone(),
            },
            shell: ShellMetrics {
                top_bar_height: self.shell.top_bar_height,
                top_bar_inset: self.shell.top_bar_inset,
                dock_height: self.shell.dock_height,
                dock_bottom: self.shell.dock_bottom,
                work_area_top: self.shell.work_area_top,
                work_area_bottom: self.shell.work_area_bottom,
                tiling_gap: self.space.tiling_gap,
                screen_inset: self.space.screen_inset,
                workspaces: self.shell.workspaces.max(1),
                window_control: self.shell.window_control,
                power_button: self.shell.power_button,
                dock_icon: self.shell.dock_icon,
                dock_gap: self.shell.dock_gap,
                dock_pad: self.shell.dock_pad,
                dock_radius: self.shell.dock_radius,
                resize_band: self.shell.resize_band,
            },
        };
        // The list decides; the palettes' own field is for older readers.
        let first = theme.wallpapers[0].id.clone();
        theme.choose_wallpaper(&first);
        Ok(theme)
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The design tokens, the user's look and light or dark, as the compositor
//! has them.
//!
//! The compositor draws the window's frame in its theme; the window's body
//! must match it. The choices live in `$XDG_CONFIG_HOME/nova/settings.json`
//! ("theme": light, dark or system — dark from 20:00 to 7:00; "accent",
//! "glass" and "wallpaper", whose colours tint frosted glass), which Settings rewrites when the user changes them; the app
//! watches that file and the clock.

pub use nova_theme::Choice;
use nova_theme::{Appearance, Mode, Recolor, Theme};
use std::{
    os::fd::{FromRawFd, OwnedFd},
    path::{Path, PathBuf},
    time::Duration,
};

/// The tokens the compositor reads: installed, else the source tree's,
/// else the copy built into the app.
pub fn load_theme() -> Theme {
    let paths = [std::env::var_os("NOVA_TOKENS").map(PathBuf::from), Some("/usr/share/nova/tokens.json".into()), Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json").into())];
    for path in paths.into_iter().flatten() {
        match Theme::load(&path) {
            Ok(theme) => return theme,
            Err(err) if path.exists() => tracing::warn!(%err, path = %path.display(), "ignoring design tokens"),
            Err(_) => {}
        }
    }
    Theme::from_json(include_str!("../../../design/tokens.json")).expect("the built-in design tokens parse")
}

/// `$XDG_CONFIG_HOME/nova/settings.json` (default `~/.config/nova`), as the compositor has it.
pub fn settings_path() -> PathBuf {
    nova_paths::xdg::settings()
}

/// What an app draws with: the tokens in the user's look, light or dark,
/// as the settings file and the clock say.
pub struct Looks {
    /// The tokens as loaded; `theme` is them in the user's look.
    base: Theme,
    pub theme: Theme,
    choice: Choice,
    look: Appearance,
    wallpaper: String,
    pub mode: Mode,
    /// Things may move: the wallpaper's drift switch, the compositor's
    /// switch for motion too. Off, presses and accents jump.
    pub motion: bool,
    /// A new accent easing in, as the compositor's does.
    recolor: Recolor,
    /// The compositor's frames showed the GPU cannot carry the blur
    /// (`nova_frame_manager_v1.quality`, its `nova-comp/src/frame/quality.rs`).
    measured_plain: bool,
}

/// The first of `nova_frame_manager_v1.quality`'s levels without the blur.
const PLAIN_LEVEL: u32 = 2;

/// The settings file's wallpaper, by its id in the tokens; the
/// compositor's default when it names none.
fn wallpaper(settings: &str) -> String {
    serde_json::from_str::<serde_json::Value>(settings).ok().and_then(|v| Some(v.get("wallpaper")?.as_str()?.to_owned())).unwrap_or_else(|| "dawn".into())
}

/// The tokens in the user's look, over their wallpaper.
fn styled(base: &Theme, look: &Appearance, wallpaper: &str) -> Theme {
    let mut theme = base.styled(look);
    theme.choose_wallpaper(wallpaper);
    theme
}

/// The settings file's motion switch ("motion"); on unless it says false.
fn motion(settings: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(settings).ok().and_then(|v| v.get("motion")?.as_bool()).unwrap_or(true)
}

impl Looks {
    /// From the tokens and the settings file's text, at `hour`.
    pub fn new(base: Theme, settings: &str, hour: u32) -> Self {
        crate::keys::follow(settings);
        // Read once here, at startup, not in the first frame's draw.
        let _ = nova_render::gpu::weak_gpu();
        let (choice, look, wallpaper) = (Choice::parse(settings), Appearance::parse(settings), wallpaper(settings));
        let theme = styled(&base, &look, &wallpaper);
        let (recolor, mode, motion) = (Recolor::new(theme.accent.chosen), choice.mode(hour), motion(settings));
        Self { recolor, theme, mode, motion, base, choice, look, wallpaper, measured_plain: false }
    }

    /// Glass is drawn without its blur: a virtual machine's GPU or none, unless the
    /// person asked for the blur there ([`nova_render::gpu::plain_glass`]).
    /// So it is where the compositor's frames showed the GPU cannot carry
    /// it ([`Self::heard_quality`]), unless asked for.
    pub fn plain_glass(&self) -> bool {
        let asked = self.look.glass.blur_in_vm;
        nova_render::gpu::plain_glass(asked) || (self.measured_plain && asked != Some(true))
    }

    /// The compositor says how much of the look the GPU carries
    /// (`nova_frame_manager_v1.quality`): whether the glass changed. The
    /// app takes the compositor's word, not its own renderer's: under
    /// Remote Navision it draws on the CPU while the client's GPU draws
    /// the picture.
    pub fn heard_quality(&mut self, level: u32) -> bool {
        let before = self.plain_glass();
        self.measured_plain = level >= PLAIN_LEVEL;
        self.plain_glass() != before
    }

    /// The settings file has this text now: whether anything drawn changed.
    pub fn reread(&mut self, settings: &str, hour: u32) -> bool {
        self.choice = Choice::parse(settings);
        self.motion = motion(settings);
        // Shortcuts are named anew: «⌘K» or «Ctrl+K» ([`crate::keys`]).
        let renamed = crate::keys::follow(settings);
        let (look, wallpaper) = (Appearance::parse(settings), wallpaper(settings));
        let restyled = look != self.look || wallpaper != self.wallpaper;
        if restyled {
            self.theme = styled(&self.base, &look, &wallpaper);
            self.look = look;
            self.wallpaper = wallpaper;
            self.recolor.to(self.theme.accent.chosen, std::time::Instant::now(), self.motion);
            self.theme.accent.chosen = self.recolor.now();
        }
        self.at(hour) || restyled || renamed
    }

    /// A frame at `now`: a new accent moves on. Returns whether it still
    /// moves, and the next frame should come too.
    pub fn tick(&mut self, now: std::time::Instant) -> bool {
        let moving = self.recolor.tick(now);
        self.theme.accent.chosen = self.recolor.now();
        moving
    }

    /// The clock reads `hour`: whether light or dark changed.
    pub fn at(&mut self, hour: u32) -> bool {
        let mode = self.choice.mode(hour);
        std::mem::replace(&mut self.mode, mode) != mode
    }
}

/// The local hour now, and how long until the next one begins.
pub fn local_hour() -> (u32, Duration) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as libc::time_t).unwrap_or(0);
    // Safety: an all-zero `tm` is valid; both pointers point to live values
    // of the right types (left zeroed if the time cannot be converted).
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&now, &mut tm) };
    let into = (tm.tm_min * 60 + tm.tm_sec).clamp(0, 3599) as u64;
    (tm.tm_hour as u32, Duration::from_secs(3600 - into))
}

/// An inotify descriptor watching the settings file's folder (the
/// compositor replaces the file by renaming a new one over it). A folder
/// not there yet (a new user, before the first change in Settings) is
/// made first: the compositor writes into it later, and a watch never
/// set would leave the app in the look it started with for good.
/// None when the folder cannot be made or inotify is unavailable.
pub fn watch(settings: &Path) -> Option<OwnedFd> {
    use std::os::unix::ffi::OsStrExt;
    let dir = settings.parent()?;
    if let Err(err) = std::fs::create_dir_all(dir) {
        tracing::warn!(%err, dir = %dir.display(), "cannot make the settings folder: the look is not followed");
        return None;
    }
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // Safety: plain syscalls; the descriptor is owned from here on.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let fd = OwnedFd::from_raw_fd(fd);
        let mask = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE;
        (libc::inotify_add_watch(std::os::fd::AsRawFd::as_raw_fd(&fd), c.as_ptr(), mask) >= 0).then_some(fd)
    }
}

/// Read and drop whatever the watch has queued.
pub fn drain(fd: &OwnedFd) {
    let mut buf = [0u8; 4096];
    // Safety: reading into a buffer of the given size.
    while unsafe { libc::read(std::os::fd::AsRawFd::as_raw_fd(fd), buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_goes_plain_on_the_compositors_word_unless_the_blur_is_asked() {
        // On the build machine's GPU the glass blurs to start with.
        if nova_render::gpu::weak_gpu().is_some() {
            return;
        }
        let mut looks = Looks::new(load_theme(), r#"{"theme":"light"}"#, 12);
        assert!(!looks.plain_glass());
        assert!(!looks.heard_quality(1), "frugal: the glass still blurs");
        assert!(looks.heard_quality(2), "plain: the window redraws");
        assert!(looks.plain_glass());
        assert!(!looks.heard_quality(3), "still: plain already");
        assert!(looks.heard_quality(0), "whole again");
        looks.heard_quality(2);
        looks.reread(r#"{"theme":"light","glass":{"blur_in_vm":true}}"#, 12);
        assert!(!looks.plain_glass(), "the person asked for the blur");
    }

    #[test]
    fn the_accent_and_glass_follow_the_file() {
        let base = load_theme();
        let mut looks = Looks::new(base.clone(), r#"{"theme":"light"}"#, 12);
        assert_eq!((looks.theme.accent.chosen, looks.mode), (base.accents[0].gradient, Mode::Light));
        assert!(looks.motion, "things move unless told not to");
        assert!(looks.reread(r#"{"theme":"light","accent":"emerald","motion":false}"#, 12), "a new accent redraws");
        assert_eq!(looks.theme.accent.chosen, base.accents[4].gradient, "at once without motion");
        assert!(!looks.motion);
        assert!(!looks.reread(r#"{"theme":"light","accent":"emerald","motion":false,"dust":false}"#, 12), "other settings do not");
        let t0 = std::time::Instant::now();
        assert!(looks.reread(r#"{"theme":"light","accent":"rose"}"#, 12));
        assert!(looks.tick(t0 + std::time::Duration::from_millis(100)), "with motion it eases in");
        assert_ne!(looks.theme.accent.chosen, base.accents[2].gradient);
        assert!(!looks.tick(t0 + std::time::Duration::from_millis(400)));
        assert_eq!(looks.theme.accent.chosen, base.accents[2].gradient, "and arrives");
        assert!(looks.reread(r#"{"theme":"light","accent":"emerald","glass":{"transparency":0}}"#, 12));
        assert_eq!(looks.theme.light.window.a, 1.0);
        assert!(looks.reread(r#"{"theme":"dark","accent":"emerald","glass":{"transparency":0}}"#, 12), "and so does the theme");
        assert_eq!(looks.mode, Mode::Dark);
    }

    #[test]
    fn the_wallpaper_follows_the_file() {
        let base = load_theme();
        let mut looks = Looks::new(base.clone(), r#"{"theme":"light"}"#, 12);
        let dawn = base.wallpaper_index("dawn");
        assert_eq!(looks.theme.light.wallpaper, base.wallpapers[dawn].light, "the compositor's default");
        assert!(looks.reread(r#"{"theme":"light","wallpaper":"dusk"}"#, 12), "another wallpaper redraws");
        assert_eq!(looks.theme.light.wallpaper, base.wallpapers[base.wallpaper_index("dusk")].light);
        assert!(!looks.reread(r#"{"theme":"light","wallpaper":"dusk"}"#, 12));
    }

    #[test]
    fn the_next_hour_is_within_an_hour() {
        let (hour, until) = local_hour();
        assert!(hour < 24);
        assert!(until > Duration::ZERO && until <= Duration::from_secs(3600));
    }

    #[test]
    fn the_built_in_tokens_parse() {
        let t = load_theme();
        assert!(!t.fonts.ui.is_empty());
    }

    #[test]
    fn a_settings_folder_not_there_yet_is_still_watched() {
        let root = std::env::temp_dir().join(format!("nova-look-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let settings = root.join("config/nova/settings.json");
        let fd = watch(&settings).expect("a watch although the folder was missing");
        std::fs::write(&settings, r#"{"theme":"light"}"#).unwrap();
        let mut buf = [0u8; 4096];
        // Safety: reading into a buffer of the given size.
        let n = unsafe { libc::read(std::os::fd::AsRawFd::as_raw_fd(&fd), buf.as_mut_ptr().cast(), buf.len()) };
        let _ = std::fs::remove_dir_all(&root);
        assert!(n > 0, "the first settings file written is seen");
    }
}

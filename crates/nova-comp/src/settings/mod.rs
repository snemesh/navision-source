// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! User settings: what the Settings panel changes, persisted to
//! `$XDG_CONFIG_HOME/nova/settings.json` (default `~/.config/nova`).

mod apply;
mod fields;
mod known_layouts;
mod record;

pub use apply::{layout_names, layout_of_language};
pub use record::{index_of, RecordSettings};
use crate::{outputs::OutputSettings, dictation::trigger::TriggerKey};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Shortcut that switches keyboard layouts (an xkb group option).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutSwitch {
    AltShift,
    CtrlSpace,
    SuperSpace,
    /// Ctrl+Shift alone, on release: not an xkb option (that one fires on
    /// the press and breaks Ctrl+Shift+letter), but [`crate::keyboard::mod_switch`].
    CtrlShift,
}

impl LayoutSwitch {
    pub const ALL: [LayoutSwitch; 4] = [LayoutSwitch::AltShift, LayoutSwitch::CtrlShift, LayoutSwitch::CtrlSpace, LayoutSwitch::SuperSpace];

    pub fn xkb_option(self) -> &'static str {
        match self {
            LayoutSwitch::AltShift => "grp:alt_shift_toggle",
            LayoutSwitch::CtrlSpace => "grp:ctrl_space_toggle",
            LayoutSwitch::SuperSpace => "grp:win_space_toggle",
            LayoutSwitch::CtrlShift => "",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LayoutSwitch::AltShift => "Alt + Shift",
            LayoutSwitch::CtrlSpace => "Ctrl + Пробел",
            LayoutSwitch::SuperSpace => "Super + Пробел",
            LayoutSwitch::CtrlShift => "Ctrl + Shift",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    /// Light by day, dark from 20:00 to 7:00.
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    theme: ThemeChoice,
    /// The accent and the glass sliders (`accent`, `glass`), which the apps
    /// read from this file too.
    #[serde(flatten)]
    look: nova_theme::Appearance,
    /// The wallpaper, by its id in the design tokens (`color.wallpapers`);
    /// one they do not have shows the first of them.
    wallpaper: String,
    /// Reduce transparency.
    solid: bool,
    /// The wallpaper's satin folds drift slowly.
    motion: bool,
    /// The dock always there, hidden until the pointer comes to the bottom
    /// edge, or off; the top bar full or only the clock ([`crate::chrome::dock_bar`]).
    dock: crate::chrome::dock_bar::DockMode,
    bar: crate::chrome::dock_bar::BarMode,
    /// The dock's icons grow under the pointer, and how much.
    magnify: crate::chrome::dock_bar::Magnification,
    /// Twinkling star dust over the wallpaper.
    dust: bool,
    /// New windows join the tiled layout.
    autotile: bool,
    /// Each desktop's layout, by index ([`crate::windows::tiling`]).
    tiling: Vec<crate::windows::tiling::DeskTiling>,
    /// Other apps (GTK) take NovaOS's look (`crate::programs::look`).
    app_look: bool,
    /// The music playing has a capsule in the top bar (`crate::top_bar::media`).
    music_bar: bool,
    /// Помощник's sessions say when they finish, fail or ask, while the
    /// user looks elsewhere (`crate::agent::service::notices`).
    agent_notices: bool,
    /// Each app's window zoom by its app id (`nova_settings::zoom`): the
    /// apps read it from this file.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    zoom: std::collections::BTreeMap<String, f64>,
    /// The Помощник's «Внешний вид» (`nova_settings::assistant_look`): its
    /// window reads it from this file.
    #[serde(rename = "assistant_look", skip_serializing_if = "nova_settings::assistant_look::AssistantLook::is_default")]
    assistant_look: nova_settings::assistant_look::AssistantLook,
    /// Settings → Звуки (`crate::chrome::sounds`).
    sounds: crate::chrome::sounds::SoundPrefs,
    /// Settings → Bluetooth: how devices without a name show, the nearest first.
    #[serde(skip_serializing_if = "nova_settings::BluetoothPrefs::is_default")]
    bluetooth: nova_settings::BluetoothPrefs,
    /// How desktops look as they switch (`nova_shell_live::desks::look`).
    desk_look: crate::windows::desk_slide::Look,
    /// xkb layout codes in switching order.
    layouts: Vec<String>,
    switch: LayoutSwitch,
    /// System Brain's subscription: its place in `nova_agent::providers::all`
    /// (0 Claude, 1 Codex, new CLIs after them).
    assistant: usize,
    /// Models of new chats, of the voice and of the tasks it starts, read
    /// by `nova-agentd` and the apps (`nova_agent::roles`). Older files'
    /// `claude_model` and `codex_model` are taken in as they are read.
    role_models: nova_agent::roles::RoleModels,
    /// Agent autonomy: 0 ask before changes and commands, 1 act alone and
    /// ask only for what is risky.
    autonomy: usize,
    testing: nova_settings::testing::Testing,
    /// Mac variants of the layouts; `None` follows the keyboard (on when an
    /// Apple keyboard is connected).
    mac_layout: Option<bool>,
    /// Swap the «§» and «`» keys (Apple ISO keyboards report them swapped).
    iso_swap: bool,
    /// Content follows the fingers, as on macOS (wheel and trackpad scroll inverted).
    natural_scroll: bool,
    /// The pointer's and scrolling's speed, acceleration and the trackpad's clicks.
    pointer: crate::input::pointer::PointerPrefs,
    /// Claude Desktop on every desktop (each its own profile and account)
    /// shows one list of Code sessions; off: each desktop keeps its own.
    /// Read by `scripts/nova-claude` at launch.
    claude_shared_sessions: bool,
    voice_enabled: bool,
    /// Key that starts dictation (hold, or double press when hands-free).
    voice_trigger: TriggerKey,
    /// How long the key must be held before recording starts, 120..=400 ms.
    voice_hold_ms: u32,
    /// A double press pins recording until the next press.
    voice_hands_free: bool,
    /// Silence after speech that finalizes a phrase, 3..=10 s.
    voice_pause_s: u32,
    /// Who hears dictation and the conversation (Settings → Голосовой
    /// ввод → «Распознавание»); an engine of a newer build reads as Soniox.
    #[serde(deserialize_with = "nova_voice::SttEngine::lenient")]
    voice_engine: nova_voice::SttEngine,
    /// Shell shortcuts that differ from the defaults ([`crate::keyboard::keymap`]),
    /// kept as written: a mistake there is warned about, not lost on save.
    #[serde(skip_serializing_if = "crate::keyboard::keymap::Config::is_empty")]
    shortcuts: crate::keyboard::keymap::Config,
    /// Monitors by their EDID name (or connector): mode, scale, place and
    /// variable refresh ([`crate::outputs`]). Settings → Мониторы and
    /// `nova-ctl output-set` write it; `position` is set by hand.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    outputs: BTreeMap<String, OutputSettings>,
    /// Screenshots (⇧⊞3/4/5): where they go and what follows a capture.
    screenshots: ShotSettings,
    /// Screen recordings from the ⇧⊞5 panel: how they are made.
    recording: RecordSettings,
    /// Settings → Терминал: what was chosen for new terminal windows.
    #[serde(skip_serializing_if = "crate::programs::term_look::TermLook::is_empty")]
    terminal: crate::programs::term_look::TermLook,
    /// The Фокус mode on, if any (the control centre).
    #[serde(skip_serializing_if = "Option::is_none")]
    focus_mode: Option<nova_system::FocusMode>,
    /// The night mode's warm layer, switched in the control centre.
    night: bool,
    /// Brightness drawn by NovaOS for a monitor that does not answer DDC/CI, percent.
    soft_brightness: u8,
    /// The layout switcher (Settings → Клавиатура).
    autolayout: AutoLayoutSettings,
    /// Key repeat and how presses count (Settings → Клавиатура).
    keys: crate::keyboard::access::prefs::KeyPrefs,
    /// The voice of the system (Settings → Голос).
    speech: crate::voice::settings::SpeechSettings,
    /// «Готово» was pressed in the first login's welcome (Settings →
    /// Аккаунты). A file from before it was there is a person past their
    /// first login: read as true; only a new home starts without it.
    #[serde(default = "past_first_login")]
    welcomed: bool,
}

fn past_first_login() -> bool {
    true
}

/// The layout switcher ([`crate::keyboard::autolayout`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoLayoutSettings {
    /// A word typed in the wrong layout is typed again in the right one.
    pub auto: bool,
    /// A double tap of the left Shift switches the word at the cursor, or
    /// puts a fix back.
    pub double_shift: bool,
    /// Words put back after a fix, as typed (lower case): never fixed again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub never: Vec<String>,
}

impl Default for AutoLayoutSettings {
    fn default() -> Self {
        Self { auto: true, double_shift: true, never: Vec::new() }
    }
}

/// Screenshots: where the PNGs are saved and what follows a capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShotSettings {
    /// Folder of the PNGs; `None`: «Снимки экрана» in the pictures folder
    /// (`crate::screen::shot::default_folder`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Each capture goes to the clipboard too.
    pub copy: bool,
    /// A thumbnail of each capture waits in the corner for a few seconds.
    pub thumbnail: bool,
    /// Each capture opens in «Разметка» at once (no thumbnail then).
    pub editor: bool,
    /// Captures show the pointer.
    pub cursor: bool,
    /// Seconds the panel (⇧⊞5) waits before it captures: one of
    /// [`nova_shell_ui::SHOT_TIMERS`].
    pub timer: u32,
    /// The sound of a screen recording: `off`, `mic`, `system` or `both`
    /// ([`crate::screen::screencast`]).
    pub sound: String,
}

impl Default for ShotSettings {
    fn default() -> Self {
        Self { folder: None, copy: true, thumbnail: true, editor: false, cursor: false, timer: 0, sound: "off".into() }
    }
}

/// Languages offered in Settings: (xkb code, Mac variant).
pub const LANGS: [(&str, &str); 5] = [("us", ""), ("ru", "mac"), ("ua", "macOS"), ("de", "mac"), ("fr", "mac")];

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            look: Default::default(),
            wallpaper: "dawn".into(),
            solid: false,
            motion: true,
            dock: Default::default(),
            bar: Default::default(),
            magnify: Default::default(),
            dust: true,
            autotile: false,
            tiling: Vec::new(),
            app_look: true,
            music_bar: true,
            agent_notices: true,
            testing: Default::default(),
            zoom: Default::default(),
            assistant_look: Default::default(),
            sounds: Default::default(),
            bluetooth: Default::default(),
            desk_look: Default::default(),
            layouts: vec!["us".into(), "ru".into()],
            switch: LayoutSwitch::AltShift,
            assistant: 0,
            role_models: Default::default(),
            autonomy: 0,
            mac_layout: None,
            iso_swap: false,
            natural_scroll: false,
            pointer: Default::default(),
            claude_shared_sessions: true,
            voice_enabled: true,
            voice_trigger: TriggerKey::default(),
            voice_hold_ms: 120,
            voice_hands_free: true,
            voice_pause_s: 5,
            voice_engine: Default::default(),
            shortcuts: Default::default(),
            outputs: BTreeMap::new(),
            screenshots: ShotSettings::default(),
            recording: RecordSettings::default(),
            terminal: Default::default(),
            focus_mode: None,
            night: false,
            soft_brightness: 100,
            autolayout: Default::default(),
            keys: Default::default(),
            speech: Default::default(),
            welcomed: false,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        nova_paths::xdg::settings()
    }

    /// Settings from disk, or defaults when missing or unreadable.
    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    fn load_from(path: &Path) -> Self {
        let mut settings = match std::fs::read(path) {
            Ok(bytes) => Self::parse(&bytes).unwrap_or_else(|err| {
                // The next save writes the defaults over it: what the
                // user had (one bad value, a value of a newer NovaOS, a
                // byte that is not UTF-8) is kept beside it to be put
                // back by hand.
                let kept = broken_copy(path);
                match std::fs::write(&kept, &bytes) {
                    Ok(()) => tracing::warn!(%err, path = %path.display(), kept = %kept.display(), "ignoring broken settings file; a copy is kept"),
                    Err(io) => tracing::warn!(%err, path = %path.display(), %io, "ignoring broken settings file; no copy could be kept"),
                }
                Self::default()
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => {
                // Nothing was read, so there is nothing to keep a copy of.
                tracing::warn!(%err, path = %path.display(), "settings file cannot be read; the defaults are used");
                Self::default()
            }
        };
        settings.sanitize();
        settings
    }

    /// The settings a file's bytes hold; the error says what is wrong with them.
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|err| err.to_string())?;
        let mut settings = serde_json::from_str::<Self>(text).map_err(|err| err.to_string())?;
        settings.role_models.adopt_older(&serde_json::from_str(text).unwrap_or_default());
        Ok(settings)
    }

    /// Bring hand-edited voice values into range, warning about each fix.
    pub fn sanitize(&mut self) {
        self.speech.fix();
        self.assistant = self.assistant.min(nova_agent::providers::all().len() - 1);
        self.autonomy = self.autonomy.min(1);
        let hold = (self.voice_hold_ms.clamp(120, 400) + 5) / 10 * 10;
        if hold != self.voice_hold_ms {
            tracing::warn!(field = "voice_hold_ms", old = self.voice_hold_ms, new = hold, "setting out of range, fixed");
            self.voice_hold_ms = hold;
        }
        let pause = self.voice_pause_s.clamp(3, 10);
        if pause != self.voice_pause_s {
            tracing::warn!(field = "voice_pause_s", old = self.voice_pause_s, new = pause, "setting out of range, fixed");
            self.voice_pause_s = pause;
        }
        if !nova_shell_ui::SHOT_TIMERS.contains(&self.screenshots.timer) {
            tracing::warn!(field = "screenshots.timer", old = self.screenshots.timer, new = 0, "setting out of range, fixed");
            self.screenshots.timer = 0;
        }
        self.recording.fix();
        // One code xkb does not know would leave the seat without a keyboard.
        self.layouts = known_layouts::known(&self.layouts);
        if matches!(self.voice_trigger.code, 0 | 1) {
            let fixed = TriggerKey::default();
            tracing::warn!(
                field = "voice_trigger",
                old = self.voice_trigger.code,
                new = fixed.code,
                "unusable dictation key, fixed"
            );
            self.voice_trigger = fixed;
        }
    }

    /// Written off the main thread ([`crate::fs::disk`]).
    pub fn save(&self) {
        match serde_json::to_vec_pretty(self) {
            Ok(bytes) => crate::fs::disk::write(Self::path(), bytes, "settings"),
            // Never an empty file over the user's settings.
            Err(err) => tracing::warn!(%err, "settings not saved: they could not be written out"),
        }
    }

    /// Whether the dark palette applies right now.
    pub fn is_dark(&self, hour: u32) -> bool {
        match self.theme {
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
            ThemeChoice::System => !(7..20).contains(&hour),
        }
    }

    /// Super+Space switches the layout, so it cannot open the command bar.
    pub fn super_space_switches(&self) -> bool {
        self.switch == LayoutSwitch::SuperSpace
    }

    /// `us,ru` for xkb.
    pub fn xkb_layouts(&self) -> String {
        if self.layouts.is_empty() { "us".into() } else { self.layouts.join(",") }
    }

    /// Matching xkb variants (`,mac` for us+ru on a Mac keyboard).
    pub fn xkb_variants(&self, mac: bool) -> String {
        if !mac {
            return String::new();
        }
        self.layouts
            .iter()
            .map(|code| LANGS.iter().find(|(c, _)| c == code).map(|(_, v)| *v).unwrap_or(""))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Hold threshold from the Settings steps; an index past the end takes the last.
    pub fn set_voice_hold_step(&mut self, i: usize) {
        let steps = nova_shell_ui::VOICE_HOLD_STEPS;
        self.voice_hold_ms = steps[i.min(steps.len() - 1)];
    }

    /// Pause before finalizing from the Settings steps; an index past the end takes the last.
    pub fn set_voice_pause_step(&mut self, i: usize) {
        let steps = nova_shell_ui::VOICE_PAUSE_STEPS;
        self.voice_pause_s = steps[i.min(steps.len() - 1)];
    }

    pub fn toggle_hands_free(&mut self) {
        self.voice_hands_free = !self.voice_hands_free;
    }

    /// Turn a language on or off; the last one stays.
    pub fn toggle_lang(&mut self, code: &str) {
        if let Some(i) = self.layouts.iter().position(|c| c == code) {
            if self.layouts.len() > 1 {
                self.layouts.remove(i);
            }
        } else {
            // Keep the order of LANGS, so English stays first.
            self.layouts.push(code.to_owned());
            let order = |c: &String| LANGS.iter().position(|(l, _)| l == c).unwrap_or(usize::MAX);
            self.layouts.sort_by_key(order);
        }
    }
}

/// Where a settings file that could not be read is kept: `settings.json.broken`.
fn broken_copy(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".broken");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_file_is_kept_beside_before_defaults_replace_it() {
        // One value of the wrong type gave defaults, and the next
        // save wrote them over everything the user had set.
        let dir = std::env::temp_dir().join(format!("nova-settings-broken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let text = r#"{"wallpaper":"dusk","natural_scroll":"yes"}"#;
        std::fs::write(&path, text).unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default(), "unreadable: the defaults");
        assert_eq!(std::fs::read_to_string(dir.join("settings.json.broken")).unwrap(), text, "what the user had is kept");
        std::fs::write(&path, r#"{"wallpaper":"dusk"}"#).unwrap();
        std::fs::remove_file(dir.join("settings.json.broken")).unwrap();
        assert_eq!(Settings::load_from(&path).wallpaper, "dusk");
        assert!(!dir.join("settings.json.broken").exists(), "a good file leaves no copy");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_layout_xkb_does_not_know_still_gives_the_seat_a_keymap() {
        // «rus» for «ru»: the seat's keyboard is built from these strings at
        // the start, and that gave up, so NovaOS did not start.
        let dir = std::env::temp_dir().join(format!("nova-settings-layouts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"layouts":["us","rus"]}"#).unwrap();
        let s = Settings::load_from(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        // What the seat's keyboard is built of (smithay's `add_keyboard`).
        use smithay::input::keyboard::xkb;
        let (layouts, variants) = (s.xkb_layouts(), s.xkb_variants(false));
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(&ctx, "", "", &layouts, &variants, Some(s.switch().xkb_option().into()), xkb::KEYMAP_COMPILE_NO_FLAGS);
        assert!(keymap.is_some(), "layouts {layouts:?}: no keymap, so no keyboard for the seat");
        assert_eq!(s.layouts(), ["us"], "the layout xkb knows stays");
    }

    #[test]
    fn a_file_that_is_not_utf8_is_kept_beside_too() {
        // A hand edit in a Latin-1 editor: as unreadable as a bad value,
        // and the next save wrote the defaults over it with no copy.
        let dir = std::env::temp_dir().join(format!("nova-settings-not-utf8-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let mut bytes = br#"{"wallpaper":"dusk","autolayout":{"never":["caf"#.to_vec();
        bytes.push(0xE9); // «é» in Latin-1
        bytes.extend_from_slice(br#""]}}"#);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default(), "unreadable: the defaults");
        let kept = std::fs::read(dir.join("settings.json.broken"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept.ok(), Some(bytes), "what the user had is kept");
    }

    #[test]
    fn round_trips_and_tolerates_missing_fields() {
        let s = Settings { theme: ThemeChoice::Dark, switch: LayoutSwitch::CtrlSpace, wallpaper: "dusk".into(), ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let partial: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(partial.theme, ThemeChoice::Dark);
        assert_eq!(partial.layouts, vec!["us", "ru"]);
        assert_eq!(partial.switch, LayoutSwitch::AltShift);
        assert!(!partial.natural_scroll, "old settings files keep traditional scrolling");
        assert_eq!(partial.wallpaper, "dawn", "old settings files keep the wallpaper they had");
        assert!(partial.claude_shared_sessions, "desktops share Claude sessions unless turned off");
        assert!(!serde_json::to_string(&Settings::default()).unwrap().contains("shortcuts"), "no section until one is set");
        let look: Settings = serde_json::from_str(r#"{"theme":"dark","accent":"emerald","glass":{"transparency":30,"blur":12}}"#).unwrap();
        assert_eq!((look.look.accent.as_str(), look.look.glass.transparency, look.look.glass.blur), ("emerald", Some(30.0), Some(12.0)));
        let back: Settings = serde_json::from_str(&serde_json::to_string(&look).unwrap()).unwrap();
        assert_eq!(back, look, "the accent and glass survive a save");
        let text = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!text.contains("accent") && !text.contains("glass"), "nothing until the user picks: {text}");
        let custom: Settings = serde_json::from_str(r#"{"shortcuts":{"terminal":"Super+Enter","tile":42,"mac":{"close":["Cmd+Q"]}}}"#).unwrap();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&custom).unwrap()).unwrap();
        assert_eq!(back.shortcuts, custom.shortcuts, "bad entries survive a save too");
        assert_eq!(custom.shortcuts.len(), 3);
    }

    #[test]
    fn mac_variants_and_language_toggles() {
        let mut s = Settings::default();
        assert_eq!(s.xkb_variants(false), "");
        assert_eq!(s.xkb_variants(true), ",mac");
        s.toggle_lang("ua");
        assert_eq!(s.layouts, vec!["us", "ru", "ua"]);
        assert_eq!(s.xkb_variants(true), ",mac,macOS");
        s.toggle_lang("us");
        s.toggle_lang("ru");
        assert_eq!(s.layouts, vec!["ua"]);
        s.toggle_lang("ua");
        assert_eq!(s.layouts, vec!["ua"], "the last language stays");
    }

    #[test]
    fn xkb_strings() {
        assert_eq!(Settings::default().xkb_layouts(), "us,ru");
        assert_eq!(LayoutSwitch::SuperSpace.xkb_option(), "grp:win_space_toggle");
        assert_eq!(layout_names("ru").1, "RU");
    }

    use crate::dictation::trigger::TriggerKey;

    /// Collects formatted log output on the current thread while `f` runs.
    fn capture_logs(f: impl FnOnce()) -> String {
        use std::sync::{Arc, Mutex};
        #[derive(Clone)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // tracing caches each callsite's interest for the whole process. While this
        // subscriber is the only live one, a callsite first reached by a test thread
        // without a subscriber is cached as "never" and its events are dropped here
        // too. A global default that wants everything (and prints nothing) keeps the
        // cache from ever saying "never".
        static QUIET_DEFAULT: std::sync::Once = std::sync::Once::new();
        QUIET_DEFAULT.call_once(|| {
            let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
        });
        let buf = Buf(Arc::new(Mutex::new(Vec::new())));
        let writer = buf.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let out = buf.0.lock().unwrap().clone();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn capture_logs_sees_callsite_first_reached_elsewhere() {
        // A parallel test with no subscriber reaches the callsite first.
        let emit = || tracing::warn!("seen by the capturing thread");
        let logs = capture_logs(|| {
            std::thread::spawn(emit).join().unwrap();
            emit();
        });
        assert!(logs.contains("seen by the capturing thread"), "{logs}");
    }

    #[test]
    fn voice_settings_round_trip() {
        let s = Settings {
            voice_trigger: TriggerKey { code: 32, ctrl: true, alt: false, shift: true, logo: false },
            voice_hold_ms: 250,
            voice_hands_free: false,
            voice_pause_s: 7,
            ..Settings::default()
        };
        let text = serde_json::to_string(&s).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["voice_trigger"]["code"], 32);
        assert_eq!(v["voice_trigger"]["ctrl"], true);
        assert_eq!(v["voice_trigger"]["alt"], false);
        assert_eq!(v["voice_trigger"]["shift"], true);
        assert_eq!(v["voice_trigger"]["logo"], false);
        assert_eq!(v["voice_hold_ms"], 250);
        assert_eq!(v["voice_hands_free"], false);
        assert_eq!(v["voice_pause_s"], 7);
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn missing_voice_fields_use_defaults() {
        let d = Settings::default();
        assert_eq!(d.voice_trigger, TriggerKey { code: 126, ctrl: false, alt: false, shift: false, logo: false });
        assert_eq!(d.voice_hold_ms, 120);
        assert!(d.voice_hands_free);
        assert_eq!(d.voice_pause_s, 5);

        let old: Settings = serde_json::from_str(r#"{"theme":"dark","voice_enabled":true}"#).unwrap();
        assert_eq!(old.voice_trigger, TriggerKey::default());
        assert_eq!(old.voice_trigger.code, 126);
        assert_eq!(old.voice_hold_ms, 120);
        assert!(old.voice_hands_free);
        assert_eq!(old.voice_pause_s, 5);
        assert_eq!(old.voice_engine, nova_voice::SttEngine::Soniox, "an old file hears with Soniox");

        let chosen: Settings = serde_json::from_str(r#"{"voice_engine":"openai"}"#).unwrap();
        assert_eq!(chosen.voice_engine, nova_voice::SttEngine::OpenAi);
        assert_eq!(serde_json::to_value(&chosen).unwrap()["voice_engine"], "openai");
        let newer: Settings = serde_json::from_str(r#"{"voice_engine":"whisper-local","voice_pause_s":7}"#).unwrap();
        assert_eq!((newer.voice_engine, newer.voice_pause_s), (nova_voice::SttEngine::Soniox, 7), "a newer build's engine loses nothing else");

        let partial: Settings = serde_json::from_str(r#"{"voice_trigger":{"code":183}}"#).unwrap();
        assert_eq!(partial.voice_trigger, TriggerKey { code: 183, ctrl: false, alt: false, shift: false, logo: false });
    }

    #[test]
    fn sanitize_clamps_voice_values() {
        for (hold, want) in [(50, 120), (455, 400), (133, 130), (120, 120), (400, 400), (250, 250)] {
            let mut s = Settings { voice_hold_ms: hold, ..Settings::default() };
            s.sanitize();
            assert_eq!(s.voice_hold_ms, want, "hold {hold}");
        }
        for (pause, want) in [(1, 3), (11, 10), (3, 3), (10, 10), (5, 5)] {
            let mut s = Settings { voice_pause_s: pause, ..Settings::default() };
            s.sanitize();
            assert_eq!(s.voice_pause_s, want, "pause {pause}");
        }
        for code in [0, 1] {
            let mut s = Settings { voice_trigger: TriggerKey { code, ..TriggerKey::default() }, ..Settings::default() };
            s.sanitize();
            assert_eq!(s.voice_trigger, TriggerKey::default(), "code {code}");
        }
        let f13 = TriggerKey { code: 183, ..TriggerKey::default() };
        let mut s = Settings { voice_trigger: f13, ..Settings::default() };
        s.sanitize();
        assert_eq!(s.voice_trigger, f13, "a valid key is kept");
        let mut d = Settings::default();
        d.sanitize();
        assert_eq!(d, Settings::default(), "defaults are already valid");
    }

    #[test]
    fn sanitize_warns_with_field_old_and_new() {
        let logs = capture_logs(|| {
            let mut s = Settings { voice_hold_ms: 50, voice_pause_s: 11, ..Settings::default() };
            s.sanitize();
        });
        let hold = logs.lines().find(|l| l.contains("voice_hold_ms")).unwrap_or_else(|| panic!("no hold warn in: {logs}"));
        assert!(hold.contains("WARN"), "{hold}");
        assert!(hold.contains("50") && hold.contains("120"), "old and new value: {hold}");
        let pause = logs.lines().find(|l| l.contains("voice_pause_s")).unwrap_or_else(|| panic!("no pause warn in: {logs}"));
        assert!(pause.contains("WARN"), "{pause}");
        assert!(pause.contains("11") && pause.contains("10"), "old and new value: {pause}");

        let logs = capture_logs(|| {
            let mut s = Settings { voice_trigger: TriggerKey { code: 1, ..TriggerKey::default() }, ..Settings::default() };
            s.sanitize();
        });
        let code = logs.lines().find(|l| l.contains("voice_trigger")).unwrap_or_else(|| panic!("no trigger warn in: {logs}"));
        assert!(code.contains("WARN") && code.contains('1') && code.contains("126"), "{code}");

        let quiet = capture_logs(|| Settings::default().sanitize());
        assert!(!quiet.contains("WARN"), "valid values give no warning: {quiet}");
    }

    #[test]
    fn hold_step_sets_value() {
        let mut s = Settings::default();
        for (i, want) in [120, 160, 200, 250, 300, 400].into_iter().enumerate() {
            s.set_voice_hold_step(i);
            assert_eq!(s.voice_hold_ms, want, "step {i}");
        }
        let before = Settings { voice_hold_ms: 400, ..Settings::default() };
        let mut after = Settings::default();
        after.set_voice_hold_step(5);
        assert_eq!(after, before, "only voice_hold_ms changes");
    }

    #[test]
    fn pause_step_sets_value() {
        let mut s = Settings::default();
        for (i, want) in [3, 4, 5, 7, 10].into_iter().enumerate() {
            s.set_voice_pause_step(i);
            assert_eq!(s.voice_pause_s, want, "step {i}");
        }
        let mut after = Settings::default();
        after.set_voice_pause_step(0);
        assert_eq!(after, Settings { voice_pause_s: 3, ..Settings::default() }, "only voice_pause_s changes");
    }

    #[test]
    fn step_index_out_of_range_clamped() {
        let mut s = Settings::default();
        s.set_voice_hold_step(6);
        assert_eq!(s.voice_hold_ms, 400);
        s.set_voice_hold_step(0);
        s.set_voice_hold_step(usize::MAX);
        assert_eq!(s.voice_hold_ms, 400);
        s.set_voice_pause_step(5);
        assert_eq!(s.voice_pause_s, 10);
        s.set_voice_pause_step(0);
        s.set_voice_pause_step(usize::MAX);
        assert_eq!(s.voice_pause_s, 10);
        let mut clean = s.clone();
        clean.sanitize();
        assert_eq!(clean, s, "a clamped step is a valid value");
    }

    #[test]
    fn hands_free_toggle_flips() {
        let mut s = Settings::default();
        assert!(s.voice_hands_free);
        s.toggle_hands_free();
        assert!(!s.voice_hands_free);
        assert_eq!(s, Settings { voice_hands_free: false, ..Settings::default() }, "only voice_hands_free changes");
        s.toggle_hands_free();
        assert!(s.voice_hands_free);
    }

    #[test]
    fn load_sanitizes_file_values() {
        // An explicit path rather than $XDG_CONFIG_HOME, which parallel tests share.
        let dir = std::env::temp_dir().join(format!("nova-settings-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"voice_hold_ms":455,"voice_pause_s":1,"voice_trigger":{"code":1}}"#).unwrap();
        let (s, logs) = {
            let mut s = None;
            let logs = capture_logs(|| s = Some(Settings::load_from(&path)));
            (s.unwrap(), logs)
        };
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(s.voice_hold_ms, 400);
        assert_eq!(s.voice_pause_s, 3);
        assert_eq!(s.voice_trigger, TriggerKey::default());
        assert!(logs.contains("WARN") && logs.contains("voice_hold_ms"), "{logs}");
    }

    #[test]
    fn only_a_new_home_is_welcomed_and_once_for_good() {
        let dir = std::env::temp_dir().join(format!("nova-settings-welcome-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert!(!Settings::load_from(&path).welcomed(), "no file: the first login");
        std::fs::write(&path, r#"{"dust":false}"#).unwrap();
        assert!(Settings::load_from(&path).welcomed(), "a file from before the welcome: past it");
        let mut s = Settings::default();
        s.set_welcomed();
        std::fs::write(&path, serde_json::to_string(&s).unwrap()).unwrap();
        assert!(Settings::load_from(&path).welcomed());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

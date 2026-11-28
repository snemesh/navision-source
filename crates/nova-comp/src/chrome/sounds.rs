// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Interface sounds in the compositor: which of the shell's events plays
//! which [`Sound`], and whether it plays at all (Settings → Звуки, the
//! lock screen, the game). The sounds themselves, their mixing and the
//! PipeWire stream are `nova-sound`'s, on its own thread.

use crate::state::NovaState;
use nova_settings::SoundMenu;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::Instant;
use nova_shell_ui::{lit_by_action, Action, Hit};
use nova_sound::{theme::Theme, Sound, Speaker};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Settings → Звуки, as `settings.json` keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundPrefs {
    /// «Звуки интерфейса».
    pub on: bool,
    /// «Громкость», 0 to 1, under the system's volume.
    pub volume: f32,
    /// «Щелчки при наведении»: the Dock and the top bar tick under the pointer.
    pub hover: bool,
    /// «Печать в терминале»: a soft key under each key typed into a terminal.
    pub typing: bool,
    /// «Звук печати системы»: the system's typing while a terminal types
    /// out a program's output letter by letter ([`super::typing_out`]).
    pub typing_out: bool,
    /// «Набор звуков».
    pub theme: Theme,
    /// «События и их звуки»: the sound an event plays instead of its own,
    /// `None` for none, by [`Sound::key`] — from another set than «Набор
    /// звуков» as `set/sound`, a library file as `file:name.mp3`
    /// ([`Heard::key`]). An event that is not here plays its own sound.
    /// Kept as written, so an event or a sound of a newer NovaOS is neither
    /// lost nor misread here.
    assign: BTreeMap<String, Option<String>>,
    /// «Библиотека»: the files heard, starred, and how long each plays.
    pub library: super::sound_library::LibraryPrefs,
}

impl Default for SoundPrefs {
    fn default() -> Self {
        let (assign, library) = (BTreeMap::new(), Default::default());
        SoundPrefs { on: true, volume: 0.6, hover: true, typing: false, typing_out: false, theme: Theme::Soft, assign, library }
    }
}

/// What an event plays: a sound of a set (its own, or «Набор звуков»), or
/// a file of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    Set { sound: Sound, set: Option<Theme> },
    /// By its file name in the library's folder.
    File(String),
}

impl Heard {
    /// `sound` from the set chosen in Settings.
    pub fn of(sound: Sound) -> Self {
        Heard::Set { sound, set: None }
    }

    /// As `settings.json` keeps it: `key`, `glass/key` or `file:name.mp3`.
    fn key(&self) -> String {
        match self {
            Heard::Set { sound, set: None } => sound.key().into(),
            Heard::Set { sound, set: Some(set) } => format!("{}/{}", set.key(), sound.key()),
            Heard::File(file) => format!("file:{file}"),
        }
    }

    /// From [`Heard::key`]; `None` for a set or a sound this NovaOS lacks.
    fn from_key(key: &str) -> Option<Heard> {
        if let Some(file) = key.strip_prefix("file:") {
            return (!file.is_empty() && !file.contains('/')).then(|| Heard::File(file.into()));
        }
        match key.split_once('/') {
            None => Sound::from_key(key).map(Heard::of),
            Some((set, sound)) => Some(Heard::Set { sound: Sound::from_key(sound)?, set: Some(Theme::from_key(set)?) }),
        }
    }

    /// Its set: `None` for «Набор звуков» or a file.
    pub fn set(&self) -> Option<Theme> {
        match self {
            Heard::Set { set, .. } => *set,
            Heard::File(_) => None,
        }
    }
}

/// What `event` plays until the user says otherwise: its own sound, but a
/// sound under every notch of the wheel is for who asks for it.
fn by_default(event: Sound) -> Option<Heard> {
    (event != Sound::Scroll).then_some(Heard::of(event))
}

impl SoundPrefs {
    /// What `event` plays: its own sound unless reassigned (to a sound this
    /// NovaOS knows); `None`, nothing.
    pub fn heard(&self, event: Sound) -> Option<Heard> {
        match self.assign.get(event.key()) {
            None => by_default(event),
            Some(None) => None,
            Some(Some(key)) => Some(Heard::from_key(key).unwrap_or(Heard::of(event))),
        }
    }

    /// `event` plays `heard` from now on; what it plays by default clears
    /// the entry.
    pub fn assign(&mut self, event: Sound, heard: Option<Heard>) {
        if heard == by_default(event) {
            self.assign.remove(event.key());
        } else {
            self.assign.insert(event.key().into(), heard.as_ref().map(Heard::key));
        }
    }

    /// Whether `event` plays other than it does by default.
    pub fn changed(&self, event: Sound) -> bool {
        self.assign.contains_key(event.key())
    }

    /// Whether any event plays other than it does by default.
    pub fn reassigned(&self) -> bool {
        !self.assign.is_empty()
    }

    /// Every event back to what it plays by default. The library, its
    /// stars and its cuts stay: they are the user's own work on the files.
    pub fn reset_events(&mut self) {
        self.assign.clear();
    }

    /// The events that play the library's `file`.
    pub fn users_of(&self, file: &str) -> Vec<Sound> {
        let heard = Some(Heard::File(file.into()));
        Sound::ALL.iter().copied().filter(|&e| self.heard(e) == heard).collect()
    }
}

/// The speaker, started with NovaOS but silent and threadless until the
/// first sound; which event's menu of Settings → Звуки is open; and the
/// terminals typing out output.
pub struct Sounds {
    speaker: Speaker,
    menu: Option<(usize, SoundMenu)>,
    pub(crate) typing: super::typing_out::TypingOut,
    /// How far the wheel or the fingers have gone since the last click.
    scroll: super::scroll_ticks::ScrollTicks,
    /// Settings → Звуки → Библиотека.
    pub(crate) library: super::sound_library::Library,
    /// Settings → Звук: «Громкость программ» shows in place of the page.
    pub(crate) programs: bool,
    /// Settings → Звук: the open menu of «Выход и вход».
    pub(crate) io_menu: Option<nova_settings::IoMenu>,
}

impl Default for Sounds {
    fn default() -> Self {
        let (typing, scroll, library) = Default::default();
        Sounds { speaker: Speaker::new(nova_sound::pw::device()), menu: None, typing, scroll, library, programs: false, io_menu: None }
    }
}

impl Sounds {
    /// The event (index into [`Sound::ALL`]) whose menu is open, and which.
    pub(crate) fn menu(&self) -> Option<(usize, SoundMenu)> {
        self.menu
    }

    pub(crate) fn set_menu(&mut self, menu: Option<(usize, SoundMenu)>) {
        self.menu = menu;
    }
}

/// The sound a press on the shell's `action` makes, where the press itself
/// is what is heard (a switch, a desktop, a panel are heard as they change).
pub(crate) fn press_sound(action: &Action) -> Option<Sound> {
    match action {
        Action::Unavailable(_) => Some(Sound::Denied),
        a if lit_by_action(a) => Some(Sound::Press),
        Action::LaunchApp(_) | Action::OpenBrain | Action::ShowGame | Action::Pin(_) | Action::Tray(_) | Action::TrayMore(_) => Some(Sound::Press),
        // A window closing is heard as it goes.
        Action::Minimize(_) | Action::ToggleMaximize(_) | Action::NewTab(_) | Action::ShowTab(..) => Some(Sound::Press),
        _ => None,
    }
}

/// Whether the pointer coming onto `action` ticks: the Dock's icons, the
/// desktops and the top bar's buttons, a window's buttons. Rows of lists
/// and menus stay quiet: running down a list would chatter.
fn ticks(action: &Action) -> bool {
    lit_by_action(action)
        || matches!(
            action,
            Action::OpenBrain
                | Action::SwitchWorkspace(_)
                | Action::ShowGame
                | Action::OpenPop(_)
                | Action::ToggleControl
                | Action::ToggleCommandBar
                | Action::OpenPower
                | Action::NextLayout
                | Action::Tray(_)
                | Action::TrayMore(_)
                | Action::Pin(_)
                | Action::Close(_)
                | Action::Minimize(_)
                | Action::ToggleMaximize(_)
        )
}

/// A hover's pitch by where its button is: the icons along the Dock, each a
/// little apart from its neighbours ([`nova_sound::theme::render`]).
fn hover_variant(hit: &Hit) -> u32 {
    let centre = hit.rect.x + hit.rect.w / 2.0;
    (centre / hit.rect.w.max(1.0)).max(0.0) as u32
}

impl NovaState {
    /// `event` happened: play its sound if Settings let it and the desktop
    /// is the one shown.
    pub(crate) fn ui_sound(&mut self, event: Sound, variant: u32) {
        let prefs = self.settings.sounds();
        if !prefs.on || self.lock.hides_desktop() || self.game.shown() {
            return;
        }
        match prefs.heard(event) {
            Some(Heard::Set { sound, set }) => self.sounds.speaker.play(set.unwrap_or(prefs.theme), sound, variant, prefs.volume),
            Some(Heard::File(file)) => self.sounds.speaker.play_file(event, prefs.library.clip(&file), prefs.volume),
            None => {}
        }
    }

    /// Settings → Звуки → «Прослушать», and the library's rows: heard even
    /// with the sounds off. A file is heard as `event` would play it.
    pub(crate) fn preview_sound(&mut self, heard: Heard, event: Sound) {
        let prefs = self.settings.sounds();
        let gain = prefs.volume.max(0.2);
        match heard {
            Heard::Set { sound, set } => self.sounds.speaker.play(set.unwrap_or(prefs.theme), sound, 0, gain),
            Heard::File(file) => self.sounds.speaker.play_file(event, prefs.library.clip(&file), gain),
        }
    }

    /// The pointer moved onto another lit button `hit` (from `before`).
    pub(crate) fn hover_sound(&mut self, hit: Option<&Hit>, before: Option<&Action>) {
        let Some(hit) = hit.filter(|h| ticks(&h.action) && before != Some(&h.action)) else { return };
        if self.settings.sounds().hover {
            self.ui_sound(Sound::Hover, hover_variant(hit));
        }
    }

    /// A switch was turned over by hand: up when on, down when off; a
    /// press when its state is the monitor's to tell.
    pub(crate) fn switch_sound(&mut self, on: Option<bool>) {
        let sound = match on {
            Some(true) => Sound::SwitchOn,
            Some(false) => Sound::SwitchOff,
            None => Sound::Press,
        };
        self.ui_sound(sound, 0);
    }

    /// The desktop shown went from `from` to `to`: the swipe goes their way.
    pub(crate) fn desk_sound(&mut self, from: usize, to: usize) {
        self.ui_sound(Sound::Desk, u32::from(to < from));
    }

    /// The key `evdev` went down and on to a window: a terminal's keys
    /// sound with «Печать в терминале» on; modifiers alone do not.
    pub(crate) fn typing_sound(&mut self, evdev: u32) {
        if !self.settings.sounds().typing || is_modifier(evdev) || !self.focused_is_terminal() {
            return;
        }
        self.ui_sound(Sound::Key, key_variant(evdev));
    }

    /// A scrolling device's event: clicks when it has gone far enough. The
    /// speaker drops what comes sooner than its minimum gap.
    pub(crate) fn scroll_sound(&mut self, e: &crate::input::wheel::WheelEvent) {
        if let Some(variant) = self.sounds.scroll.feed(e) {
            self.ui_sound(Sound::Scroll, variant);
        }
    }
}

/// The system's typing (`super::typing_out`): its beat's timer and sound.
impl NovaState {
    /// A terminal session started or stopped typing out output.
    pub(crate) fn term_typing(&mut self, session: u32, on: bool) {
        self.sounds.typing.hear(session, on, Instant::now());
        self.typing_out_beat();
    }

    /// Start the beat if a session types and Settings want it heard; the
    /// beat stops itself once none does.
    pub(crate) fn typing_out_beat(&mut self) {
        let prefs = self.settings.sounds();
        let wanted = prefs.on && prefs.typing_out && self.sounds.typing.typing(Instant::now());
        if !wanted || self.sounds.typing.timer.is_some() {
            return;
        }
        let timer = self.loop_handle.insert_source(Timer::immediate(), |_, _, state| state.typing_out_tick());
        match timer {
            Ok(token) => self.sounds.typing.timer = Some(token),
            Err(err) => tracing::warn!(error = %err.error, "sounds: cannot time the system's typing"),
        }
    }

    fn typing_out_tick(&mut self) -> TimeoutAction {
        let prefs = self.settings.sounds();
        if !(prefs.on && prefs.typing_out && self.sounds.typing.typing(Instant::now())) {
            self.sounds.typing.timer = None;
            return TimeoutAction::Drop;
        }
        let (variant, after) = self.sounds.typing.next();
        self.ui_sound(Sound::Output, variant);
        TimeoutAction::ToDuration(after)
    }
}

/// `term_typing` from the control socket (`ipc/handlers/typing.rs`).
impl crate::ipc::handlers::typing::TypingOut for NovaState {
    fn term_typing(&mut self, session: u32, on: bool) {
        NovaState::term_typing(self, session, on);
    }
}

/// Shift, Ctrl, Alt, Super and the locks (evdev codes): they type nothing.
fn is_modifier(evdev: u32) -> bool {
    matches!(evdev, 29 | 42 | 54 | 56 | 58 | 69 | 97 | 100 | 125 | 126)
}

/// The wide keys (Space, Enter, Backspace, Tab) knock lower (odd); the
/// rest by the key, so a word is not one note.
fn key_variant(evdev: u32) -> u32 {
    match evdev {
        57 | 28 | 96 | 14 | 15 => 1,
        k => (k % 7) * 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;

    #[test]
    fn the_dock_ticks_and_lists_stay_quiet() {
        assert!(ticks(&Action::OpenFiles));
        assert!(ticks(&Action::SwitchWorkspace(2)));
        assert!(ticks(&Action::ToggleControl));
        assert!(!ticks(&Action::CommandRow(3)), "running down the command bar is quiet");
        assert!(!ticks(&Action::Noop));
        assert!(!ticks(&Action::Toggle(nova_shell_ui::SettingKey::Dust)), "a switch is heard when it turns");
    }

    #[test]
    fn a_press_sounds_by_what_it_does() {
        assert_eq!(press_sound(&Action::OpenEditor), Some(Sound::Press));
        assert_eq!(press_sound(&Action::OpenMonitor), Some(Sound::Press));
        assert_eq!(press_sound(&Action::Unavailable("Почта")), Some(Sound::Denied));
        assert_eq!(press_sound(&Action::SwitchWorkspace(1)), None, "the desktop's own sound plays as it moves");
        assert_eq!(press_sound(&Action::ToggleCommandBar), None, "the bar chimes as it opens");
    }

    #[test]
    fn neighbouring_icons_get_neighbouring_variants() {
        let at = |x: f32| hover_variant(&Hit { rect: RectF::new(x, 900.0, 56.0, 56.0), action: Action::OpenFiles });
        assert_ne!(at(400.0), at(456.0));
        assert_eq!(at(400.0), at(400.0));
        assert_eq!(at(-30.0), 0);
    }

    #[test]
    fn the_sounds_are_on_by_default_and_old_files_get_them() {
        let p: SoundPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, SoundPrefs::default());
        assert!(p.on && p.hover && p.volume > 0.0);
        let p: SoundPrefs = serde_json::from_str(r#"{"on":false}"#).unwrap();
        assert!(!p.on && p.hover, "a field it lacks keeps its default");
        assert!(!SoundPrefs::default().typing, "typing is heard only when asked for");
        assert!(!SoundPrefs::default().typing_out, "and the system's typing too");
    }

    #[test]
    fn the_events_go_back_to_their_defaults_and_the_library_stays() {
        let mut p = SoundPrefs::default();
        assert!(!p.reassigned());
        p.assign(Sound::Hover, Some(Heard::File("a.mp3".into())));
        p.assign(Sound::Desk, None);
        p.assign(Sound::Scroll, Some(Heard::of(Sound::Scroll)));
        p.library.stars.insert("a.mp3".into());
        assert!(p.reassigned());
        p.reset_events();
        assert!(!p.reassigned());
        assert_eq!(p.heard(Sound::Hover), Some(Heard::of(Sound::Hover)));
        assert_eq!(p.heard(Sound::Desk), Some(Heard::of(Sound::Desk)));
        assert_eq!(p.heard(Sound::Scroll), None, "the wheel is silent by default");
        assert!(p.library.stars.contains("a.mp3"));
    }

    #[test]
    fn the_scroll_is_silent_until_a_sound_is_chosen_for_it() {
        let mut p = SoundPrefs::default();
        assert_eq!(p.heard(Sound::Scroll), None);
        p.assign(Sound::Scroll, Some(Heard::of(Sound::Scroll)));
        assert_eq!(p.heard(Sound::Scroll), Some(Heard::of(Sound::Scroll)), "its own, kept: it is not the default");
        assert_eq!(p.assign.get("scroll"), Some(&Some("scroll".to_string())));
        p.assign(Sound::Scroll, None);
        assert!(p.assign.is_empty(), "silent again is the default");
    }

    #[test]
    fn an_event_plays_its_own_sound_until_reassigned() {
        let mut p = SoundPrefs::default();
        assert_eq!(p.heard(Sound::Hover), Some(Heard::of(Sound::Hover)));
        let glass_press = Heard::Set { sound: Sound::Press, set: Some(Theme::Glass) };
        p.assign(Sound::Hover, Some(Heard::of(Sound::Key)));
        p.assign(Sound::Desk, None);
        p.assign(Sound::Open, Some(glass_press.clone()));
        p.assign(Sound::Close, Some(Heard::File("swoosh-07.mp3".into())));
        assert_eq!((p.heard(Sound::Hover), p.heard(Sound::Desk)), (Some(Heard::of(Sound::Key)), None));
        assert_eq!(p.heard(Sound::Open), Some(glass_press), "another set's sound");
        assert_eq!(p.heard(Sound::Close), Some(Heard::File("swoosh-07.mp3".into())), "a file of the library");
        assert_eq!(p.users_of("swoosh-07.mp3"), [Sound::Close]);
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains(r#""assign":{"close":"file:swoosh-07.mp3","desk":null,"hover":"key","open":"glass/press"}"#), "{json}");
        assert_eq!(serde_json::from_str::<SoundPrefs>(&json).unwrap(), p);
        p.assign(Sound::Hover, Some(Heard::of(Sound::Hover)));
        assert_eq!(p.heard(Sound::Hover), Some(Heard::of(Sound::Hover)));
        assert!(!p.assign.contains_key("hover"), "its own sound is no entry");
    }

    #[test]
    fn sounds_this_version_does_not_know_are_kept_and_not_played() {
        let json = r#"{"on":false,"assign":{"hover":"chime","boom":"key","press":"key","open":"wood/press","close":"file:"}}"#;
        let mut p: SoundPrefs = serde_json::from_str(json).unwrap();
        assert!(!p.on);
        assert_eq!((p.heard(Sound::Hover), p.heard(Sound::Press)), (Some(Heard::of(Sound::Hover)), Some(Heard::of(Sound::Key))));
        assert_eq!(p.heard(Sound::Open), Some(Heard::of(Sound::Open)), "a set it lacks: its own sound");
        assert_eq!(p.heard(Sound::Close), Some(Heard::of(Sound::Close)), "a file with no name: its own sound");
        p.assign(Sound::Desk, None);
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains(r#""boom":"key""#) && json.contains(r#""hover":"chime""#), "a newer NovaOS's choices outlive an edit here: {json}");
    }

    #[test]
    fn the_wide_keys_knock_lower_and_modifiers_are_quiet() {
        assert_eq!(key_variant(57) % 2, 1, "space");
        assert_eq!(key_variant(30) % 2, 0, "a letter");
        assert_ne!(key_variant(30), key_variant(31));
        assert!(is_modifier(42) && is_modifier(125) && !is_modifier(30));
    }
}

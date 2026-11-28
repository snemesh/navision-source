// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The settings as their owners read and change them: one getter per
//! setting, a setter where the value is a plain one, and `&mut` to a
//! setting that is a record of its own (screenshots, pointer, speech…).
//! Changing a setting here changes only the value; the owner applies it
//! (`apply.rs`, the Settings page) and saves the file.

use super::*;

impl Settings {
    pub fn theme(&self) -> ThemeChoice {
        self.theme
    }

    /// The accent and the glass sliders (`accent`, `glass`), which the apps
    /// read from this file too.
    pub fn look(&self) -> &nova_theme::Appearance {
        &self.look
    }

    pub fn look_mut(&mut self) -> &mut nova_theme::Appearance {
        &mut self.look
    }

    /// The wallpaper, by its id in the design tokens (`color.wallpapers`);
    /// one they do not have shows the first of them.
    pub fn wallpaper(&self) -> &str {
        &self.wallpaper
    }

    pub fn set_wallpaper(&mut self, value: String) {
        self.wallpaper = value;
    }

    /// Reduce transparency.
    pub fn solid(&self) -> bool {
        self.solid
    }

    /// The wallpaper's satin folds drift slowly.
    pub fn motion(&self) -> bool {
        self.motion
    }

    pub fn set_motion(&mut self, value: bool) {
        self.motion = value;
    }

    /// The dock always there, hidden until the pointer comes to the bottom
    /// edge, or off; the top bar full or only the clock ([`crate::chrome::dock_bar`]).
    pub fn dock(&self) -> crate::chrome::dock_bar::DockMode {
        self.dock
    }

    pub fn set_dock(&mut self, value: crate::chrome::dock_bar::DockMode) {
        self.dock = value;
    }

    pub fn bar(&self) -> crate::chrome::dock_bar::BarMode {
        self.bar
    }

    pub fn set_bar(&mut self, value: crate::chrome::dock_bar::BarMode) {
        self.bar = value;
    }

    /// The dock's icons grow under the pointer, and how much.
    pub fn magnify(&self) -> crate::chrome::dock_bar::Magnification {
        self.magnify
    }

    pub fn magnify_mut(&mut self) -> &mut crate::chrome::dock_bar::Magnification {
        &mut self.magnify
    }

    /// Twinkling star dust over the wallpaper.
    pub fn dust(&self) -> bool {
        self.dust
    }

    pub fn set_dust(&mut self, value: bool) {
        self.dust = value;
    }

    /// New windows join the tiled layout.
    pub fn autotile(&self) -> bool {
        self.autotile
    }

    /// Each desktop's layout, by index ([`crate::windows::tiling`]).
    pub fn tiling(&self) -> &[crate::windows::tiling::DeskTiling] {
        &self.tiling
    }

    pub fn tiling_mut(&mut self) -> &mut Vec<crate::windows::tiling::DeskTiling> {
        &mut self.tiling
    }

    /// Settings → Bluetooth's list: how devices without a name show, the nearest first.
    pub fn bluetooth(&self) -> &nova_settings::BluetoothPrefs {
        &self.bluetooth
    }

    pub fn bluetooth_mut(&mut self) -> &mut nova_settings::BluetoothPrefs {
        &mut self.bluetooth
    }

    /// Other apps (GTK) take NovaOS's look (`crate::programs::look`).
    pub fn app_look(&self) -> bool {
        self.app_look
    }

    /// The music playing has a capsule in the top bar (`crate::top_bar::media`).
    pub fn music_bar(&self) -> bool {
        self.music_bar
    }

    /// xkb layout codes in switching order.
    pub fn layouts(&self) -> &[String] {
        &self.layouts
    }

    pub fn switch(&self) -> LayoutSwitch {
        self.switch
    }

    pub fn set_switch(&mut self, value: LayoutSwitch) {
        self.switch = value;
    }

    /// System Brain's subscription: its place in `nova_agent::providers::all`
    /// (0 Claude, 1 Codex, new CLIs after them).
    pub fn testing(&self) -> &nova_settings::testing::Testing { &self.testing }

    pub fn testing_mut(&mut self) -> &mut nova_settings::testing::Testing { &mut self.testing }

    pub fn assistant(&self) -> usize {
        self.assistant
    }

    pub fn set_assistant(&mut self, value: usize) {
        self.assistant = value;
    }

    /// Models of new chats, of the voice and of the tasks it starts, read
    /// by `nova-agentd` and the apps (`nova_agent::roles`). Older files'
    /// `claude_model` and `codex_model` are taken in as they are read.
    pub fn role_models(&self) -> &nova_agent::roles::RoleModels {
        &self.role_models
    }

    pub fn role_models_mut(&mut self) -> &mut nova_agent::roles::RoleModels {
        &mut self.role_models
    }

    /// Agent autonomy: 0 ask before changes and commands, 1 act alone and
    /// ask only for what is risky.
    pub fn autonomy(&self) -> usize {
        self.autonomy
    }

    pub fn set_autonomy(&mut self, value: usize) {
        self.autonomy = value;
    }

    /// Mac variants of the layouts; `None` follows the keyboard (on when an
    /// Apple keyboard is connected).
    pub fn mac_layout(&self) -> Option<bool> {
        self.mac_layout
    }

    /// Swap the «§» and «`» keys (Apple ISO keyboards report them swapped).
    pub fn iso_swap(&self) -> bool {
        self.iso_swap
    }

    /// Content follows the fingers, as on macOS (wheel and trackpad scroll inverted).
    pub fn natural_scroll(&self) -> bool {
        self.natural_scroll
    }

    /// The pointer's and scrolling's speed, acceleration and the trackpad's clicks.
    pub fn pointer(&self) -> crate::input::pointer::PointerPrefs {
        self.pointer
    }

    pub fn pointer_mut(&mut self) -> &mut crate::input::pointer::PointerPrefs {
        &mut self.pointer
    }

    /// Claude Desktop on every desktop (each its own profile and account)
    /// shows one list of Code sessions; off: each desktop keeps its own.
    /// Read by `scripts/nova-claude` at launch.
    pub fn claude_shared_sessions(&self) -> bool {
        self.claude_shared_sessions
    }

    pub fn voice_enabled(&self) -> bool {
        self.voice_enabled
    }

    /// Key that starts dictation (hold, or double press when hands-free).
    pub fn voice_trigger(&self) -> TriggerKey {
        self.voice_trigger
    }

    pub fn set_voice_trigger(&mut self, value: TriggerKey) {
        self.voice_trigger = value;
    }

    /// How long the key must be held before recording starts, 120..=400 ms.
    pub fn voice_hold_ms(&self) -> u32 {
        self.voice_hold_ms
    }

    /// A double press pins recording until the next press.
    pub fn voice_hands_free(&self) -> bool {
        self.voice_hands_free
    }

    /// Silence after speech that finalizes a phrase, 3..=10 s.
    pub fn voice_pause_s(&self) -> u32 {
        self.voice_pause_s
    }

    /// Who hears dictation and the conversation (Settings → Голосовой
    /// ввод → «Распознавание»); an engine of a newer build reads as Soniox.
    pub fn voice_engine(&self) -> nova_voice::SttEngine {
        self.voice_engine
    }

    /// Shell shortcuts that differ from the defaults ([`crate::keyboard::keymap`]),
    /// kept as written: a mistake there is warned about, not lost on save.
    pub fn shortcuts(&self) -> &crate::keyboard::keymap::Config {
        &self.shortcuts
    }

    /// Monitors by their EDID name (or connector): mode, scale, place and
    /// variable refresh ([`crate::outputs`]). Settings → Мониторы and
    /// `nova-ctl output-set` write it; `position` is set by hand.
    pub fn outputs(&self) -> &BTreeMap<String, OutputSettings> {
        &self.outputs
    }

    pub fn outputs_mut(&mut self) -> &mut BTreeMap<String, OutputSettings> {
        &mut self.outputs
    }

    /// Screenshots (⇧⊞3/4/5): where they go and what follows a capture.
    pub fn screenshots(&self) -> &ShotSettings {
        &self.screenshots
    }

    pub fn screenshots_mut(&mut self) -> &mut ShotSettings {
        &mut self.screenshots
    }

    /// Screen recordings from the ⇧⊞5 panel: how they are made.
    pub fn recording(&self) -> &super::RecordSettings {
        &self.recording
    }

    pub fn recording_mut(&mut self) -> &mut super::RecordSettings {
        &mut self.recording
    }

    /// Settings → Терминал: what was chosen for new terminal windows.
    pub fn terminal(&self) -> &crate::programs::term_look::TermLook {
        &self.terminal
    }

    pub fn terminal_mut(&mut self) -> &mut crate::programs::term_look::TermLook {
        &mut self.terminal
    }

    /// The Фокус mode on, if any (the control centre).
    pub fn focus_mode(&self) -> Option<nova_system::FocusMode> {
        self.focus_mode
    }

    pub fn set_focus_mode(&mut self, value: Option<nova_system::FocusMode>) {
        self.focus_mode = value;
    }

    /// The night mode's warm layer, switched in the control centre.
    pub fn night(&self) -> bool {
        self.night
    }

    pub fn set_night(&mut self, value: bool) {
        self.night = value;
    }

    /// Brightness drawn by NovaOS for a monitor that does not answer DDC/CI, percent.
    pub fn soft_brightness(&self) -> u8 {
        self.soft_brightness
    }

    pub fn set_soft_brightness(&mut self, value: u8) {
        self.soft_brightness = value;
    }

    /// Key repeat and how presses count (Settings → Клавиатура).
    pub fn keys(&self) -> &crate::keyboard::access::prefs::KeyPrefs {
        &self.keys
    }

    pub fn keys_mut(&mut self) -> &mut crate::keyboard::access::prefs::KeyPrefs {
        &mut self.keys
    }

    /// The layout switcher (Settings → Клавиатура).
    pub fn autolayout(&self) -> &AutoLayoutSettings {
        &self.autolayout
    }

    pub fn autolayout_mut(&mut self) -> &mut AutoLayoutSettings {
        &mut self.autolayout
    }

    /// The voice of the system (Settings → Голос).
    pub fn speech(&self) -> &crate::voice::settings::SpeechSettings {
        &self.speech
    }

    pub fn speech_mut(&mut self) -> &mut crate::voice::settings::SpeechSettings {
        &mut self.speech
    }

    /// The first login's welcome is behind: «Готово» was pressed.
    pub fn welcomed(&self) -> bool {
        self.welcomed
    }

    pub fn set_welcomed(&mut self) {
        self.welcomed = true;
    }

    /// Помощник's sessions say when they finish, fail or ask, while the
    /// user looks elsewhere (`crate::agent::service::notices`).
    pub fn agent_notices(&self) -> bool {
        self.agent_notices
    }

    /// `app_id`'s window zoom (`nova_settings::zoom`), 1 without one.
    pub fn zoom(&self, app_id: &str) -> f64 {
        self.zoom.get(app_id).copied().map_or(1.0, nova_settings::zoom::sane)
    }

    /// Keep `app_id`'s zoom; 100 % is left out of the file.
    pub fn set_zoom(&mut self, app_id: &str, zoom: f64) {
        let zoom = nova_settings::zoom::sane(zoom);
        if (zoom - 1.0).abs() < 1e-3 {
            self.zoom.remove(app_id);
        } else {
            self.zoom.insert(app_id.to_owned(), zoom);
        }
    }

    /// The Помощник's «Внешний вид» (`nova_settings::assistant_look`).
    pub fn assistant_look(&self) -> &nova_settings::assistant_look::AssistantLook {
        &self.assistant_look
    }

    pub fn assistant_look_mut(&mut self) -> &mut nova_settings::assistant_look::AssistantLook {
        &mut self.assistant_look
    }

    /// Settings → Звуки: on, how loud, whether the pointer ticks, which
    /// event plays which sound.
    pub fn sounds(&self) -> &crate::chrome::sounds::SoundPrefs {
        &self.sounds
    }

    pub fn sounds_mut(&mut self) -> &mut crate::chrome::sounds::SoundPrefs {
        &mut self.sounds
    }

    pub fn desk_look(&self) -> crate::windows::desk_slide::Look {
        self.desk_look
    }

    pub fn set_desk_look(&mut self, look: crate::windows::desk_slide::Look) {
        self.desk_look = look;
    }
}

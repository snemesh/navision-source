// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Applying the settings to the running compositor: keyboard layouts and
//! the keymap, the theme, voice timing and the switches of the Settings
//! panel.

use crate::frame::clock::Redraw;
use super::*;

/// Human name and short badge for an xkb layout code.
pub fn layout_names(code: &str) -> (&'static str, String) {
    match code {
        "us" => ("English", "EN".into()),
        "ru" => ("Русский", "RU".into()),
        "ua" => ("Українська", "UA".into()),
        "de" => ("Deutsch", "DE".into()),
        "fr" => ("Français", "FR".into()),
        other => ("", other.to_uppercase()),
    }
}

/// The language an xkb layout code types (ISO 639-1, as a Mac or a
/// browser names it): the codes differ for English and Ukrainian.
fn layout_language(code: &str) -> &str {
    match code {
        "us" | "gb" => "en",
        "ua" => "uk",
        other => other,
    }
}

/// The first of the user's `layouts` (xkb codes) that types `lang` (ISO
/// 639, a region or script after it is passed over: «en-US»), if any.
pub fn layout_of_language(layouts: &[String], lang: &str) -> Option<usize> {
    let lang = lang.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    layouts.iter().position(|code| layout_language(code) == lang)
}

/// Applying settings to the running compositor.
impl crate::state::NovaState {
    /// Re-read the active xkb layout and update the top-bar badge.
    pub fn refresh_layout_label(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        let index = keyboard.with_xkb_state(self, |ctx| ctx.xkb().lock().unwrap().active_layout().0 as usize);
        let label = self.settings.layouts.get(index).map(|c| layout_names(c).1).unwrap_or_else(|| "EN".into());
        if label != self.shell.layout_label() {
            *self.shell.layout_label_mut() = label;
            self.frame.redraw(Redraw::Settings);
        }
    }

    pub fn next_layout(&mut self) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.with_xkb_state(self, |mut ctx| ctx.cycle_next_layout());
        }
        self.refresh_layout_label();
    }

    pub fn set_layout(&mut self, index: usize) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.with_xkb_state(self, |mut ctx| ctx.set_layout(smithay::input::keyboard::Layout(index as u32)));
        }
        self.refresh_layout_label();
    }

    /// Rebuild the keymap after the layout list or the switch shortcut changed.
    pub fn apply_keymap(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        let layouts = self.settings.xkb_layouts();
        let variants = self.settings.xkb_variants(self.mac_layout());
        let config = smithay::input::keyboard::XkbConfig {
            layout: &layouts,
            variant: &variants,
            options: Some(self.settings.switch.xkb_option().into()),
            ..Default::default()
        };
        if let Err(err) = keyboard.set_xkb_config(self, config) {
            tracing::warn!(?err, "cannot apply keyboard settings");
        }
        self.autolayout.keymap_changed();
        self.refresh_layout_label();
        // macOS mode or not: F6 is «Не беспокоить» or logind's sleep key.
        self.refresh_top_row();
    }

    /// Whether Mac variants apply (explicit choice, else an Apple keyboard is connected).
    pub fn mac_layout(&self) -> bool {
        self.settings.mac_layout.unwrap_or(self.input.apple_keyboard())
    }

    /// A keyboard was plugged in; Apple ones switch the automatic Mac layout on.
    pub fn keyboard_added(&mut self, name: &str) {
        let apple = name.starts_with("Apple") || name.contains("Magic Keyboard");
        if apple && !self.input.apple_keyboard() {
            tracing::info!(name, "Apple keyboard detected");
            self.input.set_apple_keyboard(true);
            if self.settings.mac_layout.is_none() {
                self.apply_keymap();
                self.frame.redraw(Redraw::Settings);
            }
            self.refresh_top_row();
        }
    }

    pub fn toggle_lang(&mut self, index: usize) {
        let Some((code, _)) = LANGS.get(index) else { return };
        self.settings.toggle_lang(code);
        self.settings.save();
        self.apply_keymap();
        self.frame.redraw(Redraw::Settings);
    }

    /// Change the `shortcuts` section, save it and put the new keymap in
    /// effect; `edit` gets the section and the number of desktops.
    pub fn edit_shortcuts(&mut self, edit: impl FnOnce(&mut crate::keyboard::keymap::Config, usize) -> Result<(), String>) {
        let desks = self.wm.desktop().workspace_count();
        if let Err(err) = edit(&mut self.settings.shortcuts, desks) {
            tracing::warn!(%err, "shortcut not changed");
            return;
        }
        self.settings.save();
        self.rebuild_keymap();
        tracing::info!("shortcuts changed");
    }

    /// Shortcuts from the settings: after they change, or the layout switch
    /// does (Super+Space moves the command bar to Alt+Space, the Помощник to Alt+Shift+Space).
    pub fn rebuild_keymap(&mut self) {
        let desks = self.wm.desktop().workspace_count();
        self.input.set_keymap(crate::keyboard::keymap::Keymap::new(&self.settings.shortcuts, desks, self.settings.super_space_switches()));
        self.frame.redraw(Redraw::Settings);
    }

    /// The layout switcher on or off, its double Shift too; `None` stays.
    pub fn set_autolayout(&mut self, auto: Option<bool>, double_shift: Option<bool>) {
        let s = &mut self.settings.autolayout;
        s.auto = auto.unwrap_or(s.auto);
        s.double_shift = double_shift.unwrap_or(s.double_shift);
        tracing::info!(auto = s.auto, double_shift = s.double_shift, "layout switcher changed");
        self.settings.save();
        self.frame.redraw(Redraw::Settings);
    }

    /// The user picks a theme (Settings, a control-socket client): the new
    /// one opens from the choice under the pointer, or from the middle.
    pub fn set_theme(&mut self, theme: ThemeChoice) {
        self.settings.theme = theme;
        self.settings.save();
        let origin = self.theme_click_origin();
        self.change_theme(Some(origin.unwrap_or_else(|| self.screen_middle())));
    }

    /// Re-evaluate light/dark (the "system" choice follows the clock): a
    /// theme the clock changes opens from the middle of the screen, slowly.
    pub fn apply_theme(&mut self) {
        self.change_theme(None);
    }

    /// Light or dark as the settings and the clock say; a change opens on
    /// screen from `origin` ([`crate::chrome::reveal`]).
    fn change_theme(&mut self, origin: Option<crate::chrome::reveal::Origin>) {
        let dark = self.settings.is_dark(nova_time::local_now().hour() as u32);
        let mode = if dark { nova_theme::Mode::Dark } else { nova_theme::Mode::Light };
        if mode != self.shell.mode() {
            self.reveal_theme(origin);
            self.shell.set_mode(mode);
            self.tray_rescale();
            self.media_rescale();
            self.frame.redraw(Redraw::Settings);
        }
        self.refresh_app_look();
    }

    /// The gesture machine follows the hold threshold and «без рук».
    pub fn apply_voice_timing(&mut self) {
        let timing = crate::dictation::gesture::Timing::new(self.settings.voice_hold_ms, self.settings.voice_hands_free);
        self.voice.gesture_mut().set_timing(timing);
    }

    /// Settings → Голосовой ввод → «Распознавание» (and `set_voice_input`):
    /// the next recording hears with `engine`; its key is the one shown.
    pub fn set_voice_engine(&mut self, engine: nova_voice::SttEngine) {
        self.settings.voice_engine = engine;
        self.settings.save();
        self.voice.set_engine(engine);
        tracing::info!(engine = engine.id(), "recognition engine changed");
        self.frame.redraw(Redraw::Settings);
    }

    /// Turn the switch `key` over; returns whether it is on now, when that
    /// is known here (a monitor's VRR is the monitor's to say).
    pub fn toggle_setting(&mut self, key: nova_shell_ui::SettingKey) -> Option<bool> {
        use nova_shell_ui::SettingKey::*;
        let flag = match key {
            StickyKeys | StickyShift5 | StickyLock | StickyShow | StickySound | SlowKeys | SlowSound | BounceKeys => return self.toggle_key_access(key),
            VoiceEnabled => {
                self.settings.voice_enabled = !self.settings.voice_enabled;
                if !self.settings.voice_enabled {
                    self.interrupt_gesture();
                    if self.voice.active() { self.voice_cancel(true); }
                }
                self.settings.save();
                self.frame.redraw(Redraw::Settings);
                return Some(self.settings.voice_enabled);
            }
            VoiceHandsFree => {
                self.settings.toggle_hands_free();
                self.apply_voice_timing();
                tracing::info!(on = self.settings.voice_hands_free, "dictation hands-free changed");
                self.settings.save();
                self.frame.redraw(Redraw::Settings);
                return Some(self.settings.voice_hands_free);
            }
            PointerAcceleration | TapToClick | TwoFingerClick | TypingRestsTrackpad => {
                let p = &mut self.settings.pointer;
                let flag = match key {
                    PointerAcceleration => &mut p.acceleration,
                    TapToClick => &mut p.tap_to_click,
                    TwoFingerClick => &mut p.two_finger_click,
                    _ => &mut p.typing_rests_trackpad,
                };
                *flag = !*flag;
                let on = *flag;
                self.settings.save();
                self.apply_pointer_prefs();
                self.frame.redraw(Redraw::Settings);
                return Some(on);
            }
            TermBlink => {
                self.toggle_terminal_blink();
                return self.settings.terminal().blink;
            }
            TermTyping => {
                self.toggle_terminal_typing();
                return self.settings.terminal().typing;
            }
            Vrr => {
                use crate::outputs::vrr::VrrPolicy;
                // On: for fullscreen windows; off from either on.
                let to = |m: &crate::outputs::control::Monitor| if m.vrr_policy == VrrPolicy::Never { VrrPolicy::Fullscreen } else { VrrPolicy::Never };
                self.settings_monitor_click(|m| Some(crate::outputs::control::Change::Vrr(to(m))));
                return None;
            }
            VrrAlways => {
                use crate::outputs::vrr::VrrPolicy;
                let to = |m: &crate::outputs::control::Monitor| if m.vrr_policy == VrrPolicy::Always { VrrPolicy::Fullscreen } else { VrrPolicy::Always };
                self.settings_monitor_click(|m| Some(crate::outputs::control::Change::Vrr(to(m))));
                return None;
            }
            ShotCopy => &mut self.settings.screenshots.copy,
            ShotThumbnail => &mut self.settings.screenshots.thumbnail,
            ShotEditor => &mut self.settings.screenshots.editor,
            ShotCursor => &mut self.settings.screenshots.cursor,
            RecCursor => &mut self.settings.recording.cursor,
            RecFrames => &mut self.settings.recording.frames,
            Solid => &mut self.settings.solid,
            Motion => &mut self.settings.motion,
            Dust => &mut self.settings.dust,
            Autotile => &mut self.settings.autotile,
            IsoSwap => &mut self.settings.iso_swap,
            NaturalScroll => &mut self.settings.natural_scroll,
            ClaudeSharedSessions => &mut self.settings.claude_shared_sessions,
            AutoLayout => &mut self.settings.autolayout.auto,
            AgentsSpeak => &mut self.settings.speech.agents,
            AgentNotices => {
                self.settings.agent_notices = !self.settings.agent_notices;
                self.settings.save();
                // Off: what shows goes at once.
                self.notices_setting();
                return Some(self.settings.agent_notices);
            }
            DoubleShift => &mut self.settings.autolayout.double_shift,
            Sounds => &mut self.settings.sounds_mut().on,
            SoundsHover => &mut self.settings.sounds_mut().hover,
            SoundsTyping => &mut self.settings.sounds_mut().typing,
            SoundsTypingOut => &mut self.settings.sounds_mut().typing_out,
            DockMagnify => {
                self.set_magnify(Some(!self.settings.magnify.on), None);
                return Some(self.settings.magnify.on);
            }
            MusicBar => {
                self.settings.music_bar = !self.settings.music_bar;
                self.settings.save();
                self.media_setting();
                return Some(self.settings.music_bar);
            }
            AppLook => {
                self.settings.app_look = !self.settings.app_look;
                self.settings.save();
                self.refresh_app_look();
                self.frame.redraw(Redraw::Settings);
                return Some(self.settings.app_look);
            }
            MacLayout => {
                self.settings.mac_layout = Some(!self.mac_layout());
                self.settings.save();
                self.apply_keymap();
                self.frame.redraw(Redraw::Settings);
                return Some(self.mac_layout());
            }
        };
        *flag = !*flag;
        let on = *flag;
        self.settings.save();
        self.frame.redraw(Redraw::Settings);
        Some(on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_has_a_name_and_a_badge() {
        assert_eq!(layout_names("ru"), ("Русский", "RU".to_string()));
        assert_eq!(layout_names("us"), ("English", "EN".to_string()));
        assert_eq!(layout_names("pl"), ("", "PL".to_string()), "an unknown one shows its code");
    }

    fn layouts(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn a_language_finds_the_layout_that_types_it() {
        let us_ru = layouts(&["us", "ru"]);
        assert_eq!(layout_of_language(&us_ru, "ru"), Some(1));
        assert_eq!(layout_of_language(&us_ru, "en"), Some(0), "English is «us» to xkb");
        assert_eq!(layout_of_language(&us_ru, "en-US"), Some(0), "a region is passed over");
        assert_eq!(layout_of_language(&us_ru, "RU"), Some(1));
        assert_eq!(layout_of_language(&layouts(&["us", "ua"]), "uk"), Some(1), "Ukrainian is «ua» to xkb");
        assert_eq!(layout_of_language(&layouts(&["us", "ru", "de", "fr"]), "fr"), Some(3));
    }

    #[test]
    fn a_language_the_user_has_no_layout_of_finds_none() {
        let us_ru = layouts(&["us", "ru"]);
        assert_eq!(layout_of_language(&us_ru, "uk"), None, "Ukrainian is not Russian");
        assert_eq!(layout_of_language(&us_ru, "de"), None);
        assert_eq!(layout_of_language(&us_ru, ""), None);
        assert_eq!(layout_of_language(&us_ru, "us"), None, "a language code, not xkb's");
    }

    #[test]
    fn every_offered_layout_has_its_language() {
        let all: Vec<String> = LANGS.iter().map(|(c, _)| c.to_string()).collect();
        for (i, lang) in ["en", "ru", "uk", "de", "fr"].into_iter().enumerate() {
            assert_eq!(layout_of_language(&all, lang), Some(i), "{lang}: {:?}", all[i]);
        }
    }
}

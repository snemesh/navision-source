// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Клавиатура: the languages, the layout now, the keys that
//! switch it, the smart switcher, Apple keyboards and key repeat with its
//! «Проверить»; and its page «Залипание и повторы».

use super::Page;
use crate::frame::clock::Redraw;
use crate::keyboard::access::{prefs::KeyPrefs, Out};
use nova_settings::{KeySlider, SettingKey};
use crate::settings::{layout_names, LayoutSwitch, LANGS};
use crate::state::NovaState;
use nova_shell_ui::settings::{KeyboardAction, KeyboardModel};
use nova_settings::SectionModel;

pub(super) struct Keyboard;

impl Page for Keyboard {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        let s = &state.settings;
        let layouts: Vec<(String, String)> = s
            .layouts()
            .iter()
            .map(|c| {
                let (name, badge) = layout_names(c);
                (name.to_owned(), badge)
            })
            .collect();
        let active_layout = layouts.iter().position(|(_, b)| *b == state.shell.layout_label()).unwrap_or(0);
        let langs = LANGS.iter().map(|(code, _)| (layout_names(code).0.to_owned(), s.layouts().iter().any(|c| c == code))).collect();
        KeyboardModel {
            layouts,
            active_layout,
            switches: LayoutSwitch::ALL.iter().map(|s| s.label().to_owned()).collect(),
            langs,
            switch: s.switch().index(),
            mac_layout: state.mac_layout(),
            iso_swap: s.iso_swap(),
            auto_layout: s.autolayout().auto,
            double_shift: s.autolayout().double_shift,
            repeat_rate: s.keys().repeat_rate,
            repeat_delay: s.keys().repeat_delay,
            try_field: state.input.access().try_field.view(),
        }
        .into()
    }

    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.input.access_mut().try_field.focus(false);
    }
}

/// «Залипание и повторы»: the switches and sliders of how presses count.
pub(super) struct KeyAccess;

impl Page for KeyAccess {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        state.key_prefs().access.clone().into()
    }
}

/// A key of the Settings app for «Проверить», while the page shows: whether it took it.
pub(crate) fn try_key(state: &mut NovaState, key: nova_settings::PressKey) -> bool {
    if !state.settings_shows(nova_shell_ui::SectionId::Keyboard) {
        return false;
    }
    let took = state.input.access_mut().try_field.key(key);
    if took {
        state.frame.redraw(crate::frame::clock::Redraw::Settings);
    }
    took
}

pub(super) fn act(state: &mut NovaState, a: KeyboardAction) {
    match a {
        KeyboardAction::Layout(i) => state.set_layout(i),
        KeyboardAction::Switch(i) => {
            state.settings.set_switch(LayoutSwitch::ALL[i.min(LayoutSwitch::ALL.len() - 1)]);
            state.settings.save();
            state.apply_keymap();
            state.rebuild_keymap();
        }
        KeyboardAction::Lang(i) => state.toggle_lang(i),
        KeyboardAction::TryFocus => state.input.access_mut().try_field.focus(true),
    }
}

impl NovaState {
    /// A switch of «Залипание и повторы» turned over: whether it is on now
    /// (`None`: `key` is not one of them).
    pub(crate) fn toggle_key_access(&mut self, key: SettingKey) -> Option<bool> {
        let flag = self.settings.keys_mut().switch_mut(key)?;
        *flag = !*flag;
        let on = *flag;
        tracing::info!(?key, on, "keyboard: key access switch");
        self.settings.save();
        // What a switch gone off kept lets go.
        let keys = self.input.access_mut().settings_changed(self.settings.keys());
        let time = self.input_now();
        self.access_out(Out { keys, ..Default::default() }, time);
        self.frame.redraw(Redraw::Settings);
        Some(on)
    }

    /// A slider of the keyboard's pages at `place` along its track: in
    /// effect at once, saved when it is let go ([`Self::key_slide_end`]).
    pub(crate) fn key_slide(&mut self, k: KeySlider, place: f32) {
        let value = k.value_at(place);
        if self.settings.keys().value(k) == value {
            return;
        }
        self.settings.keys_mut().set(k, value);
        if matches!(k, KeySlider::RepeatRate | KeySlider::RepeatDelay) {
            self.apply_key_repeat();
        }
        self.frame.redraw(Redraw::Settings);
    }

    pub(crate) fn key_slide_end(&mut self) {
        self.settings.save();
        tracing::info!(prefs = ?self.settings.keys(), "keyboard: key settings changed");
    }

    /// Clients repeat held keys as Settings say (and the layout switcher
    /// counts a key held once it repeats).
    pub(crate) fn apply_key_repeat(&mut self) {
        let (rate, delay) = self.settings.keys().repeat();
        self.autolayout.set_repeat_delay(delay as u32);
        if let Some(k) = self.seat.get_keyboard() {
            k.change_repeat_info(rate, delay);
        }
    }

    /// The key settings in effect.
    pub(crate) fn key_prefs(&self) -> &KeyPrefs {
        self.settings.keys()
    }
}

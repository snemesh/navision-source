// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings on the compositor's side: the window opening, closing and
//! changing section, and for each section ([`nova_shell_ui::SECTIONS`]) a
//! module with the model its page is drawn from — built only while that
//! section shows — and what its own controls do.
//!
//! A new section is a module here beside its `nova-shell-ui` one, and an
//! arm in [`page`] and in [`NovaState::settings_action`]: both `match`es
//! name every section, so one forgotten does not build.

pub(crate) mod accounts;
mod appearance;
mod assistant;
mod context;
pub(crate) use assistant::look as assistant_look;
#[path = "assistant_look.rs"]
mod look_data;
pub(crate) mod bluetooth;
mod mouse;
pub(crate) mod pages;
mod dock;
pub(crate) mod keyboard;
mod monitors;
mod folder_pick;
mod screenshots;
mod shortcuts;
pub(crate) mod sounds;
mod speech;
mod terminal;
mod voice;
mod wallpaper;
mod wifi;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_shell_ui::{Action, SectionId, SectionModel, SettingsAction};
use nova_system::SystemState;

/// What the compositor keeps for one section of Settings.
trait Page: Sync {
    /// The model of its page, made from the state when a frame needs it;
    /// `system` is what nova-sysd says, as the frame has it already.
    fn model(&self, state: &NovaState, system: &SystemState) -> SectionModel;
    /// It came up: it may start asking for what it shows.
    fn shown(&self, _state: &mut NovaState) {}
    /// It goes away; `closing` when Settings closes, not when another
    /// section comes up.
    fn left(&self, _state: &mut NovaState, _closing: bool) {}
}

/// Отчёт о системе: what the report job holds ([`crate::system::report_job`]).
struct Report;

// Dispatcher forms are app-owned, talking directly to agentd on their worker.
struct Dispatcher;
impl Page for Dispatcher {
    fn model(&self, _: &NovaState, _: &SystemState) -> SectionModel {
        nova_settings::dispatcher::DispatcherModel::default().into()
    }
}

// Телефон is app-owned too: the Settings window asks the phone authority and writes the access file on its worker.
struct Phone;
impl Page for Phone {
    fn model(&self, _: &NovaState, _: &SystemState) -> SectionModel {
        nova_settings::phone::PhoneModel::default().into()
    }
}

impl Page for Report {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        state.system.report().model()
    }
    /// What runs here, read the first time it shows.
    fn shown(&self, state: &mut NovaState) {
        crate::system::report_job::look(state);
    }
}

/// Фокус: the mode `settings.json` keeps, as the control centre reads it;
/// a mode chosen on the page is set as its sheet sets it (`settings_action`).
/// Here, not a module of its own, while the page is this small: a module
/// naming `NovaState` is one more of `state::tests::the_whole_state_does_not_grow`.
struct Focus;

impl Page for Focus {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        nova_settings::FocusModel { mode: state.settings.focus_mode() }.into()
    }
}

/// Питание: the power profile, the watts and the batteries as `nova-sysd`
/// reads them. While the page shows it holds the service and its meter, as
/// the control centre does (the meter stops when neither shows it); its
/// segments are the shared `SettingsAction::System`.
struct Power;

impl Page for Power {
    fn model(&self, _state: &NovaState, system: &SystemState) -> SectionModel {
        let mut batteries: Vec<_> = system.batteries.ready().cloned().unwrap_or_default();
        // The computer's own battery first, then its devices' in their order.
        batteries.sort_by_key(|b| !b.system);
        nova_settings::PowerModel {
            profile: system.profile.ready().copied(),
            profiles: nova_settings::Known::of(&system.profile),
            meter: nova_settings::Known::of(&system.draw),
            watts: system.draw.ready().and_then(|d| d.watts),
            batteries,
        }
        .into()
    }
    fn shown(&self, state: &mut NovaState) {
        state.system_hold(crate::system::Holder::Power, true);
        state.system_set(nova_system::Change::Metering(true));
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        // A service already gone has no meter to stop; the control centre open keeps it.
        if state.system.running() && !state.shell.control().as_ref().is_some_and(|c| c.is_open()) {
            state.system_set(nova_system::Change::Metering(false));
        }
        state.system_hold(crate::system::Holder::Power, false);
    }
}

/// Each section's [`Page`].
fn page(id: SectionId) -> &'static dyn Page {
    match id {
        SectionId::Appearance => &appearance::Appearance,
        SectionId::Wallpaper => &wallpaper::Wallpaper,
        SectionId::Dock => &dock::Dock,
        SectionId::Mouse => &mouse::Mouse,
        SectionId::Wifi => &wifi::Wifi,
        SectionId::Bluetooth => &bluetooth::Bluetooth,
        SectionId::Keyboard => &keyboard::Keyboard,
        SectionId::Shortcuts => &shortcuts::Shortcuts,
        SectionId::KeyAccess => &keyboard::KeyAccess,
        SectionId::Assistant => &assistant::Assistant,
        SectionId::Voice => &voice::Voice,
        SectionId::Speech => &speech::Speech,
        SectionId::Screenshots => &screenshots::Screenshots,
        SectionId::Monitors => &monitors::Monitors,
        SectionId::Terminal => &terminal::Terminal,
        SectionId::Sounds => &sounds::Sounds,
        SectionId::Accounts => &accounts::Accounts,
        SectionId::Agents => &accounts::Agents,
        SectionId::Roles => &assistant::Roles,
        SectionId::Limits => &assistant::Limits,
        SectionId::Behavior => &assistant::Behavior,
        SectionId::Security => &assistant::Security,
        SectionId::Summary => &assistant::Summary,
        SectionId::AssistantLook => &assistant_look::AssistantLook,
        SectionId::Report => &Report,
        SectionId::Focus => &Focus,
        SectionId::Power => &Power,
        SectionId::Context => &context::Context,
        SectionId::Dispatcher => &Dispatcher,
        SectionId::Phone => &Phone,
    }
}

/// Section `id` comes up in the Settings app: it may start asking for what
/// it shows.
pub fn app_shown(state: &mut NovaState, id: SectionId) {
    page(id).shown(state);
}

/// Section `id` goes away in the Settings app; another app still showing
/// it keeps it.
pub fn app_left(state: &mut NovaState, id: SectionId) {
    if !state.settings_shows(id) {
        page(id).left(state, true);
    }
}

/// The model of section `id`'s page, open or not: what the Settings app asks for.
pub fn section_model(state: &NovaState, system: &SystemState, id: SectionId) -> SectionModel {
    page(id).model(state, system)
}

impl NovaState {
    /// What a control of Settings does, sent by the Settings app (or a
    /// click on the dock's gear, the control centre, the command bar).
    pub fn settings_action(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::Open => self.open_settings(),
            SettingsAction::OpenAt(i) => self.open_settings_at(i),
            // The app's own: it closes its window and changes its section.
            SettingsAction::Close | SettingsAction::Section(_) => {}
            SettingsAction::Toggle(key) => {
                let on = self.toggle_setting(key);
                self.switch_sound(on);
            }
            SettingsAction::Set(key, value) => self.slider_hold(key, value),
            SettingsAction::Let(key) => self.slider_let(key),
            SettingsAction::System(change) => self.control_click(Action::System(change)),
            SettingsAction::JoinNetwork(ssid) => self.control_click(Action::JoinNetwork(ssid)),
            SettingsAction::JoinHidden => self.control_click(Action::JoinHidden),
            SettingsAction::Key(press) => self.app_field_key(press),
            // The app follows the file.
            SettingsAction::Zoom(app_id, zoom) => {
                self.settings.set_zoom(&app_id, zoom);
                self.settings.save();
            }
            SettingsAction::Appearance(a) => appearance::act(self, a),
            SettingsAction::Wallpaper(a) => wallpaper::act(self, a),
            SettingsAction::Dock(a) => dock::act(self, a),
            SettingsAction::Wifi(a) => wifi::act(self, a),
            SettingsAction::Bluetooth(a) => bluetooth::act(self, a),
            SettingsAction::Keyboard(a) => keyboard::act(self, a),
            SettingsAction::Assistant(a) => assistant::act(self, a),
            SettingsAction::Voice(a) => voice::act(self, a),
            SettingsAction::Speech(a) => {
                bluetooth::typing(self, &a);
                self.speech_action(a)
            }
            SettingsAction::Screenshots(a) => screenshots::act(self, a),
            SettingsAction::Monitors(a) => monitors::act(self, a),
            SettingsAction::Terminal(a) => terminal::act(self, a),
            SettingsAction::Sounds(a) => sounds::act(self, a),
            SettingsAction::Accounts(a) => accounts::act(self, a),
            SettingsAction::Agents(a) => accounts::agents(self, a),
            SettingsAction::Roles(a) => assistant::roles(self, a),
            SettingsAction::AssistantLook(a) => assistant_look::act(self, a),
            SettingsAction::Report(a) => crate::system::report_job::act(self, a),
            SettingsAction::Focus(nova_settings::FocusAction::Mode(mode)) => self.set_focus(mode),
            SettingsAction::Context(a) => context::act(self, a),
            // Like navigation, these controls belong to the Settings application.
            SettingsAction::Dispatcher(_) => {},
            SettingsAction::Phone(_) => {},
        }
        self.frame.redraw(Redraw::Settings);
    }

    /// Settings at the section last asked for (the dock's gear).
    pub fn open_settings(&mut self) {
        self.open_settings_at(self.shell.settings_section());
    }

    /// Settings at section `i`, the control centre and a popover making
    /// way for it; when the app cannot start, the user is told.
    pub(crate) fn open_settings_at(&mut self, i: usize) {
        if let Err(why) = self.open_settings_app(SectionId::at(i)) {
            tracing::warn!(%why, "settings: not opened");
            self.toast(why);
        }
    }

    /// The Settings app (`nova-settings`, beside the compositor) at
    /// `section`: a window already open takes the launch and shows the
    /// section. A section of the Помощник's own window (and the old key of
    /// its page in Settings) opens that window: the app knows it by the key.
    /// Why not, when it is not there.
    fn open_settings_app(&mut self, section: SectionId) -> Result<(), String> {
        self.close_control();
        self.close_pop();
        // The dock's gear opens Settings where they were left: not the Помощник's window.
        if nova_shell_ui::settings::window_of(section) == nova_shell_ui::settings::Window::System {
            self.shell.set_settings_section(section.index());
        }
        let app = nova_launch::sibling("nova-settings");
        if !app.is_absolute() {
            return Err("Настройки не установлены: рядом с Navision нет программы nova-settings".into());
        }
        let argv = vec![app.into_os_string(), section.key().into()];
        self.launch_entry(nova_apps::DockEntry::Settings, &argv, true, crate::state::OWN_SCOPE);
        Ok(())
    }

    /// Settings at the section a client names by its key (`speech`,
    /// `wifi`, …; none: the last asked for), or why not.
    pub(crate) fn open_settings_named(&mut self, section: Option<&str>) -> Result<(), String> {
        let i = match section {
            None => self.shell.settings_section(),
            Some(key) => section_named(key)?,
        };
        self.open_settings_app(SectionId::at(i))
    }
}

/// The section a client names by its `nova_shell_ui::Section::key`, or
/// why not, with the keys there are.
fn section_named(key: &str) -> Result<usize, String> {
    SectionId::by_key(key).map(SectionId::index).ok_or_else(|| {
        let keys: Vec<&str> = SectionId::ALL.iter().map(|s| s.key()).collect();
        format!("no settings section {key}: {}", keys.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_opens_by_its_key_and_a_stranger_is_told_the_keys() {
        for &id in SectionId::ALL {
            assert_eq!(section_named(id.key()), Ok(id.index()));
        }
        let err = section_named("notifications").unwrap_err();
        assert!(err.contains("notifications") && err.contains("wifi") && err.contains("terminal"), "{err}");
    }

    #[test]
    fn the_names_clients_used_before_still_open_their_sections() {
        use nova_shell_ui::settings_section as s;
        for (key, at) in [("speech", s::SPEECH), ("voice", s::VOICE), ("assistant", s::ASSISTANT), ("shortcuts", s::SHORTCUTS), ("keyboard", s::KEYBOARD), ("dock", s::DOCK)] {
            assert_eq!(section_named(key), Ok(at), "{key}");
        }
    }
}

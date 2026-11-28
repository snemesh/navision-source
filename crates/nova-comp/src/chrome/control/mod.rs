// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre: open or closed, where the keyboard is in it, and what
//! its clicks, keys and sliders do. What it shows of the system comes from
//! `nova-sysd` ([`crate::system`]): opening holds the service, closing lets
//! it go. The keyboard follows the kit: the first arrow shows the ring, the
//! arrows move it between tiles, Enter acts on a tile or steps into it, Esc
//! steps out and then closes.

mod keys;
mod motion;

pub use keys::ControlKey;
use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_shell_ui::{sheet_items, Action, Arrow, ControlLive, ControlMotion, ControlRing, ControlSheet, ControlTile, ControlView, FocusMode, RoundButton, SheetView, SliderKey, SystemChange};
use nova_system::Part;
/// A slider moves this much per arrow (the kit's 1/20).
const NUDGE: i16 = 5;

/// The control centre, open or on its way out.
pub struct Control {
    /// Where the keyboard is; `None` until an arrow is pressed.
    ring: Option<ControlRing>,
    /// The sheet over the tiles, and where the keyboard is on it.
    sheet: Option<SheetView>,
    /// Its shape, content and sheet in motion on the frame clock
    /// ([`ControlLive`], the same a Remote Navision client runs; [`motion`]).
    live: ControlLive,
}

impl Control {
    pub fn ring(&self) -> Option<ControlRing> {
        self.ring
    }

    /// The sheet open over the control centre, if any.
    pub fn sheet(&self) -> Option<SheetView> {
        self.sheet
    }

    pub fn motion(&self) -> &ControlMotion {
        self.live.motion()
    }

    pub fn is_open(&self) -> bool {
        self.live.is_open()
    }
}
fn slide_change(slider: SliderKey, value: u8) -> Option<SystemChange> {
    match slider {
        SliderKey::Volume => Some(SystemChange::Volume(value)),
        SliderKey::Brightness => Some(SystemChange::Brightness(value)),
        SliderKey::Stream(id) => Some(SystemChange::StreamVolume { id, volume: value }),
        SliderKey::Transparency | SliderKey::Blur | SliderKey::MusicPosition | SliderKey::MusicVolume | SliderKey::SpeechSpeed | SliderKey::PointerSpeed | SliderKey::ScrollSpeed | SliderKey::DockMagnify
        | SliderKey::SoundsVolume
        | SliderKey::ChatTextSize
        | SliderKey::Key(_) => None,
    }
}

impl NovaState {
    /// It grows out of the right pill; one on its way out turns back from where it is.
    pub fn open_control(&mut self) {
        if self.shell.control().as_ref().is_some_and(Control::is_open) {
            return;
        }
        self.close_power();
        self.close_window_menu();
        self.close_pop();
        let live = match self.shell.control_mut().take() {
            Some(mut closing) => {
                let (_, panel) = self.control_rects();
                closing.live.reopen(panel);
                closing.live
            }
            None => self.control_opening(),
        };
        *self.shell.control_mut() = Some(Control { ring: None, sheet: None, live });
        self.system_hold(crate::system::Holder::Control, true);
        // The battery line shows the watts: measured only while it is open.
        self.system_set(SystemChange::Metering(true));
        self.frame.redraw(Redraw::Control);
        self.control_tick(std::time::Instant::now());
    }

    /// Its content goes first, then it goes back into the pill; with less motion it dissolves.
    pub fn close_control(&mut self) {
        let (pill, _) = self.control_rects();
        let Some(control) = self.shell.control_mut().as_mut().filter(|c| c.is_open()) else { return };
        control.sheet = None;
        control.ring = None;
        control.live.close(pill);
        self.wifi_page();
        // A service already gone has no meter to stop; Settings → Питание showing keeps it.
        if self.system.running() && !self.settings_shows(nova_shell_ui::SectionId::Power) {
            self.system_set(SystemChange::Metering(false));
        }
        self.system_hold(crate::system::Holder::Control, false);
        self.frame.redraw(Redraw::Control);
        self.control_tick(std::time::Instant::now());
    }

    pub fn toggle_control(&mut self) {
        if self.shell.control().as_ref().is_some_and(Control::is_open) { self.close_control() } else { self.open_control() }
    }

    /// The clicks of the control centre ([`crate::chrome::clicks`] hands them over;
    /// its sliders go the way of every slider, [`Self::begin_slide`]).
    pub fn control_click(&mut self, action: Action) {
        match action {
            Action::ToggleControl => self.toggle_control(),
            Action::CloseControl => self.close_control(),
            Action::System(change) => self.system_set(change),
            Action::Focus(mode) => self.set_focus(mode),
            Action::Round(button) => self.round_button(button),
            // The top bar's Wi‑Fi and sound open the control centre on their sheet.
            Action::OpenSheet(kind) => {
                self.open_control();
                self.open_sheet(kind);
            }
            Action::CloseSheet => self.close_sheet(),
            // Joining is crate::system::wifi_join's.
            Action::JoinNetwork(ssid) => self.join_network(&ssid),
            Action::JoinHidden => self.join_hidden(),
            _ => {}
        }
    }

    /// The sheet grows out of its tile, the width leading.
    fn open_sheet(&mut self, kind: ControlSheet) {
        let (tile, to) = self.sheet_rects(kind);
        // A Remote Navision client that draws it grows its sheets itself.
        let motion = self.settings.motion() && !self.client_draws(nova_remote_protocol::scene::local::Part::Control);
        if let Some(control) = self.shell.control_mut().as_mut().filter(|c| c.is_open()) {
            // Звук's other side (its «Выход | Вход» in the head) takes the
            // sheet's place: no growing out of the tile again, the keyboard
            // stays on the switch between them.
            let ring = control.sheet.and_then(|s| s.ring);
            if control.sheet.is_some_and(|s| s.kind.tile() == kind.tile()) && control.live.switch_sheet(kind) {
                control.sheet = Some(SheetView { kind, ring });
            } else {
                control.sheet = Some(SheetView { kind, ring: None });
                control.live.open_sheet(kind, tile, to, motion);
            }
            self.frame.redraw(Redraw::Control);
            self.control_tick(std::time::Instant::now());
        }
        self.wifi_page();
    }

    /// The sheet goes; the keyboard, if it was on it, is back on its tile.
    fn close_sheet(&mut self) {
        // A Remote Navision client that draws it grows its sheets itself.
        let motion = self.settings.motion() && !self.client_draws(nova_remote_protocol::scene::local::Part::Control);
        if let Some(control) = self.shell.control_mut().as_mut() {
            if let Some(sheet) = control.sheet.take() {
                if sheet.ring.is_some() || control.ring.is_some() {
                    control.ring = Some(ControlRing::Tile(sheet.kind.tile()));
                }
                control.live.close_sheet(motion);
                self.frame.redraw(Redraw::Control);
                self.control_tick(std::time::Instant::now());
            }
        }
        self.wifi_page();
    }

    /// What the control centre shows now of `system`, for the sheets' items.
    fn control_view<'a>(&'a self, system: &'a nova_system::SystemState) -> Option<ControlView<'a>> {
        let c = self.shell.control().as_ref()?;
        Some(ControlView {
            system,
            focus: self.settings.focus_mode(),
            night: self.settings.night(),
            autonomy: self.settings.autonomy(),
            screens: self.screens(),
            ring: c.ring,
            sliding: self.shell.sliding(),
            sheet: c.sheet,
            pose: Some(c.live.motion().pose()),
        })
    }

    /// A control centre slider moved to `value` (0 to 1) under the pointer.
    pub fn control_slide(&mut self, slider: SliderKey, value: f32) {
        let percent = (value.clamp(0.0, 1.0) * 100.0).round() as u8;
        let state = self.system_view();
        let now = match slider {
            SliderKey::Volume => state.sound.ready().map(|s| s.volume),
            SliderKey::Stream(id) => state.sound.ready().and_then(|s| s.streams.iter().find(|p| p.id == id)).map(|p| p.volume),
            _ => state.brightness.ready().map(|b| b.percent),
        };
        if now != Some(percent) {
            if let Some(change) = slide_change(slider, percent) {
                // A drag keeps a software brightness when it ends ([`crate::chrome::appearance`]).
                self.system_set_saving(change, false);
            }
        }
    }

    /// The icons of the programs Звук lists, looked for once each
    /// ([`crate::programs::names`]) while the control centre is open.
    pub(crate) fn stream_looks(&mut self) {
        if !self.shell.control().as_ref().is_some_and(Control::is_open) {
            return;
        }
        let Some(sound) = self.system.state().sound.ready() else { return };
        let icons: Vec<String> = sound.streams.iter().map(|p| p.icon.clone()).filter(|i| !i.is_empty()).collect();
        for icon in icons {
            self.want_look(&icon);
        }
    }

    pub fn set_focus(&mut self, mode: Option<FocusMode>) {
        self.settings.set_focus_mode(mode);
        self.settings.save();
        // A mode on hides the Помощник's banners that need nothing of the person.
        self.notices_setting();
        self.frame.redraw(Redraw::Control);
    }

    /// The night mode's warm layer ([`crate::chrome::night`]).
    pub fn set_night(&mut self, on: bool) {
        self.settings.set_night(on);
        self.settings.save();
        self.night_to(on);
        self.frame.redraw(Redraw::Control);
    }

    /// The game mode, for its button.
    pub fn game_view(&self) -> nova_shell_ui::GameView {
        nova_shell_ui::GameView { installed: self.game.installed(), on: self.game.on(), shown: self.game.shown() }
    }

    /// Monitors connected, for the second-screen button.
    pub fn screens(&self) -> usize {
        self.wm.desktop().outputs().len()
    }

    fn round_button(&mut self, button: RoundButton) {
        match button {
            _ if !button.works(self.screens(), self.game_view()) => {}
            RoundButton::Night => self.set_night(!self.settings.night()),
            RoundButton::Game => self.game_toggle(),
            RoundButton::SecondScreen => self.open_settings_at(nova_shell_ui::settings_section::MONITORS),
            RoundButton::Appearance => self.open_settings_at(nova_shell_ui::settings_section::APPEARANCE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_change_their_own_part() {
        assert_eq!(slide_change(SliderKey::Volume, 40), Some(SystemChange::Volume(40)));
        assert_eq!(slide_change(SliderKey::Stream(90), 100), Some(SystemChange::StreamVolume { id: 90, volume: 100 }), "a program's own volume");
        assert_eq!(slide_change(SliderKey::Brightness, 70), Some(SystemChange::Brightness(70)));
        assert_eq!(slide_change(SliderKey::Blur, 70), None, "the glass is Settings'");
    }
}

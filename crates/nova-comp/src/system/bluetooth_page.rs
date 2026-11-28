// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Bluetooth while it shows: `nova-sysd` is held and searches
//! for devices nearby, as macOS does while its Bluetooth pane is open. Once
//! the section hides (another section, Settings closed) the search stops
//! and the hold goes: nothing searches the air while no one looks.

use crate::{state::NovaState, system::Holder};
use nova_system::Change;

impl NovaState {
    /// Call whenever Settings opens, closes or changes section.
    pub fn bluetooth_page(&mut self) {
        let shows = self.settings_shows(nova_shell_ui::SectionId::Bluetooth);
        if shows == self.system.bluetooth_page {
            return;
        }
        self.system.bluetooth_page = shows;
        if shows {
            self.system_hold(Holder::Bluetooth, true);
            self.system_set(Change::Discover(true));
        } else {
            self.system_set(Change::Discover(false));
            self.system_hold(Holder::Bluetooth, false);
        }
    }
}

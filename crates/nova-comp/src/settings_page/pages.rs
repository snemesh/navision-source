// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Settings sections that hold `nova-sysd` and search while they show:
//! Bluetooth for devices ([`crate::system::bluetooth_page`]), Wi‑Fi for networks
//! ([`crate::system::wifi_join`]) — in the panel or in the Settings app. One
//! call whenever Settings opens, closes or changes section, there or in the
//! app; the user's folders the screenshots offer are read again.

use crate::state::NovaState;

impl NovaState {
    /// Whether Settings show `section`: the Settings app watches it over
    /// the socket.
    pub fn settings_shows(&self, section: nova_shell_ui::SectionId) -> bool {
        self.ipc_watching(section)
    }

    pub fn settings_pages(&mut self) {
        self.bluetooth_page();
        self.wifi_page();
        // «Снимки экрана» names the user's folders.
        if self.settings_shows(nova_shell_ui::SectionId::Screenshots) {
            crate::screen::shot::files::reread_user_dirs();
        }
    }
}

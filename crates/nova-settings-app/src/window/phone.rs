// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Narrow bridge from the Settings window to its Телефон page (`crate::phone`): shown, pressed, answered, and the
//! frame due while the QR's minutes run.
use super::SettingsWindow;
use nova_app::Waker;
use nova_ipc::{SectionId, SectionModel};
use nova_settings::phone::PhoneAction;

impl SettingsWindow {
    pub fn with_phone(mut self, wake: Waker) -> Self {
        self.phone = Some(crate::phone::Local::new(wake));
        self.phone_shown();
        self
    }
    fn phone_model(&mut self) {
        if let (SectionId::Phone, Some(local)) = (self.nav.section(), &self.phone) {
            self.model = Some(SectionModel::Phone(local.page.model(crate::phone::unix_now())));
        }
    }
    pub(super) fn phone_shown(&mut self) {
        if self.nav.section() != SectionId::Phone { return; }
        if let Some(local) = &mut self.phone { local.page.shown(); local.flush(); }
        self.phone_model();
    }
    pub(super) fn phone_action(&mut self, action: PhoneAction) {
        if let Some(local) = &mut self.phone { local.page.action(action); local.flush(); }
        self.phone_model();
    }
    pub(super) fn phone_pump(&mut self) {
        if self.phone.as_mut().is_some_and(|l| l.pump()) { self.phone_model(); }
    }
    /// Before a frame: the QR's time left as of now.
    pub(super) fn phone_frame(&mut self) { self.phone_model(); }
    /// The next frame the QR's countdown needs, while the page shows.
    pub(super) fn phone_wake_at(&self) -> Option<std::time::Instant> {
        if self.nav.section() != SectionId::Phone { return None; }
        self.phone.as_ref()?.page.wake_at(std::time::SystemTime::now())
    }
    /// The page is the window's own: the compositor's (empty) model of it is not taken.
    pub(super) fn phone_owned(&self) -> bool { self.nav.section() == SectionId::Phone && self.phone.is_some() }
}

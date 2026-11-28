// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Removing a program: its package goes to `nova-sysd`, whose package
//! source runs apt, snap or flatpak through `nova-sudo` (NovaOS's polkit
//! agent asks for the password), and tells how far along it is. The service stays while the
//! removal runs; when it is over the user hears how it went and
//! «Программы» is read again.

use crate::frame::clock::Redraw;
use crate::{programs::apps::AppEntry, state::NovaState};

/// A removal under way.
pub struct Removing {
    /// Its change in `nova-sysd`.
    pub id: u64,
    /// The program, as «Программы» names it.
    pub name: String,
}

impl NovaState {
    /// Starts removing `app` with the manager of its package. Refused for a
    /// program that is no package's, and while another removal runs.
    pub fn remove_app(&mut self, app: &AppEntry) -> Result<(), String> {
        let package = app.package.clone().ok_or_else(|| format!("«{}» установлена не из пакета: удалять нечего", app.name))?;
        if let Some(r) = &self.shell.manage().removing {
            return Err(format!("Сейчас удаляется «{}»: подождите, пока она удалится", r.name));
        }
        tracing::info!(app = %app.name, %package, "removing a program");
        let id = self.system_remove(package);
        self.shell.manage_mut().removing = Some(Removing { id, name: app.name.clone() });
        self.frame.redraw(Redraw::Apps);
        // A service that cannot start fails the change at once.
        self.system_events();
        Ok(())
    }

    /// `nova-sysd` made removal `id`, or `error` says why not.
    pub(crate) fn removal_done(&mut self, id: u64, error: Option<String>) {
        let Some(removing) = self.shell.manage_mut().removing.take_if(|r| r.id == id) else { return };
        match error {
            None => self.toast(format!("«{}» удалена", removing.name)),
            Some(err) => self.toast(format!("Не удалось удалить «{}»: {err}", removing.name)),
        }
        self.scan_apps();
        self.frame.redraw(Redraw::Apps);
    }
}

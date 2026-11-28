// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Managing programs for «Программы» (the app `nova-programs`): hiding and
//! showing programs by the user's rules ([`crate::programs::apps::rules`]), listing
//! hidden ones too, removals ([`remove`], through `nova-sysd`), and telling
//! the app when any of it changed, its window sized to its rows.

use crate::frame::clock::Redraw;

mod remove;

use crate::{
    programs::apps::store::{AppRules, JsonFile},
    state::NovaState,
};

pub use remove::Removing;

pub struct Manage {
    rules: AppRules,
    /// «Программы» lists hidden programs too.
    show_hidden: bool,
    removing: Option<Removing>,
    /// What subscribers were last told of the programs ([`NovaState::programs_look`]).
    told: u64,
}

impl Manage {
    /// The user's rules of what «Программы» hides.
    pub fn rules(&self) -> &AppRules {
        &self.rules
    }

    pub fn rules_mut(&mut self) -> &mut AppRules {
        &mut self.rules
    }

    /// «Показать скрытые» is on.
    pub fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    pub fn set_show_hidden(&mut self, on: bool) {
        self.show_hidden = on;
    }

    pub fn new() -> Self {
        Self { rules: AppRules::new(Box::new(JsonFile::new())), show_hidden: false, removing: None, told: 0 }
    }
}

impl NovaState {
    /// The removal under way, as «Программы» shows it.
    pub fn removal_info(&self) -> Option<nova_ipc::RemovalInfo> {
        let percent = self.system.state().packages.ready().and_then(|p| p.removal.as_ref()).and_then(|r| r.percent);
        self.shell.manage().removing.as_ref().map(|r| nova_ipc::RemovalInfo { name: r.name.clone(), percent })
    }

    /// What «Программы» shows of the programs, in a number: their files and
    /// whether each is hidden, hidden ones shown or not, a removal and how
    /// far along.
    fn programs_look(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for a in self.shell.apps() {
            (&a.id, a.hidden).hash(&mut h);
        }
        self.shell.manage().show_hidden.hash(&mut h);
        self.removal_info().map(|r| (r.name, r.percent)).hash(&mut h);
        h.finish()
    }

    /// After a wake: when what «Programs» shows changed, subscribers hear
    /// [`nova_ipc::Event::AppsChanged`] and its window takes the size of
    /// its rows ([`nova_shell_ui::launcher_rect`]).
    pub fn programs_tick(&mut self) {
        let look = self.programs_look();
        if look == self.shell.manage().told {
            return;
        }
        self.shell.manage_mut().told = look;
        self.ipc_push(nova_ipc::Event::AppsChanged, true, None);
        self.programs_frame();
    }

    /// The «Программы» window's frame for the programs it shows, where the
    /// panel stood; none when it is not open.
    pub fn programs_frame(&mut self) {
        let Some(id) = self.wm.desktop().all_windows().find(|id| self.wm.app_id(*id) == "nova-programs") else { return };
        let Some(output) = self.wm.desktop().window(id).map(|w| w.output) else { return };
        let s = self.wm.screen(output);
        let manage = &self.shell.manage();
        let shown = self.shell.apps().iter().filter(|a| manage.show_hidden || !a.hidden).count();
        let r = nova_shell_ui::launcher_rect(self.shell.theme(), (s.w, s.h), shown, manage.removing.is_some());
        let frame = nova_core::Rect::new(s.x + r.x, s.y + r.y, r.w, r.h);
        let fx = self.wm.desktop_mut().apply(nova_core::Command::RequestFrame { id, frame });
        self.run_effects(fx);
    }

    /// Hides `.desktop` file `id` from «Программы» or shows it again, and
    /// keeps the choice; the window follows at once.
    pub fn set_app_hidden(&mut self, id: &str, hidden: bool) {
        let Some(i) = self.shell.apps().iter().position(|a| a.id == id) else { return };
        let by_default = self.shell.apps()[i].default_hidden;
        self.shell.manage_mut().rules.set_hidden(id, hidden, by_default);
        self.shell.apps_mut()[i].hidden = hidden;
        if let Some(shown) = self.shell.launcher_mut().get_mut(i) {
            shown.hidden = hidden;
        }
        self.frame.redraw(Redraw::Apps);
    }
}

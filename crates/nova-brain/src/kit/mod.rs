// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Настроить», as Claude Code's Customize: what Claude Code gets in the
//! shown chat's folder — its skills and commands, the plugins the user
//! installed (each turned on or off here), the MCP servers — on a page in
//! place of the chat. What it lists is read from the files ([`read`]) on a
//! thread of its own when the page opens; a plugin turned on or off is
//! written to the user's `settings.json` the same way. Nothing is read
//! while the page is closed.

pub mod chat;
pub mod claude;
pub mod connect;
pub mod form;
pub mod gate;
pub mod needs;
pub mod plugins;
pub mod read;
pub mod servers;
pub mod skills;
/// The checks an install goes through ([`gate`]).
pub use nova_vet as vet;
mod run;
mod settings;

use crate::BrainApp;
use std::{
    path::PathBuf,
    sync::mpsc::{channel, Receiver},
};

/// The page's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Skills,
    Plugins,
    Servers,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Skills, Tab::Plugins, Tab::Servers];
}

/// The page's state.
#[derive(Default)]
pub struct Kit {
    /// Shown in place of the chat.
    pub open: bool,
    pub tab: Tab,
    /// How far the list is scrolled, in pixels (the page keeps it within the list).
    pub scroll: f32,
    /// The folder read, and what was found in it.
    found: Option<(String, read::Found)>,
    reading: Option<Receiver<(String, read::Found)>>,
    /// A plugin turned on or off is being written: what went wrong, once done.
    writing: Option<Receiver<Result<(), String>>>,
    /// The plugin turned and how, shown so until the folder is read again.
    turned: Option<(String, bool)>,
    /// The page's fields ([`form`]).
    pub form: form::Fields,
    /// The install being checked or waiting for the user ([`gate`]).
    pub gate: gate::Gate,
    /// Programs the plugins need, being installed ([`needs`]).
    pub needs: needs::Needs,
    /// «Плагины»: what the CLI lists and its changes ([`plugins`]).
    pub plugins: plugins::Plugins,
    /// «MCP-серверы» ([`servers`]).
    pub servers: servers::Servers,
    /// «Подключения» on «Плагины»: Telegram ([`connect`]).
    pub connect: connect::Connect,
    /// «Навыки»: new, installed, removed, found in catalogs ([`skills`]).
    pub skills: skills::Skills,
}

impl Kit {
    /// What was found for `folder`, once read.
    pub fn found(&self, folder: &str) -> Option<&read::Found> {
        self.found.as_ref().filter(|(f, _)| f == folder).map(|(_, found)| found)
    }

    /// Whether `plugin` is shown on: as turned a moment ago, else as read.
    pub fn on(&self, plugin: &read::Plugin) -> bool {
        self.turned.as_ref().filter(|(id, _)| *id == plugin.id).map_or(plugin.on, |(_, on)| *on)
    }

    /// What `folder` was read to have.
    pub fn read_in(&mut self, folder: String, found: read::Found) {
        self.found = Some((folder, found));
        // What was written is what is read now.
        if self.writing.is_none() {
            self.turned = None;
        }
    }

    /// A plugin is being written: its switch waits.
    pub fn writing(&self) -> bool {
        self.writing.is_some()
    }
}

impl BrainApp {
    /// «Настроить»: the page in place of the chat; what the folder has is read anew.
    pub fn open_kit(&mut self) {
        let tab = self.projects.kit.tab;
        self.open_kit_at(tab);
    }

    /// The page on `tab` (`/mcp`, `/plugin`, `/skills` typed in the draft).
    pub fn open_kit_at(&mut self, tab: Tab) {
        self.projects.kit.tab = tab;
        self.profiles.hide();
        self.projects.close();
        self.close_tasks_page();
        self.projects.kit.open = true;
        self.projects.kit.scroll = 0.0;
        self.read_kit();
    }

    pub fn close_kit(&mut self) {
        self.gate_cancel();
        let kit = &mut self.projects.kit;
        kit.open = false;
        kit.found = None;
        kit.turned = None;
        kit.form = form::Fields::default();
        kit.plugins.close();
        kit.servers.close();
        kit.connect.close();
        kit.skills = skills::Skills::default();
    }

    /// A key while the page is open: for its field with the keyboard;
    /// `None` when no field has it.
    pub fn kit_key(&mut self, key: crate::Key, mods: crate::Mods) -> Option<Option<crate::Effect>> {
        self.projects.kit.form.key(key, mods)
    }

    /// Pasted or dictated text for the page's field with the keyboard; false when none has it.
    pub fn kit_paste(&mut self, text: &str) -> bool {
        self.projects.kit.form.paste(text)
    }

    pub fn kit_open(&self) -> bool {
        self.projects.kit.open
    }

    /// What the shown chat's folder has: `None` while it is read.
    pub fn kit(&self) -> Option<&read::Found> {
        self.projects.kit.found(&self.session_folder())
    }

    /// The folder the page is about.
    pub fn kit_folder(&self) -> String {
        self.session_folder()
    }

    /// How the shown chat's MCP servers went when its CLI last started
    /// (what Claude Code told, [`crate::Event::Mcp`]); `None` before it did.
    pub fn kit_states(&self) -> Option<&[crate::McpServer]> {
        self.current?;
        self.transcript.iter().rev().find_map(|e| match &e.item {
            crate::Item::Agent { event: crate::Event::Mcp { servers } } => Some(servers.as_slice()),
            _ => None,
        })
    }

    /// Show `tab`; what the folder has is read again (a skill added
    /// meanwhile shows up).
    pub fn kit_tab(&mut self, tab: Tab) {
        self.projects.kit.tab = tab;
        self.projects.kit.scroll = 0.0;
        if self.projects.kit.reading.is_none() {
            self.read_kit();
        }
    }

    /// Plugin `id` on or off, by the chat's Claude Code (`claude plugin
    /// enable|disable`); the page is read again after.
    pub fn turn_plugin(&mut self, id: &str, on: bool) {
        if self.projects.kit.writing() {
            return;
        }
        let (tx, rx) = channel();
        self.projects.kit.turned = Some((id.to_string(), on));
        let (wake, id) = (self.wake.clone(), id.to_string());
        let (cli, profile, folder) = (self.projects.kit.plugins.cli(), self.kit_profile(), PathBuf::from(self.session_folder()));
        let spawned = nova_jobs::spawn("nova-brain-plugin", wake, move || {
            let _ = tx.send(plugins::turn(&*cli, &profile, &folder, &id, on));
        });
        match spawned {
            Ok(_) => self.projects.kit.writing = Some(rx),
            Err(err) => {
                self.projects.kit.turned = None;
                self.status = Some(err.to_string());
            }
        }
    }

    /// Read what the folder has, on a thread of its own.
    pub(crate) fn read_kit(&mut self) {
        let folder = self.session_folder();
        let (tx, rx) = channel();
        let wake = self.wake.clone();
        let profile = self.kit_profile();
        self.list_plugins();
        if self.projects.kit.tab == Tab::Plugins {
            self.connect_check();
        }
        // «Плагины» shows the claude.ai connectors (Gmail, Calendar) beside Telegram: as the check finds them.
        if matches!(self.projects.kit.tab, Tab::Servers | Tab::Plugins) {
            self.list_servers();
        }
        let spawned = nova_jobs::spawn("nova-brain-kit", wake, move || {
            let found = read::read(&PathBuf::from(&folder), Some(&profile.home), Some(&profile.json));
            let _ = tx.send((folder, found));
        });
        match spawned {
            Ok(_) => self.projects.kit.reading = Some(rx),
            Err(err) => tracing::warn!(%err, "cannot read what Claude Code gets"),
        }
    }

    /// Take in a reading or a write that came; true when one did.
    pub(crate) fn take_kit(&mut self) -> bool {
        let mut changed = self.take_skills();
        let kit = &mut self.projects.kit;
        if let Some((folder, found)) = kit.reading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            kit.reading = None;
            kit.read_in(folder, found);
            changed = true;
        }
        // The page's folder moved under it — its chat closed, another one
        // shown — and nothing reads the new one: read it (seen live
        // 2026-11-13: «Читаю…» for good after a task closed the shown chat).
        let kit = &self.projects.kit;
        if kit.open && kit.reading.is_none() && kit.writing.is_none() && self.kit().is_none() {
            self.read_kit();
            changed = true;
        }
        if let Some(written) = self.projects.kit.writing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.projects.kit.writing = None;
            if let Err(why) = written {
                self.projects.kit.turned = None;
                self.status = Some(crate::words::kit::plugin_not_saved(&why));
            }
            if self.projects.kit.open {
                self.read_kit();
            }
            changed = true;
        }
        changed |= self.take_plugins();
        changed |= self.take_connect();
        changed |= self.take_servers();
        changed |= self.take_needs();
        changed | self.take_gate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_reads_the_folder_when_it_opens() {
        let root = std::env::temp_dir().join(format!("nova-brain-kit-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (folder, _, _) = read::tests::scene(&root);
        let mut a = crate::tests::app();
        a.current = None;
        a.new_chat.cwd = folder.to_string_lossy().into_owned();
        a.open_kit();
        assert!(a.kit_open() && !a.tasks_page_open());
        a.rest();
        assert!(a.kit().is_some(), "never read");
        assert!(a.kit().unwrap().skills.iter().any(|s| s.name == "release"));
        a.close_kit();
        assert!(!a.kit_open() && a.kit().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The shown chat goes (its task closed it) while the page is open: the
    /// page reads the folder it now shows, not «Читаю…» for good.
    #[test]
    fn a_folder_moved_under_the_page_is_read() {
        let root = std::env::temp_dir().join(format!("nova-brain-kit-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (folder, _, _) = read::tests::scene(&root);
        let mut a = crate::tests::app();
        let chat = serde_json::json!({ "id": 7, "provider": crate::Provider::CLAUDE, "cwd": "/srv/none", "title": "чат", "state": "idle" });
        a.sessions = vec![serde_json::from_value(chat).unwrap()];
        a.current = Some(7);
        a.open_kit();
        a.rest();
        assert!(a.kit().is_some(), "the chat's folder read");
        // The chat is gone: the page now shows the new chat's folder.
        a.sessions.clear();
        a.current = None;
        a.new_chat.cwd = folder.to_string_lossy().into_owned();
        assert!(a.kit().is_none());
        a.pump();
        a.rest();
        assert!(a.kit().is_some_and(|f| f.skills.iter().any(|s| s.name == "release")), "the new folder read");
        let _ = std::fs::remove_dir_all(&root);
    }
}

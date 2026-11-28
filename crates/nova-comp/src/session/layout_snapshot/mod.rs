// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A snapshot of where the windows are, so that after a restart of NovaOS
//! the windows that come back — terminals, Claude, NovaOS's own apps and
//! Qt 6 apps that reconnect — stand where they stood, and each monitor
//! shows the desktop it showed (docs/UPDATES.md §4b). A window that comes
//! back gets its place before its first configure, so it never jumps.
//!
//! Nothing runs while nothing moves: a change of the layout (any effect of
//! the domain) arms one timer, and the snapshot is written once things
//! settle ([`SETTLE`]), by the disk thread; a planned restart writes it at
//! once on the way out. Looking a window up happens only when one opens.
//! It replaces `terminals.json` (taken over once, [`file::load`]).

mod file;
mod key;
mod place;
pub mod sessions;
mod tabs;

use crate::state::NovaState;
use file::{Entry, File};
use key::{Counter, Key, Who};
use nova_core::WindowId;
use smithay::{
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            RegistrationToken,
        },
        wayland_server::Resource,
    },
    wayland::shell::xdg::ToplevelSurface,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    time::Duration,
};

/// From a change of the layout to the snapshot that keeps it. A drag or a
/// resize changes the layout every frame; written when it settles, the
/// snapshot is written once per gesture. A crash within this time loses
/// only the last move; a planned restart loses nothing (written on exit).
const SETTLE: Duration = Duration::from_secs(1);

/// The snapshot left by the last run and the windows of this one.
#[derive(Default)]
pub struct Snapshot {
    /// The file; none: nothing is read or written (a nested NovaOS).
    path: Option<PathBuf>,
    boot: String,
    /// Places of windows that have not come back yet.
    pending: Vec<Entry>,
    /// The desktop each monitor showed, until that monitor is here.
    desktops: BTreeMap<String, usize>,
    counter: Counter,
    /// The key of every open window that has one.
    keys: HashMap<WindowId, Key>,
    /// The timer of a save on its way.
    save: Option<RegistrationToken>,
    /// The layout as of the last look ([`place::shape`]): a save is armed
    /// only when it is another.
    shape: u64,
    /// The bytes last written, in a number: the same are not written again.
    written: Option<u64>,
    /// The xdg-session-management sessions known, and when each was last used.
    sessions: BTreeMap<String, u64>,
    /// Those in use now, and windows waiting to be restored.
    live: sessions::Live,
    /// Windows that came back as tabs, and what they were: the next ones of
    /// their window join them ([`tabs::rejoin`]).
    tabbed: HashMap<WindowId, tabs::Tab>,
    /// What the last run kept of the programs to start again, and whose
    /// session it was: taken once at start ([`crate::session::reopen`]).
    reopen: (Option<String>, Vec<crate::session::reopen::launch::Launch>),
}

impl Snapshot {
    /// The snapshot in the user's state folder.
    pub fn load() -> Self {
        let dir = nova_paths::xdg::state_home().join("nova");
        let path = dir.join("layout.json");
        let boot = file::boot_id();
        let mut f = file::load(&path, &dir.join("terminals.json"), &boot);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        f.forget_sessions_before(now.saturating_sub(sessions::KEEP.as_secs()));
        Self { path: Some(path), boot, pending: f.windows, desktops: f.outputs, sessions: f.sessions, reopen: (f.hold, f.apps), ..Default::default() }
    }

    /// The programs the last run kept to start again, and its session.
    pub fn take_reopen(&mut self) -> (Option<String>, Vec<crate::session::reopen::launch::Launch>) {
        std::mem::take(&mut self.reopen)
    }

    /// The file as it should be now: open windows where they are, those
    /// not back yet where they were — while they may still come back (a
    /// process that is gone does not).
    fn file(&self, desktop: &nova_core::Desktop) -> File {
        let mut open: Vec<(WindowId, Key)> = self.keys.iter().map(|(id, k)| (*id, k.clone())).collect();
        open.sort_by_key(|(id, _)| id.0);
        // Numbered as the next run numbers the windows that come back.
        key::renumber(open.iter_mut().map(|(_, k)| k));
        let (mut windows, mut outputs) = place::take(desktop, &open);
        windows.extend(self.pending.iter().filter(|e| match &e.key {
            Key::App { pid, .. } => std::path::Path::new(&format!("/proc/{pid}")).exists(),
            _ => true,
        }).cloned());
        for (name, ws) in &self.desktops {
            outputs.entry(name.clone()).or_insert(*ws);
        }
        File { boot: self.boot.clone(), outputs, windows, sessions: self.sessions.clone(), ..Default::default() }
    }
}

impl NovaState {
    /// Toplevel `id` is about to get its first configure, or has just
    /// named its app: give it its key and, if it is a window that came
    /// back, its place. Once per window.
    pub fn layout_window(&mut self, id: WindowId, toplevel: &ToplevelSurface) {
        // Its client named it in a session and asked for it back.
        if self.session_restore(id) || self.layout.path.is_none() || self.layout.keys.contains_key(&id) {
            return;
        }
        let app_id = self.wm.app_id(id).to_owned();
        // Named later (app_id_changed): it is looked at then.
        if app_id.is_empty() {
            return;
        }
        let pid = toplevel.wl_surface().client().and_then(|c| c.get_credentials(&self.dh).ok()).map(|c| c.pid as u32);
        // A program NovaOS started may show its window from a child: it is
        // known by the process NovaOS started, which a restart starts again.
        let pid = pid.map(|p| self.reopen_owner(p).unwrap_or(p));
        let claude = nova_apps::launched_by("claude", &app_id)
            .then(|| pid.map(|p| crate::lock::cmdline(p as i32)).as_deref().and_then(crate::session::claude_desks::profile_desk))
            .flatten();
        let Some(key) = self.layout.counter.key(&Who { app_id, pid, claude }) else { return };
        self.layout.keys.insert(id, key.clone());
        // A window known from now on: the snapshot keeps where it opened.
        self.layout_look();
        let Some(i) = self.layout.pending.iter().position(|e| e.key == key) else { return };
        let entry = self.layout.pending.remove(i);
        // Put back, not moved by anyone's hand: nothing glides or slides.
        self.exec_still(place::commands(self.wm.desktop(), id, &entry));
        // A tab finds the tabs of its window that are back already.
        if let Some(tab) = entry.tab {
            let rejoin = tabs::rejoin(self.wm.desktop(), id, &tab, &self.layout.tabbed);
            self.layout.tabbed.insert(id, tab);
            self.exec_still(rejoin);
        }
        tracing::debug!(?key, "a window came back to its place");
    }

    /// Process `old` was started again as `new`: the places its windows
    /// left are the new one's.
    pub fn layout_new_pid(&mut self, old: u32, new: u32) {
        for e in &mut self.layout.pending {
            if let Key::App { pid, .. } = &mut e.key {
                if *pid == old {
                    *pid = new;
                }
            }
        }
    }

    /// Window `id` closed.
    pub fn layout_closed(&mut self, id: WindowId) {
        self.layout.live.forget(id);
        self.layout.tabbed.remove(&id);
        match self.layout.keys.remove(&id) {
            // An app's window by name: its place waits for the app's next start.
            Some(key @ Key::Session { .. }) => self.layout_keep(&[(id, key)]),
            Some(_) => self.layout_changed(),
            None => {}
        }
    }

    /// The domain did something (`effects`): when the windows' places or
    /// the desktops shown changed, the snapshot follows once it settles.
    /// Focus and closing requests alone change nothing of it; a title
    /// change is told apart by the layout's shape.
    pub fn layout_effects(&mut self, effects: &[nova_core::Effect]) {
        use nova_core::Effect::{FocusChanged, RequestClose};
        if !effects.iter().all(|e| matches!(e, FocusChanged(_) | RequestClose(_))) {
            self.layout_look();
        }
    }

    /// A save is armed when the layout's shape is another than at the last look.
    fn layout_look(&mut self) {
        if self.layout.path.is_none() {
            return;
        }
        let shape = place::shape(self.wm.desktop(), self.layout.keys.keys().copied());
        if shape != self.layout.shape {
            self.layout.shape = shape;
            self.layout_changed();
        }
    }

    /// The layout changed: saved once it settles.
    pub fn layout_changed(&mut self) {
        if self.layout.path.is_none() || self.layout.save.is_some() {
            return;
        }
        let armed = self.loop_handle.insert_source(Timer::from_duration(SETTLE), |_, _, state| {
            // The source is dropped on return: its token must not be removed later.
            state.layout.save = None;
            state.save_layout(false);
            TimeoutAction::Drop
        });
        match armed {
            Ok(token) => self.layout.save = Some(token),
            Err(err) => tracing::warn!(error = %err.error, "layout snapshot: cannot arm its save"),
        }
    }

    /// Keep the snapshot: by the disk thread, or `now` (NovaOS is ending).
    pub fn save_layout(&mut self, now: bool) {
        let Some(path) = self.layout.path.clone() else { return };
        let mut file = self.layout.file(self.wm.desktop());
        file.apps = self.reopen_keep();
        file.hold = crate::session::reopen::hold();
        let bytes = serde_json::to_vec(&file).unwrap_or_default();
        if now {
            if let Some(token) = self.layout.save.take() {
                self.loop_handle.remove(token);
            }
        }
        let sum = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            bytes.hash(&mut h);
            h.finish()
        };
        // What the file holds already is not written again.
        if self.layout.written == Some(sum) {
            return;
        }
        self.layout.written = Some(sum);
        if !now {
            return crate::fs::disk::write(path, bytes, "layout snapshot");
        }
        // After a save still on its way to the disk, never under it.
        if let Err(err) = crate::fs::disk::write_now(&path, &bytes) {
            tracing::warn!(%err, path = %path.display(), "cannot keep the layout snapshot");
        }
    }

    /// After dispatch: a monitor that came shows the desktop it showed
    /// last time; a look at an empty map once they all did.
    pub fn layout_desktops(&mut self) {
        if self.layout.desktops.is_empty() {
            return;
        }
        let here: Vec<(nova_core::OutputId, usize, usize)> = self
            .wm
            .desktop()
            .outputs()
            .iter()
            .filter_map(|o| Some((o.id, o.active_workspace(), *self.layout.desktops.get(&o.name)?)))
            .collect();
        if here.is_empty() {
            return;
        }
        let active = self.wm.desktop().active_output();
        for (output, shows, wanted) in here {
            if let Some(name) = self.wm.desktop().output(output).map(|o| o.name.clone()) {
                self.layout.desktops.remove(&name);
            }
            if shows != wanted && wanted < self.wm.desktop().workspace_count() {
                // The desktop it showed is just there, without sliding.
                self.exec_still([nova_core::Command::FocusOutput(output), nova_core::Command::SwitchWorkspace(wanted)]);
            }
        }
        if self.wm.desktop().active_output() != active {
            self.exec_still([nova_core::Command::FocusOutput(active)]);
        }
    }
}

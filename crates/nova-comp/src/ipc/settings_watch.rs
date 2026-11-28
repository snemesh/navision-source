// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Clients that watch a section of Settings ([`nova_ipc::Request::SettingsModel`]
//! with `watch`): after a wake that changed what the shell shows, the model
//! of each watched section is made again and compared with what its
//! watchers were told, and a changed one goes out as
//! [`nova_ipc::Event::SettingsChanged`].
//!
//! What a model is made from is the shell's state, and whatever changes it
//! asks for a new scene ([`crate::frame::clock::FrameClock::redraw`]:
//! Settings were a panel of that scene, and every source of theirs still
//! says so) or touches the watch ([`NovaState::ipc_settings_touch`]). A
//! client's video, the pointer, the clock of the frames change none of it:
//! those wakes make no model and arm no timer. A check is at most once per
//! [`PACE`] — a slider dragged changes the state a thousand times a
//! second, and the app cannot draw more than a frame anyway.
//!
//! The Settings app's window minimized or on a desktop not shown does not
//! show its section ([`NovaState::settings_shows`]): Bluetooth stops
//! searching and its model is not made until the window is seen again. A
//! watcher with no window (a script, an agent) always shows it.

use crate::state::NovaState;
use nova_ipc::{SectionId, SectionModel};
use std::time::{Duration, Instant};

/// Least time between two checks: a frame at 60 Hz, the slowest monitor's,
/// so a change shows in the app's next frame. Shorter makes the app no
/// quicker; longer would lag a slider dragged in the app.
const PACE: Duration = Duration::from_millis(16);

/// A client's watch: the section, and the model it was last told.
pub(super) struct Watch {
    section: SectionId,
    told: Option<SectionModel>,
    /// Its client's windows are all out of sight (minimized, on a desktop
    /// not shown); a client without windows is never hidden.
    hidden: bool,
}

impl Watch {
    pub(super) fn section(&self) -> SectionId {
        self.section
    }
}

/// When the watchers are checked next.
#[derive(Debug, Default)]
pub(super) struct Pacing {
    /// A wake came since the last check.
    pending: bool,
    /// Not before this.
    next: Option<Instant>,
}

impl Pacing {
    /// Something a model is made from may have changed: a check is due.
    fn touch(&mut self) {
        self.pending = true;
    }

    /// After a wake: whether to check now; else the wake at [`Self::due`]
    /// will. Nothing touched since the last check: no check, nothing due.
    fn wake(&mut self, now: Instant) -> bool {
        if !self.pending || self.next.is_some_and(|next| now < next) {
            return false;
        }
        self.pending = false;
        self.next = Some(now + PACE);
        true
    }

    fn due(&self) -> Option<Instant> {
        self.pending.then_some(self.next).flatten()
    }

    fn rest(&mut self) {
        self.pending = false;
    }
}

impl NovaState {
    /// The model of section `id` as it may leave the compositor.
    pub(crate) fn settings_model_of(&self, id: SectionId) -> SectionModel {
        let system = self.system_view();
        let mut model = crate::settings_page::section_model(self, &system, id);
        model.redact();
        model
    }

    /// Client `id`'s places to press, in the body of its window of `app_id`.
    pub(crate) fn ipc_app_hits_told(&mut self, id: u64, app_id: String, hits: Vec<nova_ipc::ShellHit>) {
        if let Some(client) = self.ipc.clients.get_mut(&id) {
            client.hits = (app_id, hits);
        }
    }

    /// NovaOS's own apps' places to press on the desktop, over their
    /// windows while those are on a desktop shown (not minimized) and
    /// drawn: an app tells its places as it lays out its first frame, before
    /// that frame is committed, and a press there went to nobody (a check's
    /// «Готово» under load, run 43187972781).
    pub(crate) fn ipc_app_hits(&self) -> Vec<nova_ipc::ShellHit> {
        let d = self.wm.desktop();
        let shown: Vec<nova_core::WindowId> = self.wm.heads().iter().filter_map(|h| d.output(h.id)).flat_map(|o| o.stack(o.active_workspace()).to_vec()).collect();
        let mut out = Vec::new();
        for (app_id, hits) in self.ipc.clients.values().map(|c| &c.hits).filter(|(a, h)| !a.is_empty() && !h.is_empty()) {
            let Some(window) = shown.iter().copied().filter(|id| self.wm.app_id(*id) == app_id).last() else { continue };
            let Some(info) = super::handle::window_info(self, window).filter(|i| !i.minimized && i.drawn) else { continue };
            let body = info.content.unwrap_or(info.frame);
            let (x, y) = (f64::from(body.x), f64::from(body.y));
            out.extend(hits.iter().map(|h| nova_ipc::ShellHit { x: h.x + x, y: h.y + y, ..h.clone() }));
        }
        out
    }

    /// Whether a client watches `section` where someone sees it.
    pub(crate) fn ipc_watching(&self, section: SectionId) -> bool {
        self.ipc.clients.values().any(|c| c.settings.as_ref().is_some_and(|w| w.section == section && !w.hidden))
    }

    /// Something a section's model is made from changed without a new
    /// scene (what `nova-sysd` says while no panel holds it): the watchers
    /// are checked after this wake.
    pub fn ipc_settings_touch(&mut self) {
        if self.ipc.clients.values().any(|c| c.settings.is_some()) {
            self.ipc.settings_pace.touch();
        }
    }

    /// Whether every window of process `pid` is out of sight: minimized or
    /// on a desktop its monitor does not show. False without windows.
    fn windows_hidden(&self, pid: u32, shown: &[nova_core::WindowId]) -> bool {
        use super::handle::View;
        let mut any = false;
        for id in self.wm.desktop().all_windows().filter(|&id| View::pid(self, id) == Some(pid)) {
            if shown.contains(&id) && !self.wm.desktop().minimized(id) {
                return false;
            }
            any = true;
        }
        any
    }

    /// Which watchers are out of sight now; when that changed, what the
    /// sections hold follows (Bluetooth's search) and a check is due.
    fn ipc_settings_seen(&mut self) {
        let d = self.wm.desktop();
        let shown: Vec<nova_core::WindowId> = d.outputs().iter().flat_map(|o| o.stack(o.active_workspace()).to_vec()).collect();
        let seen: Vec<(u64, bool)> = self.ipc.clients.iter().filter(|(_, c)| c.settings.is_some()).map(|(id, c)| (*id, c.pid.is_some_and(|p| self.windows_hidden(p, &shown)))).collect();
        let mut changed = false;
        for (id, hidden) in seen {
            let Some(w) = self.ipc.clients.get_mut(&id).and_then(|c| c.settings.as_mut()) else { continue };
            if w.hidden != hidden {
                tracing::debug!(client = id, hidden, section = ?w.section, "settings: the app's window is out of sight or back");
                w.hidden = hidden;
                changed = true;
            }
        }
        if changed {
            // A key awaited in Голосовой ввод must not be taken from another window.
            if !self.ipc_watching(SectionId::Voice) {
                self.end_voice_capture();
            }
            self.settings_pages();
            self.ipc.settings_pace.touch();
        }
    }

    /// The section client `id` watches.
    pub(crate) fn ipc_watched(&self, id: u64) -> Option<SectionId> {
        self.ipc.clients.get(&id).and_then(|c| c.settings.as_ref()).map(|w| w.section)
    }

    /// Client `id` watches `section`, or nothing.
    pub(crate) fn ipc_watch_settings(&mut self, id: u64, section: Option<SectionId>) {
        if let Some(client) = self.ipc.clients.get_mut(&id) {
            client.settings = section.map(|section| Watch { section, told: None, hidden: false });
        }
    }

    /// Client `id` was just told `model` of the section it watches.
    pub(crate) fn ipc_watch_told(&mut self, id: u64, model: &SectionModel) {
        if let Some(w) = self.ipc.clients.get_mut(&id).and_then(|c| c.settings.as_mut()).filter(|w| w.section == model.section()) {
            w.told = Some(model.clone());
        }
    }

    /// After every wake: watchers told of what changed, paced.
    pub fn ipc_settings_tick(&mut self, now: Instant) {
        if !self.ipc.clients.values().any(|c| c.settings.is_some()) {
            return self.ipc.settings_pace.rest();
        }
        if self.frame.redraw_asked() {
            self.ipc_settings_seen();
            self.ipc.settings_pace.touch();
        }
        if !self.ipc.settings_pace.wake(now) {
            return;
        }
        let mut made: Vec<SectionModel> = Vec::new();
        // A window out of sight is told when it is seen again.
        let watched: Vec<SectionId> = self.ipc.clients.values().filter_map(|c| c.settings.as_ref().filter(|w| !w.hidden).map(|w| w.section)).collect();
        for section in watched {
            if !made.iter().any(|m| m.section() == section) {
                made.push(self.settings_model_of(section));
            }
        }
        let mut changed = Vec::new();
        for (id, client) in &mut self.ipc.clients {
            let Some(w) = client.settings.as_mut() else { continue };
            let Some(model) = made.iter().find(|m| m.section() == w.section) else { continue };
            if w.told.as_ref() != Some(model) {
                w.told = Some(model.clone());
                changed.push((*id, model.clone()));
            }
        }
        for (id, model) in changed {
            self.ipc_push(nova_ipc::Event::SettingsChanged { model: Box::new(model) }, false, Some(id));
        }
    }

    /// When the paced check is due: only after a wake that came too soon.
    pub fn ipc_settings_due(&self) -> Option<Instant> {
        self.ipc.settings_pace.due()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_come_at_most_once_a_pace_and_none_at_rest() {
        let t0 = Instant::now();
        let mut p = Pacing::default();
        assert!(!p.wake(t0), "a wake that touched nothing checks nothing");
        assert_eq!(p.due(), None, "and arms nothing");
        p.touch();
        assert!(p.wake(t0), "the first touched wake checks at once");
        assert_eq!(p.due(), None, "nothing waits after a check");
        assert!(!p.wake(t0 + Duration::from_millis(2)), "a video's frame after it: nothing to check");
        assert_eq!(p.due(), None, "nor to wake for");
        p.touch();
        assert!(!p.wake(t0 + Duration::from_millis(3)), "a change too soon waits");
        assert_eq!(p.due(), Some(t0 + PACE), "and the loop wakes for it once");
        assert!(p.wake(t0 + PACE));
        assert_eq!(p.due(), None, "at rest nothing wakes the loop");
        p.touch();
        p.wake(t0 + PACE + Duration::from_millis(1));
        p.rest();
        assert_eq!(p.due(), None, "no watchers: nothing due");
    }
}

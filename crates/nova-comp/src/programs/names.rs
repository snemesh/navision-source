// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Names and icons of the programs the dock shows: the running apps it has
//! no icon of its own for, and its own programs that wear their real icon
//! ([`nova_apps::dock_looks`]: Chrome, Claude); the apps of pinned windows
//! for the top bar's pins ([`crate::top_bar::pins`]). A worker thread,
//! started with the first frame, finds and decodes them with a [`Find`]
//! (their .desktop files: [`desktop_file`]); the frame only ever sees
//! finished bitmaps. A bounded number of apps is kept.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_shell_ui::AppLook;
use std::{
    cell::OnceCell,
    collections::HashSet,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
};

/// Pixels per side of a decoded icon: the dock's 48 px grown as far as
/// «Увеличение» goes (twice, [`nova_shell_ui::magnify_peak`] at 1), at 2×,
/// so a grown icon is drawn from its own pixels, not stretched. 147 KB an
/// icon, under 5 MB for all [`KEEP`].
const ICON_PX: u32 = 192;
/// Looks kept; the oldest of apps without windows go first.
const KEEP: usize = 32;
/// Apps remembered to have no .desktop file, so they are not looked for again.
const MISSING: usize = 64;

type Waker = Arc<dyn Fn() + Send + Sync>;

/// Where a look comes from: an app id and the process of one of its
/// windows in, its name and icon out. Runs on the worker, so it may read
/// and decode.
pub type Find = Box<dyn Fn(&str, Option<u32>) -> Option<AppLook> + Send>;

/// An app id to look for, with the process of one of its windows if known.
type Ask = (String, Option<u32>);

/// The worker's two ends: app ids out, what was found for each back.
type Worker = (Sender<Ask>, Receiver<(String, Option<AppLook>)>);

/// The look an app's .desktop file gives ([`crate::programs::apps::find`]);
/// without one, a Windows program is named after its .exe
/// ([`crate::programs::wine_name`]), with no icon (its first letter).
pub fn desktop_file(app_id: &str, pid: Option<u32>) -> Option<AppLook> {
    let found = crate::programs::apps::find(app_id).map(|entry| AppLook {
        app_id: app_id.to_owned(),
        name: entry.name,
        icon: entry.icon.and_then(|path| nova_render::file_bitmap(&path, ICON_PX)),
    });
    found.or_else(|| {
        let name = crate::programs::wine_name::program_name(pid?)?;
        Some(AppLook { app_id: app_id.to_owned(), name, icon: None })
    })
}

#[derive(Default)]
pub struct AppLooks {
    looks: Vec<AppLook>,
    /// App ids the worker looks for now.
    pending: Vec<String>,
    /// App ids without a .desktop file, oldest first.
    missing: Vec<String>,
    worker: Option<Worker>,
    /// The windows' apps as last looked at ([`nova_core::Desktop::apps_seen`]).
    apps_seen: Option<u64>,
}

impl AppLooks {
    /// What the dock and the top bar show.
    pub fn all(&self) -> &[AppLook] {
        &self.looks
    }

    /// Whether the dock needs a look for `app_id` it has not been asked for.
    fn unseen(&self, app_id: &str) -> bool {
        !app_id.is_empty()
            && !nova_apps::dock_claims(app_id)
            && !nova_apps::is_own_app(app_id)
            && !self.looks.iter().any(|l| l.app_id == app_id)
            && !self.pending.iter().chain(&self.missing).any(|a| a == app_id)
    }

    /// Look for `app_id` unless it is found, being looked for or known to
    /// have no .desktop file: the dock's own programs.
    fn ask_once(&mut self, app_id: &str) {
        if !self.looks.iter().any(|l| l.app_id == app_id) && !self.pending.iter().chain(&self.missing).any(|a| a == app_id) {
            self.ask(app_id.to_owned(), None);
        }
    }

    /// Look for `app_id` (`pid`: the process of one of its windows), once
    /// the worker runs ([`Self::start`]).
    fn ask(&mut self, app_id: String, pid: Option<u32>) {
        if let Some((asks, _)) = &self.worker {
            if asks.send((app_id.clone(), pid)).is_ok() {
                self.pending.push(app_id);
            }
        }
    }

    /// Start the worker; `wake` wakes the event loop when it has a look.
    fn start(&mut self, find: Find, wake: Waker) {
        self.worker = Some(start(find, wake));
    }

    /// Take in what the worker found; `keep` says which apps still run or
    /// have a place in the dock. Returns whether the dock has something new
    /// to show.
    fn take(&mut self, keep: impl Fn(&str) -> bool) -> bool {
        let Some((_, answers)) = &self.worker else { return false };
        let mut changed = false;
        for (app_id, look) in answers.try_iter() {
            self.pending.retain(|a| *a != app_id);
            match look {
                Some(look) => {
                    self.looks.push(look);
                    changed = true;
                }
                None => self.missing.push(app_id),
            }
        }
        while self.looks.len() > KEEP {
            match self.looks.iter().position(|l| !keep(&l.app_id)) {
                Some(i) => drop(self.looks.remove(i)),
                None => break,
            }
        }
        let extra = self.missing.len().saturating_sub(MISSING);
        self.missing.drain(..extra);
        changed
    }
}

fn start(find: Find, wake: Waker) -> Worker {
    let (asks, asked) = mpsc::channel::<Ask>();
    let (answer, answers) = mpsc::channel();
    let spawned = nova_panic::spawn("nova-app-looks", move || {
        for (app_id, pid) in asked {
            let look = find(&app_id, pid);
            if answer.send((app_id, look)).is_err() {
                return;
            }
            wake();
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot start looking up app icons");
    }
    (asks, answers)
}

impl NovaState {
    /// The look of `app_id` is wanted though the dock may draw its own
    /// (a pinned terminal): asked once.
    pub fn want_look(&mut self, app_id: &str) {
        self.shell.looks_mut().ask_once(app_id);
    }

    /// Ask for the looks of the dock's programs (once) and of apps whose
    /// windows just showed up, and take in the looks found since.
    ///
    /// Runs after every wake, but looks at the windows only when one
    /// opened, closed or took another app id since
    /// ([`nova_core::Desktop::apps_seen`]).
    pub fn refresh_looks(&mut self) {
        // The dock is on screen from the start, and so are its programs.
        if self.shell.looks().worker.is_none() {
            let (wake, _) = self.loop_waker("app icons");
            self.shell.looks_mut().start(Box::new(desktop_file), wake);
            for app_id in nova_apps::dock_looks() {
                self.shell.looks_mut().ask_once(app_id);
            }
            // Pins whose windows are closed show their app's icon too.
            for app_id in self.pins.apps() {
                self.shell.looks_mut().ask_once(app_id);
            }
        }
        let seen = self.wm.desktop().apps_seen();
        if self.shell.looks().apps_seen != Some(seen) {
            self.shell.looks_mut().apps_seen = Some(seen);
            let mut new: HashSet<String> = HashSet::new();
            let windows: Vec<_> = self.wm.desktop().all_windows().collect();
            for id in windows {
                let app_id = self.wm.app_id(id).to_owned();
                if self.shell.looks().unseen(&app_id) && new.insert(app_id.clone()) {
                    let pid = self.window_pid(id);
                    self.shell.looks_mut().ask(app_id, pid);
                }
            }
        }
        let (wm, pins) = (&self.wm, &self.pins);
        // Which apps run, gathered once and only when looks are to go.
        let running: OnceCell<HashSet<&str>> = OnceCell::new();
        let keep = |app_id: &str| {
            nova_apps::dock_looks().any(|a| a == app_id) || pins.apps().any(|a| a == app_id) || running.get_or_init(|| wm.desktop().all_windows().map(|id| wm.app_id(id)).collect()).contains(app_id)
        };
        if self.shell.looks_mut().take(keep) {
            self.frame.redraw(Redraw::Look);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn look(app_id: &str) -> AppLook {
        AppLook { app_id: app_id.into(), name: app_id.into(), icon: None }
    }

    /// A worker that finds the apps of `known`.
    fn fake(looks: &mut AppLooks, known: &'static [&'static str]) {
        looks.start(Box::new(move |app_id, _| known.contains(&app_id).then(|| look(app_id))), Arc::new(|| {}));
    }

    fn settle(looks: &mut AppLooks, has: impl Fn(&str) -> bool) -> bool {
        let mut changed = false;
        for _ in 0..100 {
            changed |= looks.take(&has);
            if looks.pending.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        changed
    }

    #[test]
    fn looks_are_asked_once_and_kept_within_bounds() {
        let mut looks = AppLooks::default();
        fake(&mut looks, &["telegram", "gimp"]);
        assert!(!looks.unseen("nova-files") && !looks.unseen("foot") && !looks.unseen(""), "the dock has its own icons");
        for app_id in ["telegram", "gimp", "nameless"] {
            assert!(looks.unseen(app_id));
            looks.ask(app_id.into(), None);
            assert!(!looks.unseen(app_id), "asked once");
        }
        assert!(settle(&mut looks, |_| true));
        assert_eq!(looks.all().iter().map(|l| l.app_id.as_str()).collect::<Vec<_>>(), ["telegram", "gimp"]);
        assert!(!looks.unseen("nameless"), "an app without a .desktop file is not looked for again");

        for app_id in ["telegram", "nameless", "foot"] {
            looks.ask_once(app_id);
        }
        assert_eq!(looks.pending, ["foot"], "found or missing apps are not asked again");
        settle(&mut looks, |_| true);

        looks.looks.extend((0..KEEP).map(|i| look(&format!("app{i}"))));
        looks.take(|app_id| app_id != "gimp" && app_id != "app3");
        assert_eq!(looks.all().len(), KEEP);
        assert!(!looks.all().iter().any(|l| l.app_id == "gimp" || l.app_id == "app3"), "closed apps go first");
        assert!(looks.all().iter().any(|l| l.app_id == "telegram"), "a running app stays");
    }

    #[test]
    fn apps_without_a_desktop_file_are_remembered_within_bounds() {
        let mut looks = AppLooks::default();
        fake(&mut looks, &[]);
        for i in 0..MISSING + 10 {
            looks.ask(format!("nameless{i}"), None);
        }
        settle(&mut looks, |_| true);
        assert_eq!(looks.missing.len(), MISSING);
        assert!(looks.unseen("nameless0"), "the oldest is forgotten");
        assert!(!looks.unseen(&format!("nameless{}", MISSING + 9)), "the newest is kept");
    }
}

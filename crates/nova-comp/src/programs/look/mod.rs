// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Other toolkits' apps in NovaOS's look: GTK's dialogs, file choosers and
//! windows take the theme's colours, accent, corners and face, light or dark
//! as NovaOS is ([`gtk`]); every app on fontconfig (Electron's too) gets the
//! theme's faces for the system's ([`fonts`]); apps that draw their own
//! title bar get NovaOS's minimise, maximise and close ([`wm`]). Each toolkit is a
//! [`Toolkit`]; a new one (Qt) is another adapter beside it.
//!
//! What is applied changes only with the mode, the accent or the switch in
//! Settings → Внешний вид, and is written by a worker thread (files, other
//! programs): it starts with a change and ends when there is nothing more
//! to write, the newest look winning over any it had not got to. Only the
//! session on the monitors does this (`--app-look` for others): a headless
//! or nested NovaOS must leave the desktop's own settings alone.

mod fonts;
mod gtk;
mod wm;

use crate::state::NovaState;
use nova_theme::{Mode, Theme};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

/// The look to give other apps.
#[derive(Clone)]
pub struct Look {
    /// In the user's accent ([`Theme::styled`]).
    pub theme: Theme,
    pub mode: Mode,
    /// The accent's id in the tokens.
    pub accent: String,
}

/// Apps of one toolkit, made to look like NovaOS. Both calls block on
/// files and other programs: they run on the worker.
pub trait Toolkit: Send + Sync {
    /// Its apps look like `look` from now on, the running ones too where
    /// the toolkit lets them.
    fn apply(&self, look: &Look) -> std::io::Result<()>;
    /// Its apps look as they did before NovaOS styled them.
    fn clear(&self) -> std::io::Result<()>;
}

enum Job {
    /// Boxed: a look is kilobytes, a clear is nothing.
    Apply(Box<Look>),
    Clear,
}

/// What was asked of the toolkits last: `None` when they were cleared.
type Key = Option<(Mode, String)>;

pub struct AppLook {
    /// The session may style other apps at all (`Options::app_look`).
    allowed: bool,
    toolkits: Arc<Vec<Box<dyn Toolkit>>>,
    asked: Option<Key>,
    next: Arc<Mutex<Option<Job>>>,
    busy: Arc<AtomicBool>,
}

impl AppLook {
    pub fn new(allowed: bool) -> Self {
        let toolkits: Vec<Box<dyn Toolkit>> = if allowed { vec![Box::new(fonts::Fontconfig::of_session()), Box::new(gtk::Gtk::of_session()), Box::new(wm::WindowButtons::of_session())] } else { Vec::new() };
        Self::with(allowed, toolkits)
    }

    fn with(allowed: bool, toolkits: Vec<Box<dyn Toolkit>>) -> Self {
        Self { allowed, toolkits: Arc::new(toolkits), asked: None, next: Arc::new(Mutex::new(None)), busy: Arc::new(AtomicBool::new(false)) }
    }

    /// The GTK theme's name apps are told now, for X11 apps' XSETTINGS.
    pub fn theme_name(&self) -> Option<String> {
        match &self.asked {
            Some(Some((mode, accent))) => Some(nova_gtk::theme_name(*mode, accent)),
            _ => None,
        }
    }

    /// Style the apps by `key` (`None`: leave them as they were); `look`
    /// makes the look when it is new. True when something was handed over.
    fn want(&mut self, key: Key, look: impl FnOnce() -> Look) -> bool {
        if !self.allowed || self.asked.as_ref() == Some(&key) {
            return false;
        }
        // Never styled, nothing to clear.
        if key.is_none() && self.asked.is_none() {
            self.asked = Some(None);
            return false;
        }
        let job = if key.is_some() { Job::Apply(Box::new(look())) } else { Job::Clear };
        self.asked = Some(key);
        *self.next.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
        if !self.busy.swap(true, Ordering::AcqRel) {
            let (next, busy, toolkits) = (self.next.clone(), self.busy.clone(), self.toolkits.clone());
            let spawned = nova_panic::spawn("app-look", move || work(&next, &busy, &toolkits));
            if let Err(err) = spawned {
                tracing::warn!(%err, "cannot start the app look's worker");
                self.busy.store(false, Ordering::Release);
            }
        }
        true
    }
}

/// The worker: the newest job, until there is none.
fn work(next: &Mutex<Option<Job>>, busy: &AtomicBool, toolkits: &[Box<dyn Toolkit>]) {
    loop {
        let job = next.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(job) = job else {
            busy.store(false, Ordering::Release);
            // A job handed over after the take but before this: it is ours
            // unless a new worker took it.
            if next.lock().unwrap_or_else(|e| e.into_inner()).is_some() && !busy.swap(true, Ordering::AcqRel) {
                continue;
            }
            return;
        };
        for toolkit in toolkits {
            let done = match &job {
                Job::Apply(look) => toolkit.apply(look),
                Job::Clear => toolkit.clear(),
            };
            if let Err(err) = done {
                tracing::warn!(%err, "cannot style other apps");
            }
        }
    }
}

/// The apps NovaOS starts load `nova-gtk3-module` (`GTK_MODULES`), which
/// lays GTK 3's message dialogs out as NovaOS's own; it is looked for next
/// to `nova-comp`. Runs before anything is started.
pub fn load_gtk_module() {
    let Some(module) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("libnova_gtk3_module.so"))).filter(|m| m.exists()) else {
        tracing::info!("no nova-gtk3-module beside nova-comp: GTK dialogs keep GTK's layout");
        return;
    };
    let module = module.to_string_lossy().into_owned();
    let modules = match std::env::var("GTK_MODULES") {
        Ok(others) if others.split(':').any(|m| m == module) => return,
        Ok(others) if !others.is_empty() => format!("{others}:{module}"),
        _ => module,
    };
    std::env::set_var("GTK_MODULES", modules);
}

impl NovaState {
    /// Other apps follow NovaOS's mode, accent and the switch in Settings;
    /// nothing is done while all three stay as they are.
    pub fn refresh_app_look(&mut self) {
        let accent = self.shell.base().accent_option(self.settings.look()).id.clone();
        let key = self.settings.app_look().then(|| (self.shell.mode(), accent.clone()));
        let mode = self.shell.mode();
        let (shell, settings) = (&self.shell, &self.settings);
        let look = || {
            let mut theme = shell.theme().clone();
            // The accent as chosen, not halfway through its recolouring.
            theme.accent.chosen = shell.base().accent_option(settings.look()).gradient;
            Look { theme, mode, accent }
        };
        if self.app_look.want(key, look) {
            self.push_xsettings();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// A toolkit that reports what it was asked.
    struct Probe(Mutex<mpsc::Sender<String>>);

    impl Toolkit for Probe {
        fn apply(&self, look: &Look) -> std::io::Result<()> {
            let _ = self.0.lock().unwrap().send(format!("apply {:?} {}", look.mode, look.accent));
            Ok(())
        }
        fn clear(&self) -> std::io::Result<()> {
            let _ = self.0.lock().unwrap().send("clear".into());
            Ok(())
        }
    }

    fn theme() -> Theme {
        Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
    }

    fn look(mode: Mode, accent: &str) -> Look {
        Look { theme: theme(), mode, accent: accent.into() }
    }

    fn probe(allowed: bool) -> (AppLook, mpsc::Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        (AppLook::with(allowed, vec![Box::new(Probe(Mutex::new(tx)))]), rx)
    }

    fn heard(rx: &mpsc::Receiver<String>) -> String {
        rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the worker ran")
    }

    #[test]
    fn a_new_look_is_handed_over_once() {
        let (mut a, rx) = probe(true);
        let key = Some((Mode::Dark, "violet".to_string()));
        assert!(a.want(key.clone(), || look(Mode::Dark, "violet")));
        assert_eq!(heard(&rx), "apply Dark violet");
        assert!(!a.want(key, || unreachable!("the same look is not made again")));
        assert_eq!(a.theme_name().as_deref(), Some("NovaOS-dark-violet"));
        assert!(a.want(None, || unreachable!()));
        assert_eq!(heard(&rx), "clear");
        assert_eq!(a.theme_name(), None);
    }

    #[test]
    fn a_session_that_may_not_style_apps_touches_nothing() {
        let (mut a, rx) = probe(false);
        assert!(!a.want(Some((Mode::Light, "rose".into())), || unreachable!()));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(200)).is_err());
        let (mut a, rx) = probe(true);
        assert!(!a.want(None, || unreachable!()), "switched off before anything was styled: nothing to clear");
        assert!(rx.recv_timeout(std::time::Duration::from_millis(200)).is_err());
    }

    #[test]
    fn the_newest_look_wins_and_the_worker_ends() {
        let (mut a, rx) = probe(true);
        for (i, accent) in ["indigo", "violet", "rose"].into_iter().enumerate() {
            let mode = if i % 2 == 0 { Mode::Light } else { Mode::Dark };
            a.want(Some((mode, accent.into())), || look(mode, accent));
        }
        let mut last = String::new();
        while let Ok(line) = rx.recv_timeout(std::time::Duration::from_millis(500)) {
            last = line;
        }
        assert_eq!(last, "apply Light rose");
        assert!(!a.busy.load(Ordering::Acquire), "no thread is left waiting");
    }
}

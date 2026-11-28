// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pinned windows: a way to a window from any desktop, in a pill of the
//! top bar left of the tray. The list is data ([`book`]) kept in a file
//! ([`store`]); here it meets the compositor. Windows bind to their pins as
//! they open and let go as they close; a click or Super+1…9 goes to the
//! window, or starts its program again on its desktop; a window dragged by
//! its title bar up into the bar is pinned when let go ([`drag`]); the
//! right button opens the pin's menu, with the program's tray menu after
//! NovaOS's lines ([`menu`]). A program with a pinned open window leaves the
//! tray: its pin stands for it. Nothing here runs between these events.

mod book;
mod drag;
mod menu;
mod store;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use book::{Book, Pin, Start};
use nova_core::{Command, WindowId};
use nova_shell_ui::{PinDrop, PinView, TrayIcon};
use std::collections::HashMap;
use store::{JsonFile, PinStore};

pub use book::MAX;

pub struct Pins {
    book: Book,
    store: Box<dyn PinStore>,
    /// The window being dragged into the bar, and what the bar offers it.
    drop: Option<(WindowId, PinDrop)>,
    /// The processes of the pinned open windows, asked once as each binds:
    /// their tray icons step aside.
    pids: HashMap<WindowId, u32>,
}

impl Pins {
    /// The pins kept in `pins.json`, none bound until their windows show.
    pub fn new() -> Self {
        Self::with(Box::new(JsonFile::new()))
    }

    fn with(store: Box<dyn PinStore>) -> Self {
        Self { book: Book::new(store.load()), store, drop: None, pids: HashMap::new() }
    }

    fn save(&self) {
        self.store.save(self.book.pins());
    }

    /// The app ids pinned: their icons are kept while no window shows them.
    pub fn apps(&self) -> impl Iterator<Item = &str> {
        self.book.pins().iter().map(|p| p.app_id.as_str())
    }

    /// What the bar offers a window dragged into it.
    pub fn drop(&self) -> PinDrop {
        self.drop.map_or(PinDrop::None, |(_, d)| d)
    }
}

/// How a window of `app_id`, run by the command line `argv`, starts again:
/// NovaOS's own command for its programs that have one per desktop, else
/// the command line (Electron joins it into one string: split again).
fn start_of(app_id: &str, argv: Vec<String>) -> Start {
    if let Some(cmd) = ["claude", "terminal", "browser"].into_iter().find(|cmd| nova_apps::launched_by(cmd, app_id)) {
        return Start::Command(cmd.into());
    }
    match argv.as_slice() {
        [] => Start::Unknown,
        [one] if one.contains(' ') => match one.split_whitespace().map(String::from).collect::<Vec<_>>() {
            // Nothing but spaces: no command to run again.
            words if words.is_empty() => Start::Unknown,
            words => Start::Argv(words),
        },
        _ => Start::Argv(argv),
    }
}

impl NovaState {
    /// What the bar shows of the pins.
    pub fn pins_view(&self) -> Vec<PinView> {
        let d = self.wm.desktop();
        let looks = self.shell.looks().all();
        self.pins
            .book
            .pins()
            .iter()
            .enumerate()
            .map(|(i, pin)| {
                let window = self.pins.book.window(i).and_then(|id| d.window(id));
                let look = looks.iter().find(|l| l.app_id == pin.app_id);
                PinView {
                    icon: look.and_then(|l| l.icon.clone()),
                    name: look.map_or_else(|| pin.name.clone(), |l| l.name.clone()),
                    desk: window.map_or(pin.desk, |w| w.workspace),
                    live: window.is_some(),
                }
            })
            .collect()
    }

    /// The tray's icons the bar shows: those of programs with a pinned
    /// open window step aside for the pin.
    pub fn tray_shown(&self) -> Vec<TrayIcon> {
        let pinned = &self.pins.pids;
        let stays = |t: &&TrayIcon| pinned.is_empty() || self.tray.pid(t.id).is_none_or(|pid| !pinned.values().any(|p| *p == pid));
        let mut shown: Vec<TrayIcon> = self.tray.icons().iter().filter(stays).cloned().collect();
        // Turned by the bar's «+3»: the icons it had no room for come last, where it shows them.
        let turned = self.tray.turned_of(shown.len());
        shown.rotate_left(turned);
        shown
    }

    /// The bar's «+3» was clicked, `hidden` icons left out: the tray turns to them.
    pub(crate) fn tray_turn(&mut self, hidden: usize) {
        let shown = self.tray_shown().len();
        self.tray.turn(hidden, shown);
        self.frame.redraw(Redraw::Pins);
    }

    /// Window `id` is pinned.
    pub fn window_pinned(&self, id: WindowId) -> bool {
        self.pins.book.of(id).is_some()
    }

    /// Pins window `id` at the end of the bar; a toast says when it is full.
    pub fn pin_window(&mut self, id: WindowId) {
        let Some(workspace) = self.wm.desktop().window(id).map(|w| w.workspace) else { return };
        let app_id = self.wm.app_id(id).to_owned();
        let argv = self.window_pid(id).and_then(|pid| i32::try_from(pid).ok()).map(crate::lock::cmdline).unwrap_or_default();
        let argv = argv.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let name = Some(nova_apps::app_name(&app_id)).filter(|n| !n.is_empty()).unwrap_or_else(|| app_id.clone());
        let pin = Pin { start: start_of(&app_id, argv), app_id, desk: workspace, name };
        match self.pins.book.pin(id, pin) {
            Some(i) => {
                let app_id = self.wm.app_id(id).to_owned();
                tracing::info!(i, app_id, workspace, "pins: window pinned");
                self.want_look(&app_id);
                self.pins_bound(id);
                self.pins.save();
                self.frame.redraw(Redraw::Pins);
            }
            None => self.toast(format!("В панели уже {MAX} окон: открепите одно")),
        }
    }

    /// Takes pin `i` away.
    pub fn unpin(&mut self, i: usize) {
        if let Some(id) = self.pins.book.window(i) {
            self.pins.pids.remove(&id);
        }
        if let Some(pin) = self.pins.book.unpin(i) {
            tracing::info!(i, app_id = pin.app_id, "pins: unpinned");
            self.pins.save();
            self.frame.redraw(Redraw::Pins);
        }
    }

    /// Takes window `id`'s pin away.
    pub fn unpin_window(&mut self, id: WindowId) {
        if let Some(i) = self.pins.book.of(id) {
            self.unpin(i);
        }
    }

    /// Pin `i` one place to the left.
    pub fn pin_left(&mut self, i: usize) {
        if self.pins.book.move_left(i) {
            self.pins.save();
            self.frame.redraw(Redraw::Pins);
        }
    }

    /// A window got its app id: a pale pin of its app on its desktop now
    /// stands for it.
    pub fn pins_window_opened(&mut self, id: WindowId) {
        let Some(workspace) = self.wm.desktop().window(id).map(|w| w.workspace) else { return };
        let app_id = self.wm.app_id(id).to_owned();
        if self.pins.book.opened(id, &app_id, workspace).is_some() {
            self.pins_bound(id);
            self.frame.redraw(Redraw::Pins);
        }
    }

    /// Window `id` is closing (still known): its pin goes pale.
    pub fn pins_window_closed(&mut self, id: WindowId) {
        if self.pins.book.of(id).is_none() {
            return;
        }
        let workspace = self.wm.desktop().window(id).map(|w| w.workspace);
        self.pins.pids.remove(&id);
        if self.pins.book.closed(id, workspace) {
            self.pins.save();
        }
        self.frame.redraw(Redraw::Pins);
    }

    /// Window `id` now stands for a pin: its process is remembered.
    fn pins_bound(&mut self, id: WindowId) {
        if let Some(pid) = self.window_pid(id) {
            self.pins.pids.insert(id, pid);
        }
    }

    /// A click on pin `i`, or Super+`i + 1`: its window, on its desktop;
    /// without one its program starts there.
    pub fn pin_go(&mut self, i: usize) {
        let Some(pin) = self.pins.book.pins().get(i).cloned() else { return };
        if let Some(id) = self.pins.book.window(i).filter(|&id| self.wm.desktop().window(id).is_some()) {
            tracing::info!(i, ?id, "pins: to the window");
            self.activate_window(id);
            return;
        }
        tracing::info!(i, desk = pin.desk, start = ?pin.start, "pins: no window, starting the program");
        if pin.desk < self.wm.desktop().workspace_count() && pin.desk != self.wm.desktop().active_workspace() {
            self.exec(Command::SwitchWorkspace(pin.desk));
        }
        match pin.start {
            Start::Command(cmd) => match cmd.as_str() {
                "claude" => self.open_or_launch("claude"),
                "terminal" => self.open_or_launch("terminal"),
                "browser" => self.open_or_launch("browser"),
                _ => {}
            },
            Start::Argv(argv) => self.launch_exec(&pin.name, argv),
            Start::Unknown => self.toast(format!("{}: не знаю, как запустить снова", pin.name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_starts_again_as_it_ran() {
        assert_eq!(start_of("Claude", vec!["/opt/Claude/claude".into(), "--user-data-dir=/x/Claude-2".into()]), Start::Command("claude".into()), "a profile per desktop: NovaOS's command");
        assert_eq!(start_of("org.telegram.desktop", vec!["telegram-desktop".into(), "--".into()]), Start::Argv(vec!["telegram-desktop".into(), "--".into()]));
        assert_eq!(start_of("slack", vec!["/usr/lib/slack/slack --enable-features=x".into()]), Start::Argv(vec!["/usr/lib/slack/slack".into(), "--enable-features=x".into()]), "Electron's one string");
        assert_eq!(start_of("gone", Vec::new()), Start::Unknown);
        assert_eq!(start_of("blank", vec!["   ".into()]), Start::Unknown, "a command line of spaces is no command");
    }

    #[test]
    fn pins_come_from_the_store_and_go_back_to_it() {
        let kept = store::Memory::default();
        kept.save(&[Pin { app_id: "a".into(), desk: 1, name: "A".into(), start: Start::Unknown }]);
        let mut pins = Pins::with(Box::new(kept.clone()));
        assert_eq!(pins.apps().collect::<Vec<_>>(), ["a"]);
        assert_eq!(pins.drop(), PinDrop::None);
        pins.book.pin(WindowId(4), Pin { app_id: "b".into(), desk: 0, name: "B".into(), start: Start::Unknown });
        pins.save();
        assert_eq!(kept.0.borrow().len(), 2);
    }
}

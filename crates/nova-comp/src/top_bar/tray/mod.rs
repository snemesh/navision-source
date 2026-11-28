// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system tray: programs without a window as icons in the top bar,
//! from the `nova-trayd` service ([`nova_tray`]), the StatusNotifierItem
//! watcher and host of the session bus. It starts with the desktop, before
//! the programs (`--spawn`, autostart), so that they find a watcher when
//! they make their icon; it comes back after a crash ([`RESTARTS`] a
//! minute at most), and the programs register again when they see the
//! watcher return. Its lines wake the loop; nothing here polls or touches
//! D-Bus. Clicks and the menu are [`clicks`], the control socket [`ipc`].

mod activation;
mod clicks;
mod ipc;
mod order;
mod pin_menu;
mod raise;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_core::OutputId;
use nova_paint::Bitmap;
use nova_shell_ui::{TrayIcon, TrayMenuView, TRAY_ICON};
use nova_tray::{Event, Link, Menu, Pixels, Program};
use smithay::reexports::calloop::{
    generic::Generic,
    timer::{TimeoutAction, Timer},
    Interest, LoopHandle, Mode, PostAction,
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Crashes in [`nova_child::CRASH_WINDOW`] (a minute) after which the service is given up for the session.
const RESTARTS: usize = 3;
/// How long after a crash it is started again.
const RESTART_AFTER: Duration = Duration::from_secs(1);

/// A tray icon's menu while it is open.
pub struct OpenMenu {
    pub item: u64,
    /// Where it was opened: drawn there only.
    pub output: OutputId,
    /// `None` until the program has told it.
    pub menu: Option<Menu>,
    /// The submenus open, by the id of the line that opened each.
    pub open: Vec<i32>,
    /// Opened from a pin: the pin, and NovaOS's lines of it, which go
    /// before the program's ([`pin_menu`]).
    pub pin: Option<(usize, Vec<nova_tray::MenuItem>)>,
}

pub struct Tray {
    link: Link,
    /// The icons the bar shows: the items not passive, with their pictures.
    icons: Vec<TrayIcon>,
    /// The pixels behind each picture: a picture that did not change keeps
    /// its bitmap, and so its texture.
    pictures: HashMap<u64, (Pixels, Bitmap)>,
    /// The desktop of each icon's profile ([`order`]), read once per icon.
    desks: HashMap<u64, Option<usize>>,
    menu: Option<OpenMenu>,
    /// When the service was lost lately.
    crashes: nova_child::Restarts,
    /// Control-socket clients waiting for the menu of an icon.
    menu_waiters: Vec<(u64, u64)>,
    /// The wheel's travel not yet a whole step, over the icon it is on.
    wheel: (u64, f64, f64),
    /// The process of the icon clicked last, and when: its windows may
    /// take focus for a moment, on whatever desktop they are.
    clicked: Option<(u32, Instant)>,
    /// How far the bar's icons are turned ([`Self::turn`]), and of how
    /// many: the bar has no room for all, and its «+3» was clicked.
    turned: (usize, usize),
}

impl Tray {
    /// An icon's menu is open (Esc closes it).
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn new(handle: LoopHandle<'static, NovaState>) -> Self {
        let watch = move |w: nova_tray::Watch| {
            let generation = w.generation;
            let source = Generic::new(w.lines, Interest::READ, Mode::Level);
            handle
                .insert_source(source, move |_, pipe, state| {
                    let keep = state.tray.link.readable(generation, pipe);
                    state.tray_events();
                    Ok(if keep { PostAction::Continue } else { PostAction::Remove })
                })
                .map_err(|e| tracing::warn!(error = %e.error, "tray: cannot watch nova-trayd"))
                .is_ok()
        };
        Self {
            link: Link::new(Program::find("nova-trayd"), watch),
            icons: Vec::new(),
            pictures: HashMap::new(),
            desks: HashMap::new(),
            menu: None,
            crashes: nova_child::Restarts::new(RESTARTS, nova_child::CRASH_WINDOW),
            menu_waiters: Vec::new(),
            wheel: (0, 0.0, 0.0),
            clicked: None,
            turned: (0, 0),
        }
    }

    /// Process `pid` had its icon clicked less than `ttl` ago.
    pub fn clicked_lately(&self, pid: u32, ttl: Duration) -> bool {
        self.clicked.is_some_and(|(p, at)| p == pid && at.elapsed() < ttl)
    }

    /// The process of icon `id`, when the bus told it.
    pub fn pid(&self, id: u64) -> Option<u32> {
        self.link.item(id).and_then(|i| i.pid)
    }

    /// The icon of process `pid` that has a menu.
    pub fn item_of(&self, pid: u32) -> Option<u64> {
        self.link.items().iter().find(|i| i.pid == Some(pid) && i.menu).map(|i| i.id)
    }

    /// The bar's «+3» was clicked while it showed the last of `shown`
    /// icons and left the first `hidden` out: those go to the end, where
    /// the bar shows them, and the ones shown wait their turn.
    pub fn turn(&mut self, hidden: usize, shown: usize) {
        if shown == 0 {
            return;
        }
        let from = self.turned_of(shown);
        self.turned = ((from + hidden) % shown, shown);
    }

    /// How far a list of `shown` icons is turned: not at all once their
    /// number changed (a program came or went: the order starts anew).
    pub fn turned_of(&self, shown: usize) -> usize {
        if self.turned.1 == shown { self.turned.0 } else { 0 }
    }

    /// The icons the bar shows, in the order the programs came; copies of
    /// one program by their desktop ([`order`]).
    pub fn icons(&self) -> &[TrayIcon] {
        &self.icons
    }

    /// The bar's icons again from the items: pictures that did not change
    /// keep their bitmaps.
    fn refresh(&mut self) {
        let items = self.link.items();
        self.pictures.retain(|id, _| items.iter().any(|i| i.id == *id && i.icon.is_some()));
        let mut icons = Vec::new();
        for item in items.iter().filter(|i| i.status.shown()) {
            let icon = item.icon.as_ref().map(|px| match self.pictures.get(&item.id) {
                Some((had, bitmap)) if had == px => bitmap.clone(),
                _ => {
                    let bitmap = Bitmap::new(px.size, px.size, px.rgba.clone());
                    self.pictures.insert(item.id, (px.clone(), bitmap.clone()));
                    bitmap
                }
            });
            icons.push(TrayIcon { id: item.id, icon, name: item.name().to_string() });
        }
        self.desks.retain(|id, _| icons.iter().any(|i| i.id == *id));
        for item in items.iter().filter(|i| icons.iter().any(|t| t.id == i.id)) {
            self.desks.entry(item.id).or_insert_with(|| order::desk_of(item.pid));
        }
        order::arrange(&mut icons, |id| self.desks.get(&id).copied().flatten());
        self.icons = icons;
    }

}

impl NovaState {
    /// Starts the tray with the desktop.
    pub fn tray_start(&mut self) {
        self.tray_rescale();
        if self.tray.link.start() {
            tracing::info!(pid = self.tray.link.pid(), "tray: started nova-trayd");
        }
    }

    /// The monitors' scales or the theme changed: icons are asked for at
    /// the largest scale, symbolic ones in the bar's text colour.
    pub fn tray_rescale(&mut self) {
        let scale = self.wm.heads().iter().map(|h| h.output.current_scale().fractional_scale()).fold(1.0, f64::max);
        let [r, g, b, _] = self.shell.theme().palette(self.shell.mode()).text.to_rgba8();
        self.tray.link.configure((TRAY_ICON as f64 * scale).ceil() as u32, Some([r, g, b]));
    }

    /// The menu open on `output`, once the program has told it.
    pub fn tray_menu_view(&self, output: OutputId) -> Option<TrayMenuView<'_>> {
        let open = self.tray.menu.as_ref().filter(|m| m.output == output)?;
        Some(TrayMenuView { item: open.item, pin: open.pin.as_ref().map(|(i, _)| *i), menu: open.menu.as_ref()?, open: &open.open })
    }

    /// Takes in what the link says: redraws, answers waiting clients.
    pub fn tray_events(&mut self) {
        let events: Vec<Event> = self.tray.link.events().collect();
        for event in events {
            match event {
                Event::Changed => {
                    self.tray.refresh();
                    // A menu of an icon that went away goes too (a pin's
                    // own lines have no icon: item 0).
                    if let Some(id) = self.tray.menu.as_ref().map(|m| m.item).filter(|id| *id != 0 && self.tray.link.item(*id).is_none()) {
                        self.tray_close_menu(id);
                    }
                    self.frame.redraw(Redraw::Tray);
                }
                Event::Menu { id, menu } => self.tray_menu_came(id, menu),
                Event::MenuFailed { id, error } => self.tray_menu_failed(id, error),
                Event::Lost => self.tray_lost(),
            }
        }
    }

    fn tray_lost(&mut self) {
        self.tray.menu = None;
        for (client, _) in std::mem::take(&mut self.tray.menu_waiters) {
            self.ipc_reply(client, nova_ipc::Message::Error { message: "служба трея nova-trayd остановилась".into() });
        }
        if !self.tray.crashes.crashed(Instant::now()) {
            tracing::warn!("tray: nova-trayd keeps crashing, giving up until NovaOS restarts");
            return;
        }
        let timer = self.loop_handle.insert_source(Timer::from_duration(RESTART_AFTER), |_, _, state| {
            state.tray_start();
            TimeoutAction::Drop
        });
        if let Err(err) = timer {
            tracing::warn!(error = %err.error, "tray: cannot time nova-trayd's restart");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    /// A tray whose service is `sh -c script`, and the pipe it handed out.
    fn tray(script: &str) -> (Tray, Rc<RefCell<Option<nova_tray::Watch>>>) {
        let pipe = Rc::new(RefCell::new(None));
        let handed = pipe.clone();
        let program = Program { path: "sh".into(), args: vec!["-c".into(), script.into()] };
        let link = Link::new(program, move |w| {
            *handed.borrow_mut() = Some(w);
            true
        });
        let tray = Tray { link, icons: Vec::new(), pictures: HashMap::new(), desks: HashMap::new(), menu: None, crashes: nova_child::Restarts::new(RESTARTS, nova_child::CRASH_WINDOW), menu_waiters: Vec::new(), wheel: (0, 0.0, 0.0), clicked: None, turned: (0, 0) };
        (tray, pipe)
    }

    /// Reads what the service says until `done`.
    fn read_until(tray: &mut Tray, pipe: &Rc<RefCell<Option<nova_tray::Watch>>>, done: impl Fn(&Tray) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done(tray) {
            assert!(Instant::now() < deadline, "gave up waiting");
            let (generation, lines) = pipe.borrow().as_ref().map(|w| (w.generation, w.lines.try_clone().unwrap())).unwrap();
            tray.link.readable(generation, &lines);
            if tray.link.events().any(|e| e == Event::Changed) {
                tray.refresh();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn passive_icons_are_not_shown_and_pictures_keep_their_bitmaps() {
        let script = r#"echo '{"kind":"hello","protocol":1}'
            echo '{"kind":"item","item":{"id":1,"title":"Telegram","icon":{"size":1,"rgba":"AQIDBA=="}}}'
            echo '{"kind":"item","item":{"id":2,"app":"nm-applet","status":"passive"}}'
            read configure; read go
            echo '{"kind":"item","item":{"id":1,"title":"Telegram (3)","icon":{"size":1,"rgba":"AQIDBA=="}}}'
            echo '{"kind":"item","item":{"id":2,"app":"nm-applet","status":"needs_attention"}}'
            exec sleep 30"#;
        let (mut tray, pipe) = tray(script);
        assert!(tray.link.start());
        read_until(&mut tray, &pipe, |t| t.link.items().len() == 2);
        assert_eq!(tray.icons().iter().map(|i| i.id).collect::<Vec<_>>(), [1], "a passive icon is left out");
        let before = tray.icons()[0].icon.clone().unwrap();
        tray.link.send(&nova_tray::wire::Request::OpenMenu { id: 1 });
        read_until(&mut tray, &pipe, |t| t.icons().len() == 2);
        assert_eq!(tray.icons()[0].name, "Telegram (3)");
        assert_eq!(tray.icons()[0].icon.as_ref(), Some(&before), "the same pixels keep the same bitmap (and texture)");
        assert_eq!((tray.icons()[1].name.as_str(), tray.icons()[1].icon.is_none()), ("nm-applet", true));
    }

    #[test]
    fn a_service_that_keeps_crashing_is_given_up() {
        let (mut tray, _) = tray("exit 1");
        let t0 = Instant::now();
        for i in 0..RESTARTS {
            assert!(tray.crashes.crashed(t0 + Duration::from_secs(i as u64)), "crash {i} is forgiven");
        }
        assert!(!tray.crashes.crashed(t0 + Duration::from_secs(5)), "one too many in a minute");
        assert!(tray.crashes.crashed(t0 + Duration::from_secs(200)), "an old crash is forgotten");
    }
    /// #1037: the bar's «+3» turns the tray to the icons it left out, round
    /// and round, and the order starts anew when a program comes or goes.
    #[test]
    fn the_tray_turns_to_the_icons_left_out_and_starts_anew_when_their_number_changes() {
        let (mut tray, _) = tray("exit 1");
        assert_eq!(tray.turned_of(10), 0);
        tray.turn(4, 10);
        assert_eq!(tray.turned_of(10), 4, "the four left out come last");
        tray.turn(4, 10);
        tray.turn(4, 10);
        assert_eq!(tray.turned_of(10), 2, "round to the first again");
        assert_eq!(tray.turned_of(9), 0, "one went: the order as the programs came");
        tray.turn(3, 0);
        assert_eq!(tray.turned_of(0), 0);
    }

}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The app's own pages around a session: the list of servers, the sheet
//! that adds one, the steps of a start and «Развернуть» (its sheet and
//! the install's page). Which one shows ([`View`]), what
//! a press on it does ([`crate::ui::Act`]) and what keys do in the sheet's
//! fields. The pages themselves are laid out by [`crate::ui`].

use crate::deploying::{Deploying, Step};
use crate::live::Live;
use crate::ui::{add, connect, deploy, list, Act, Look, Page};
use nova_edit::{command, Clip, Command, Lines, Mods};
use nova_paint::Measure;
use nova_raster::text::TextShaper;
use nova_remote_client::servers::FileStore;
use nova_remote_client::{Servers, State};
use nova_theme::{Mode, Theme};
use std::time::Instant;
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Which page shows.
#[derive(Debug)]
pub enum View {
    List,
    Add(Box<add::Form>),
    /// The steps of a start, until the session is live.
    Connecting,
    /// «Развернуть»'s sheet: the sudo password.
    DeploySheet(Box<deploy::Sheet>),
    /// The install's page.
    Deploying,
}

/// The text shaper as the pages measure with it.
struct Shaped<'a>(&'a mut TextShaper);

impl Measure for Shaped<'_> {
    fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
        self.0.measure(text, style)
    }
}

pub struct Pages {
    pub view: View,
    servers: Servers,
    store: FileStore,
    mods: ModifiersState,
    /// The install under way, or the last one that failed; one at a time.
    deploying: Option<Deploying>,
}

impl Pages {
    pub fn new(servers: Servers, store: FileStore) -> Self {
        Self { view: View::List, servers, store, mods: ModifiersState::default(), deploying: None }
    }

    pub fn modifiers(&mut self, mods: ModifiersState) {
        self.mods = mods;
    }

    /// The page as it is now.
    pub fn build(&self, theme: &Theme, mode: Mode, size: (f32, f32), live: &Live, shaper: &mut TextShaper) -> Page {
        let look = Look { theme, mode };
        let m = &mut Shaped(shaper);
        match &self.view {
            View::List => self.list(&look, size, live, m),
            View::Add(form) => {
                let under = self.list(&look, size, live, m);
                add::build(&look, size, form, under, m)
            }
            View::DeploySheet(sheet) => {
                let under = self.list(&look, size, live, m);
                deploy::sheet(&look, size, sheet, under, m)
            }
            View::Deploying => match &self.deploying {
                Some(d) => deploy::page(&look, size, &d.server, &d.now, m),
                None => self.list(&look, size, live, m),
            },
            View::Connecting => {
                let (name, host) = live.server.as_ref().map_or(("", ""), |s| (s.name.as_str(), s.ssh.as_str()));
                if live.session.restarting() {
                    connect::restarting(&look, size, name, host, live.state(), m)
                } else {
                    connect::build(&look, size, name, host, live.state(), live.failed_at, m)
                }
            }
        }
    }

    fn list(&self, look: &Look, size: (f32, f32), live: &Live, m: &mut dyn Measure) -> Page {
        let rows: Vec<list::Row> = self
            .servers
            .list
            .iter()
            .map(|server| {
                let current = live.server.as_ref().is_some_and(|s| s.name == server.name);
                let deploying = self.deploying.as_ref().filter(|d| d.server.name == server.name).map(|d| &d.now);
                let status = match live.state() {
                    _ if !current && deploying.is_some() => match deploying {
                        Some(deploy::Now::Running(p)) => list::Status::Deploying(p.step.clone()),
                        Some(deploy::Now::Failed(why)) => list::Status::Failed(why.clone()),
                        None => list::Status::Idle,
                    },
                    _ if !current => list::Status::Idle,
                    State::Live { .. } => list::Status::Live,
                    State::Ssh | State::Connecting | State::Lost { .. } => list::Status::Connecting,
                    State::Failed(why) => list::Status::Failed(why.clone()),
                    State::Idle => list::Status::Idle,
                };
                list::Row { server, status }
            })
            .collect();
        list::build(look, size, &rows, m)
    }

    /// The banner over a session whose link dropped.
    pub fn lost(&self, theme: &Theme, mode: Mode, size: (f32, f32), name: &str, shaper: &mut TextShaper) -> Page {
        connect::lost(&Look { theme, mode }, size, name, Page::default(), &mut Shaped(shaper))
    }

    /// A press on the page did `act`.
    pub fn act(&mut self, act: Act, live: &mut Live, now: Instant) {
        match act {
            Act::Add => self.view = View::Add(Box::default()),
            Act::Cancel => {
                if matches!(self.view, View::Connecting) {
                    live.disconnect(now);
                }
                self.view = View::List;
            }
            Act::Edit(name) => {
                if let Some(server) = self.servers.get(&name) {
                    self.view = View::Add(Box::new(add::Form::edit(server)));
                }
            }
            Act::Password => {}
            Act::Focus(input) => {
                if let View::Add(form) = &mut self.view {
                    form.focus = input;
                }
            }
            Act::Save => self.save(live, now),
            Act::Deploy(name) => self.deploy(&name),
            Act::StartDeploy => self.start_deploy(live),
            Act::Connect(name) => {
                if let Some(server) = self.servers.get(&name).cloned() {
                    live.connect(server, now);
                    self.view = View::Connecting;
                }
            }
            Act::Remove(name) => {
                if live.server.as_ref().is_some_and(|s| s.name == name) {
                    live.disconnect(now);
                }
                self.servers.remove(&name);
                self.keep();
            }
            Act::Disconnect => {
                live.disconnect(now);
                self.view = View::List;
            }
        }
    }

    /// «Добавить и подключиться»: the sheet's server kept and started;
    /// «Сохранить»: the server changed, back to the list.
    fn save(&mut self, live: &mut Live, now: Instant) {
        let View::Add(form) = &mut self.view else { return };
        match (form.server(), form.editing.clone()) {
            (Ok(server), Some(old)) => {
                if live.server.as_ref().is_some_and(|s| s.name == old) {
                    live.disconnect(now);
                }
                self.servers.replace(&old, server);
                self.keep();
                self.view = View::List;
            }
            (Ok(server), None) => {
                self.servers.put(server.clone());
                self.keep();
                live.connect(server, now);
                self.view = View::Connecting;
            }
            (Err(why), _) => form.error = Some(why),
        }
    }

    /// A press at `x` in the field it hit (`r`, what [`Act`] it does), or a
    /// drag from it (`extend`): the caret goes there.
    pub fn place(&mut self, act: &Act, r: nova_anim::RectF, x: f32, extend: bool, look: &Look, shaper: &mut TextShaper) {
        let m = &mut Shaped(shaper);
        let (field, how) = match (&mut self.view, act) {
            (View::Add(form), Act::Focus(input)) => (form.field(*input), add::how(*input)),
            (View::DeploySheet(sheet), Act::Password) => (&mut sheet.password, deploy::HOW),
            _ => return,
        };
        let at = crate::ui::field::caret_at(look, field, &how, r, x, m);
        field.place(at, extend);
    }

    /// «Развернуть» on `name`: the page of an install that runs, else the sheet.
    fn deploy(&mut self, name: &str) {
        if self.deploying.as_ref().is_some_and(Deploying::running) {
            self.view = View::Deploying;
        } else if let Some(server) = self.servers.get(name).cloned() {
            self.view = View::DeploySheet(Box::new(deploy::Sheet::new(server)));
        }
    }

    /// The sheet's «Развернуть»: the install starts on a worker.
    fn start_deploy(&mut self, live: &Live) {
        let View::DeploySheet(sheet) = &mut self.view else { return };
        // Empty is fine: a server whose sudo asks no password (NOPASSWD).
        let password = sheet.password.text().to_owned();
        self.deploying = Some(Deploying::start(sheet.server.clone(), password, live.waker()));
        self.view = View::Deploying;
    }

    /// The install has news: a line, or its end. Installed, it connects.
    pub fn deployed(&mut self, step: Step, live: &mut Live, now: Instant) {
        let Some(d) = &mut self.deploying else { return };
        match step {
            Step::Line(line) => d.line(&line),
            Step::Done(Ok(())) => {
                let server = d.server.clone();
                self.deploying = None;
                live.connect(server, now);
                self.view = View::Connecting;
            }
            Step::Done(Err(why)) => {
                tracing::warn!(%why, "remote: deploy failed");
                d.now = deploy::Now::Failed(why.to_string());
            }
        }
    }

    fn keep(&self) {
        if let Err(err) = self.servers.save(&self.store) {
            tracing::warn!(%err, "remote: the list of servers could not be saved");
        }
    }

    /// A key on a page; true when the page changed.
    pub fn key(&mut self, event: &KeyEvent, live: &mut Live, now: Instant) -> bool {
        if event.state != ElementState::Pressed {
            return false;
        }
        let mods = Mods { cmd: self.mods.super_key() || self.mods.control_key(), alt: self.mods.alt_key(), shift: self.mods.shift_key() };
        if !matches!(self.view, View::Add(_) | View::DeploySheet(_)) {
            if event.logical_key == Key::Named(NamedKey::Escape) && matches!(self.view, View::Connecting | View::Deploying) {
                self.act(Act::Cancel, live, now);
                return true;
            }
            return false;
        }
        let key = match &event.logical_key {
            Key::Named(NamedKey::Enter) => {
                let act = if matches!(self.view, View::Add(_)) { Act::Save } else { Act::StartDeploy };
                self.act(act, live, now);
                return true;
            }
            Key::Named(NamedKey::Escape) => {
                self.view = View::List;
                return true;
            }
            Key::Named(NamedKey::Tab) => {
                if let View::Add(form) = &mut self.view {
                    form.next();
                }
                return true;
            }
            Key::Named(NamedKey::ArrowLeft) => nova_edit::Key::Left,
            Key::Named(NamedKey::ArrowRight) => nova_edit::Key::Right,
            Key::Named(NamedKey::Home) => nova_edit::Key::Home,
            Key::Named(NamedKey::End) => nova_edit::Key::End,
            Key::Named(NamedKey::Backspace) => nova_edit::Key::Backspace,
            Key::Named(NamedKey::Delete) => nova_edit::Key::Delete,
            Key::Named(NamedKey::Space) => nova_edit::Key::Char(' '),
            Key::Character(s) => match s.chars().next() {
                Some(c) => nova_edit::Key::Char(c),
                None => return false,
            },
            _ => return false,
        };
        let secret = matches!(self.view, View::DeploySheet(_));
        let field = match &mut self.view {
            View::Add(form) => form.focused(),
            View::DeploySheet(sheet) => &mut sheet.password,
            _ => return false,
        };
        match command(key, mods) {
            // A password is never copied out.
            Some(Command::Copy | Command::Cut) if secret => return false,
            Some(cmd) => {
                let lines = Lines::plain(field.text());
                match field.apply(&cmd, &lines) {
                    Some(Clip::Copy(text)) => crate::clipboard::set(&text),
                    Some(Clip::Paste) => {
                        let Some(text) = crate::clipboard::get() else { return false };
                        match &mut self.view {
                            View::Add(form) => form.paste(&text),
                            View::DeploySheet(sheet) => sheet.password.paste(text.lines().next().unwrap_or("")),
                            _ => {}
                        }
                    }
                    None => {}
                }
            }
            None => match (key, &event.text) {
                (nova_edit::Key::Char(_), Some(text)) if !mods.cmd => field.type_text(text),
                _ => return false,
            },
        }
        match &mut self.view {
            View::Add(form) => form.error = None,
            View::DeploySheet(sheet) => sheet.error = None,
            _ => {}
        }
        true
    }
}

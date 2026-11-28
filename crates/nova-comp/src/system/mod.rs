// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system state of the control centre — Wi‑Fi, Bluetooth, sound,
//! brightness, batteries — from the `nova-sysd` service ([`nova_system`]).
//! The service runs only while something wants the state: the control centre
//! while it is open, a request of the control socket for a moment. [`IDLE`]
//! after the last want it is stopped. Its lines wake the loop; nothing here
//! polls, and nothing here blocks: D-Bus, PipeWire and DDC are the service's.

pub mod bluetooth_page;
pub mod about;
pub mod gpu_check;
pub mod report_job;
pub mod wifi_join;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_ipc::Message;
use nova_system::{link, Change, Event, Link, Package, PairStep, Part, Program};
use smithay::reexports::calloop::{
    generic::Generic,
    timer::{TimeoutAction, Timer},
    Interest, LoopHandle, Mode, PostAction, RegistrationToken,
};
use std::time::Duration;

/// How long the service stays after the last want.
pub const IDLE: Duration = Duration::from_secs(10);
/// How long a request of the control socket waits for the state or a
/// change: less than its clients wait for a reply (5 s, nova-ipc). A state
/// read that is late answers with what is known; a late change says it may
/// still be going (it is not cancelled) and the state tells how it ends.
const ANSWER: Duration = Duration::from_secs(4);

/// Who shows the system state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Control,
    /// Settings → Мониторы: the brightness of monitors that answer DDC/CI.
    Monitors,
    Bluetooth,
    /// A popover of the top bar ([`crate::top_bar::pop`]).
    Pop,
    /// Settings → Wi‑Fi ([`crate::system::wifi_join`]).
    Wifi,
    /// Settings → Аккаунты: whether Wi‑Fi is on a network
    /// ([`crate::settings_page::accounts`]).
    Accounts,
    /// Settings → Звук: the outputs, inputs and programs' volumes
    /// ([`crate::settings_page::sounds`]).
    Sounds,
    /// Settings → Питание: the power profile ([`crate::settings_page`]).
    Power,
}

pub struct System {
    link: Link,
    /// Who shows the state (the control centre, Settings → Bluetooth): while
    /// anyone does, the service stays, and its changes are drawn.
    holders: Vec<Holder>,
    /// Settings → Bluetooth shows, and searches ([`crate::system::bluetooth_page`]).
    bluetooth_page: bool,
    /// Stops the service once nothing wants it.
    idle: Option<RegistrationToken>,
    /// Control-socket clients waiting for every part to be read, with the
    /// ticket of their request.
    readers: Vec<(u64, u64)>,
    tickets: u64,
    /// Clients waiting for a change: (client, change id).
    setters: Vec<(u64, u64)>,
    /// Removals of programs under way ([`crate::programs::manage`]): the
    /// service stays until they are over.
    removals: Vec<u64>,
    /// Brightness keys pressed before the service said who dims, added up,
    /// and when ([`crate::keyboard::system_keys`]).
    brightness_wait: crate::keyboard::system_keys::BrightnessWait,
    /// Wi‑Fi's search and the join waited for ([`crate::system::wifi_join`]).
    wifi: wifi_join::WifiJoin,
    /// Settings → Отчёт о системе ([`crate::system::report_job`]).
    report: report_job::ReportJob,
    /// The graphics driver's check at login ([`crate::system::gpu_check`]).
    gpu: gpu_check::GpuCheck,
}

impl System {
    /// What the service last told (brightness as the monitors have it; the
    /// control centre's view is [`NovaState::system_view`]).
    pub fn state(&self) -> &nova_system::SystemState {
        self.link.state()
    }

    /// The service runs.
    pub fn running(&self) -> bool {
        self.link.running()
    }

    /// The system report being made, or the last one.
    pub fn report(&self) -> &report_job::ReportJob {
        &self.report
    }

    /// The graphics driver's check at login and its fix.
    pub fn gpu(&self) -> &gpu_check::GpuCheck {
        &self.gpu
    }

    /// Brightness keys pressed before the service said who dims.
    pub fn brightness_wait(&mut self) -> &mut crate::keyboard::system_keys::BrightnessWait {
        &mut self.brightness_wait
    }

    /// `fake`: the headless backend's service pretends (`nova-sysd --fake`),
    /// so checks never switch off the real Wi‑Fi; `NOVA_SYSD_FAKE=desktop`
    /// pretends to be a desktop rather than the kit's laptop.
    pub fn new(handle: LoopHandle<'static, NovaState>, fake: bool) -> Self {
        let watch = move |w: nova_system::Watch| {
            let generation = w.generation;
            let source = Generic::new(w.lines, Interest::READ, Mode::Level);
            handle
                .insert_source(source, move |_, pipe, state| {
                    let keep = state.system.link.readable(generation, pipe);
                    state.system_events();
                    Ok(if keep { PostAction::Continue } else { PostAction::Remove })
                })
                .map_err(|e| tracing::warn!(error = %e.error, "system: cannot watch nova-sysd"))
                .is_ok()
        };
        let mut program = Program::find("nova-sysd");
        if fake {
            let shape = std::env::var("NOVA_SYSD_FAKE").unwrap_or_default();
            program = program.arg(if shape.is_empty() { "--fake".to_string() } else { format!("--fake={shape}") });
        }
        Self {
            link: Link::new(program, watch),
            holders: Vec::new(),
            bluetooth_page: false,
            idle: None,
            readers: Vec::new(),
            tickets: 0,
            setters: Vec::new(),
            removals: Vec::new(),
            brightness_wait: Default::default(),
            wifi: Default::default(),
            report: Default::default(),
            gpu: Default::default(),
        }
    }

    fn held(&self) -> bool {
        !self.holders.is_empty()
    }

    /// Someone waits for the service: a client, a removal, a pairing or a
    /// Wi‑Fi join that has not ended (closing Settings mid-pairing, or the
    /// popover mid-join, does not break it off).
    fn waiting(&self) -> bool {
        let state = self.link.state();
        let pairing = state.bluetooth.ready().and_then(|b| b.pairing.as_ref()).is_some_and(|p| !matches!(p.step, PairStep::Failed { .. }));
        let joining = state.wifi.ready().and_then(|w| w.joining.as_ref()).is_some_and(|j| j.step == nova_system::JoinStep::Connecting);
        !self.readers.is_empty() || !self.setters.is_empty() || !self.removals.is_empty() || pairing || joining
    }
}

impl report_job::Port for NovaState {
    fn job(&mut self) -> &mut report_job::ReportJob {
        &mut self.system.report
    }
    fn wait_for(&mut self, rx: smithay::reexports::calloop::channel::Channel<report_job::Made>) -> bool {
        use smithay::reexports::calloop::channel::Event;
        let watched = self.loop_handle.insert_source(rx, move |event, _, state| {
            if let Event::Msg(done) = event {
                report_job::made(state, done);
            }
        });
        watched.map_err(|e| tracing::warn!(error = %e.error, "report: cannot wait for nova-report")).is_ok()
    }
    fn wait_about(&mut self, rx: smithay::reexports::calloop::channel::Channel<nova_settings::report::About>) -> bool {
        use smithay::reexports::calloop::channel::Event;
        let watched = self.loop_handle.insert_source(rx, move |event, _, state| {
            if let Event::Msg(about) = event {
                report_job::about_read(state, about);
            }
        });
        watched.map_err(|e| tracing::warn!(error = %e.error, "report: cannot wait for what runs here")).is_ok()
    }
    fn spawn(&mut self, argv: Vec<std::ffi::OsString>) {
        let token = self.protocols.launch_token();
        let workspace = self.wm.desktop().active_workspace() + 1;
        crate::programs::launch::spawn_argv(&argv, &self.socket_name, workspace, Some(&token));
    }
    fn toast(&mut self, text: String) {
        NovaState::toast(self, text);
    }
    fn browser(&self) -> String {
        self.launch.resolve("browser").to_string()
    }
    fn touched(&mut self) {
        self.ipc_settings_touch();
        self.frame.redraw(Redraw::Settings);
    }
}

impl gpu_check::Port for NovaState {
    fn gpu(&mut self) -> &mut gpu_check::GpuCheck {
        &mut self.system.gpu
    }
    fn listen(&mut self, rx: smithay::reexports::calloop::channel::Channel<gpu_check::Heard>) -> bool {
        use smithay::reexports::calloop::channel::Event;
        let watched = self.loop_handle.insert_source(rx, move |event, _, state| {
            if let Event::Msg(what) = event {
                gpu_check::heard(state, what);
            }
        });
        watched.map_err(|e| tracing::warn!(error = %e.error, "gpu check: cannot wait for it")).is_ok()
    }
    fn shown(&mut self) {
        self.notices_changed();
    }
}

impl NovaState {
    /// `holder` shows the state from now on (`true`) or no longer (`false`):
    /// the service starts, and stops [`IDLE`] after the last holder lets go.
    pub fn system_hold(&mut self, holder: Holder, held: bool) {
        self.system.holders.retain(|h| *h != holder);
        if held {
            self.system.holders.push(holder);
            self.system.link.start();
        }
        self.system_touch();
    }

    /// The system as the control centre and agents see it: a monitor that
    /// does not answer DDC/CI shows NovaOS's own brightness.
    pub fn system_view(&self) -> std::borrow::Cow<'_, nova_system::SystemState> {
        let state = self.system.link.state();
        if !self.soft_brightness_in_use() {
            return std::borrow::Cow::Borrowed(state);
        }
        let mut state = state.clone();
        state.brightness = Part::Ready(nova_system::Brightness { percent: self.settings.soft_brightness(), displays: Vec::new() });
        std::borrow::Cow::Owned(state)
    }

    /// NovaOS draws the brightness itself: no monitor answered DDC/CI (or
    /// none was asked yet, at start).
    pub fn soft_brightness_in_use(&self) -> bool {
        !matches!(self.system.link.state().brightness, Part::Ready(_))
    }

    /// The brightness NovaOS dims the frame to.
    pub fn soft_brightness(&self) -> u8 {
        if self.soft_brightness_in_use() { self.settings.soft_brightness() } else { 100 }
    }

    /// A brightness change NovaOS makes itself (no DDC/CI): `true` when it took it.
    fn soft_set(&mut self, change: &Change, save: bool) -> bool {
        let Change::Brightness(v) = change else { return false };
        if !self.soft_brightness_in_use() {
            return false;
        }
        self.settings.set_soft_brightness((*v).min(100));
        if save {
            self.settings.save();
        }
        self.night_tick(std::time::Instant::now());
        true
    }

    /// Asks for a change, as the control centre does; it shows at once.
    /// `save`: a software brightness is kept now, not when a drag ends.
    pub fn system_set_saving(&mut self, change: Change, save: bool) {
        if self.soft_set(&change, save) {
            return;
        }
        self.system_set(change);
    }

    /// Asks for a change, as the control centre does; it shows at once.
    pub fn system_set(&mut self, change: Change) {
        if self.soft_set(&change, true) {
            return;
        }
        self.system.link.set(change);
        self.system_touch();
        self.system_events();
    }

    /// The state is wanted for a moment (a key): the service starts, and
    /// stops [`IDLE`] after.
    pub(crate) fn system_want(&mut self) {
        if self.system.link.start() {
            self.system_touch();
        }
    }

    /// Asks the service to remove `package`; [`NovaState::removal_done`]
    /// hears how it went. Returns the change's id.
    pub fn system_remove(&mut self, package: Package) -> u64 {
        let id = self.system.link.set(Change::Remove(package));
        self.system.removals.push(id);
        self.system_touch();
        id
    }

    /// The state is wanted now: (re)arms the stop, or drops it while held.
    fn system_touch(&mut self) {
        if let Some(token) = self.system.idle.take() {
            self.loop_handle.remove(token);
        }
        if self.system.held() || !self.system.link.running() {
            return;
        }
        let timer = self.loop_handle.insert_source(Timer::from_duration(IDLE), |_, _, state| {
            state.system.idle = None;
            if state.system.held() || state.system.waiting() {
                state.system_touch();
            } else {
                tracing::debug!("system: nothing wants the state, stopping nova-sysd");
                state.system.link.stop();
                state.system_events();
            }
            TimeoutAction::Drop
        });
        match timer {
            Ok(token) => self.system.idle = Some(token),
            Err(err) => tracing::warn!(error = %err.error, "system: cannot time nova-sysd's stop"),
        }
    }

    /// Takes in what the link says: redraws, answers waiting clients.
    pub fn system_events(&mut self) {
        let events: Vec<Event> = self.system.link.events().collect();
        for event in events {
            self.system_event(event);
        }
        // The service went away before every part was read.
        if !self.system.link.running() {
            for (client, _) in std::mem::take(&mut self.system.readers) {
                self.ipc_reply(client, Message::Error { message: link::DIED.into() });
            }
        }
    }

    fn system_event(&mut self, event: Event) {
        match event {
            Event::Changed => {
                // Settings → Bluetooth and Wi‑Fi show it.
                self.ipc_settings_touch();
                // The control centre shows it, «Программы» a removal's progress.
                if self.system.held() || !self.system.removals.is_empty() {
                    self.frame.redraw(Redraw::System);
                }
                // The indicator of a key shows what the service tells.
                if self.shell.hud().is_some() {
                    self.frame.redraw(Redraw::System);
                }
                self.brightness_heard();
                self.wifi_join_heard();
                self.stream_looks();
            }
            Event::Known => {
                let reply = self.system_reply();
                for (client, _) in std::mem::take(&mut self.system.readers) {
                    self.ipc_reply(client, reply.clone());
                }
            }
            Event::Applied { id, error } => {
                if let Some(i) = self.system.removals.iter().position(|r| *r == id) {
                    self.system.removals.remove(i);
                    self.removal_done(id, error.clone());
                }
                let (done, rest): (Vec<_>, Vec<_>) = self.system.setters.drain(..).partition(|(_, i)| *i == id);
                self.system.setters = rest;
                for (client, _) in done {
                    self.ipc_reply(client, applied(error.clone()));
                }
            }
        }
    }

    /// [`nova_ipc::Request::System`]: the state now when the running service
    /// has read it all; otherwise `None`, and `client` hears once it has.
    pub(crate) fn ipc_system(&mut self, client: u64) -> Option<Message> {
        if self.system.link.fresh() {
            self.system_touch();
            return Some(self.system_reply());
        }
        if !self.system.link.start() {
            return Some(Message::Error { message: link::MISSING.into() });
        }
        self.system_touch();
        self.system.tickets += 1;
        let ticket = self.system.tickets;
        self.system.readers.push((client, ticket));
        self.system_overdue(move |s| {
            let i = s.system.readers.iter().position(|r| *r == (client, ticket))?;
            s.system.readers.remove(i);
            Some((client, s.system_reply()))
        });
        None
    }

    /// The reply to [`nova_ipc::Request::System`]: the service's state and
    /// «Не беспокоить», which is NovaOS's own.
    fn system_reply(&self) -> Message {
        Message::System { state: Box::new(self.system_view().into_owned()), focus: self.settings.focus_mode() }
    }

    /// [`nova_ipc::Request::SetSystem`]: `client` hears once the change is
    /// made. Returns the answer when it is known at once (no service).
    pub(crate) fn ipc_set_system(&mut self, client: u64, change: Change) -> Option<Message> {
        // A removal outlasts any reply: `remove_app` starts it and tells.
        if matches!(change, Change::Remove(_)) {
            return Some(Message::Error { message: "remove programs with remove_app".into() });
        }
        if self.soft_set(&change, true) {
            return Some(Message::Ok);
        }
        // A join takes up to a minute: it starts now, and the state tells how it goes.
        if matches!(change, Change::Join { .. }) {
            self.system.link.set(change);
            self.system_touch();
            return Some(Message::Ok);
        }
        let id = self.system.link.set(change);
        self.system_touch();
        let mut answer = None;
        let events: Vec<Event> = self.system.link.events().collect();
        for event in events {
            match event {
                Event::Applied { id: i, error } if i == id => answer = Some(applied(error)),
                other => self.system_event(other),
            }
        }
        if answer.is_none() {
            self.system.setters.push((client, id));
            self.system_overdue(move |s| {
                let i = s.system.setters.iter().position(|w| *w == (client, id))?;
                s.system.setters.remove(i);
                Some((client, Message::Error { message: format!("nova-sysd не ответил за {} с: изменение ещё может идти (подключение Bluetooth или монитор по DDC бывают дольше) — его итог покажет состояние (system)", ANSWER.as_secs()) }))
            });
        }
        answer
    }

    /// After [`ANSWER`], `late` says who still waits and what they hear.
    fn system_overdue(&mut self, late: impl Fn(&mut NovaState) -> Option<(u64, Message)> + 'static) {
        let timer = self.loop_handle.insert_source(Timer::from_duration(ANSWER), move |_, _, state| {
            if let Some((client, message)) = late(state) {
                state.ipc_reply(client, message);
            }
            TimeoutAction::Drop
        });
        if let Err(err) = timer {
            tracing::warn!(error = %err.error, "system: cannot time an answer");
        }
    }
}

fn applied(error: Option<String>) -> Message {
    error.map_or(Message::Ok, |message| Message::Error { message })
}

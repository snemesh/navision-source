// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A server's session as the window has it: the connection's state machine
//! ([`Session`]) and what it says to do, the scene's copy ([`Replica`]) with
//! its pictures ([`Bitmaps`]), other programs' windows ([`Windows`]) and
//! NovaOS's apps' windows drawn here from their scenes ([`Scenes`]).
//! The window feeds it the person's presses and the connection's news, and
//! draws what [`Live::scene`] gives.

use crate::input::Under;
use crate::net::{self, FromNet, Net, ToNet};
use crate::scenes::{self, Motions, Scenes};
use crate::windows::Windows;
use nova_paint::{Bitmap, Measure, Prim, WallpaperLook};
use nova_remote_client::bitmaps::Refused;
use nova_remote_client::bootstrap::{self, Failed, SystemSsh};
use nova_remote_client::cursor::AgentHalo;
use nova_remote_client::local::{wall::LocalWall, Drawing, LocalDock, Trail};
use nova_remote_client::session::{Do, Event};
use nova_remote_client::{apps, Applied, Bitmaps, Local, Replica, Server, Session, State};
use nova_remote_protocol::hello::{Attach, Offers};
use nova_remote_protocol::input::{button, Input, PointerMotion};
// The tests' scrolls name their axis.
#[cfg(test)]
use nova_remote_protocol::input::Axis;
use nova_remote_protocol::scene::{self, local::Part, BitmapRef, Cursor};
use nova_remote_protocol::surface;
use nova_remote_protocol::{Answer, Hello, Screen};
use nova_shell_live::desks::slide::Swipe;
use std::sync::Arc;
use std::time::{Duration, Instant};
use under::Hit;

mod pace;
mod under;
mod screens;

/// Where the left button holds what it drags.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Held {
    Up,
    Down,
    LetGo((f64, f64)),
}

/// What plays the server's sound, made on the network's thread: on a Mac the
/// default device; elsewhere nothing, and the server is not asked for sound.
fn hearing() -> Option<net::Hearing> {
    #[cfg(target_os = "macos")]
    return Some(Box::new(|| match crate::audio::play::Output::open() {
        Ok(out) => {
            let format = out.format();
            Some((Box::new(out) as Box<dyn crate::audio::Hear + Send>, format))
        }
        Err(err) => {
            tracing::warn!(%err, "remote: no sound");
            None
        }
    }));
    #[cfg(not(target_os = "macos"))]
    None
}

/// The screen's id towards the server: the same across reconnects, so
/// windows go back where they were.
pub const SCREEN: &str = "mac-1";

/// Something for the window's loop to do, from another thread.
pub type Waker = Arc<dyn Fn(Wake) + Send + Sync>;

/// Why the window's loop was woken.
#[derive(Debug)]
pub enum Wake {
    /// The connection has news.
    Net,
    /// `ssh … nova-remote attach` ended, and where the machine is; the
    /// third is which run of it this was ([`Live::ssh`] takes the last only).
    Ssh(Result<Attach, Failed>, String, u64),
    /// Something drew itself on another thread (the orb's picture).
    Redraw,
    /// The install of «Развернуть» has news.
    Deploy(crate::deploying::Step),
    /// The Mac's keyboard switched to another input source ([`crate::language`]).
    Language,
}

/// A wallpaper over the one under it, with its opacity.
type Layer = (WallpaperLook, f32);

pub struct Live {
    pub server: Option<Server>,
    /// The machine's address for QUIC, as `ssh` resolved it.
    host: String,
    pub session: Session,
    net: Option<Net>,
    replica: Replica,
    bitmaps: Bitmaps,
    pub windows: Windows,
    /// The app windows drawn here from their scenes, once there is a GPU.
    scenes: Option<Scenes>,
    /// When the session wants [`Event::Due`].
    pub wake_at: Option<Instant>,
    /// The step the last start failed at, for the connect page.
    pub failed_at: usize,
    /// The window's screen as the server should lay it out.
    pub screen: Screen,
    waker: Waker,
    /// Where to connect without SSH (`--attach`, for tests): what
    /// `nova-remote attach` printed, and the machine's address.
    direct: Option<(Attach, String)>,
    /// How many times `ssh` was started: the answer of an earlier run (the
    /// person cancelled it and pressed another server) is late news.
    ssh_run: u64,
    /// The window's screen's last frame the server was told is shown.
    told: u64,
    /// The Mac's other screens, each with its parts drawn here ([`Live::screens`]).
    others: Vec<screens::Other>,
    /// The dock, drawn here ([`nova_remote_client::local`]).
    dock: LocalDock,
    /// The other parts drawn here: the toast, … ([`nova_remote_client::local::parts`]).
    drawing: Drawing,
    /// The wallpaper's clock, while the server lets this side run it.
    wall: LocalWall,
    /// A theme change the server told of, not opened yet ([`Live::take_reveal`]).
    reveal: Option<scene::local::RevealModel>,
    /// The theme opening on this side's clock ([`Live::opening`]).
    opening: crate::reveal::Opening,
    /// Where the pointer was at each motion sent: how far a dragged window
    /// is ahead of the server's frame.
    trail: Trail,
    /// The pointer on the screen, in logical points.
    at: (f64, f64),
    /// Where a window the server says it drags is held: the pointer while
    /// the left button is down, where it was let go after (the server may
    /// not have had the last motions yet); none before a press.
    held: Held,
    /// Where the press of the left button went instead of where it was
    /// made (a grown dock icon, at rest): its release goes there too.
    landed: Option<(f64, f64)>,
    /// The app window the left button's press was over, by its scene (its
    /// hints hear the release, wherever it is let go), and whether its hints
    /// answered the press here ([`apps::Route::Own`]): its release stays here too.
    pressed: Option<(surface::SurfaceId, bool)>,
    /// What takes the pointer on the screen as last drawn, top first ([`hits`]).
    hits: Vec<Hit>,
    /// The fingers on the trackpad scroll the app window they began over
    /// (none: the server) until they lift.
    gesture: Option<Option<surface::SurfaceId>>,
    /// What the server lets this side do beyond plain input (its welcome's).
    offers: Offers,
    /// The server was built from other motion code than this client (its
    /// welcome's `motion`): it moves the parts itself and sends them in frames.
    motion_differs: bool,
    /// The agent's pointer and the halo round it, as the frames tell.
    halo: AgentHalo,
    /// The language the Mac's keyboard types in, as the window last read
    /// it ([`Live::language`]); and the one this connection's server was told.
    language: Option<String>,
    told_language: Option<String>,
    /// The last commit applied of each window drawn from its pixels, not
    /// told `Presented` yet: told once its frame is on the glass.
    applied: Vec<(surface::SurfaceId, u64)>,
    /// When the frame last drawn was drawn, and how evenly they come.
    drawn: Option<Instant>,
    pace: pace::Pace,
    /// A test's hints in place of the session's, which move nothing and
    /// answer nothing yet (T45–T48).
    #[cfg(test)]
    pub(crate) hints: Option<Box<dyn Motions>>,
}

impl Live {
    pub fn new(waker: Waker) -> Self {
        Self {
            server: None,
            host: String::new(),
            session: Session::new(),
            net: None,
            replica: Replica::default(),
            bitmaps: Bitmaps::default(),
            windows: Windows::default(),
            scenes: None,
            wake_at: None,
            failed_at: 0,
            screen: Screen { id: SCREEN.into(), width: 1280, height: 800, scale: 1.0, refresh_mhz: 0, primary: true },
            waker,
            direct: None,
            ssh_run: 0,
            told: 0,
            others: Vec::new(),
            dock: LocalDock::default(),
            drawing: Drawing::default(),
            wall: LocalWall::new(Instant::now()),
            reveal: None,
            opening: crate::reveal::Opening::default(),
            trail: Trail::default(),
            at: (0.0, 0.0),
            held: Held::Up,
            landed: None,
            pressed: None,
            hits: Vec::new(),
            gesture: None,
            offers: Offers::default(),
            motion_differs: false,
            halo: AgentHalo::default(),
            language: None,
            told_language: None,
            applied: Vec::new(),
            drawn: None,
            pace: pace::Pace::default(),
            #[cfg(test)]
            hints: None,
        }
    }

    /// Connect to the server `attach` describes at `host`, with no SSH:
    /// for tests on one machine, with what `nova-remote attach` printed.
    pub fn direct(&mut self, attach: Attach, host: String, now: Instant) {
        let server = Server::new("test", &host, 22).unwrap_or_else(|_| Server { name: "test".into(), ssh: host.clone(), port: 22 });
        self.direct = Some((attach, host));
        self.connect(server, now);
    }

    pub fn state(&self) -> &State {
        self.session.state()
    }

    /// Whether the server's NovaOS was built from other motion code than
    /// this Remote Navision (its welcome said so): the window has no line
    /// to say it in yet, the log says it.
    pub fn motion_differs(&self) -> bool {
        self.motion_differs
    }

    /// The GPU is there: app windows that come by their scenes are drawn
    /// with `scenes` ([`crate::gpu::Gpu::scenes`]).
    pub fn scenes(&mut self, scenes: Scenes) {
        self.scenes = Some(scenes);
    }

    /// The person pressed «Подключиться» on `server`.
    /// What wakes the window's loop, for a worker of the pages.
    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    pub fn connect(&mut self, server: Server, now: Instant) {
        if self.server.as_ref().is_some_and(|s| s.name != server.name) {
            self.on(Event::Disconnect, now);
        }
        self.server = Some(server);
        self.on(Event::Connect, now);
    }

    pub fn disconnect(&mut self, now: Instant) {
        self.on(Event::Disconnect, now);
        self.server = None;
    }

    /// The window closes: disconnect and wait until the server heard the
    /// goodbye, as the process exits right after.
    pub fn quit(&mut self, now: Instant) {
        let net = self.net.take();
        self.disconnect(now);
        if let Some(net) = net {
            net.close();
        }
    }

    /// Run `run` of `ssh` ended: where to connect, or why not. Only the
    /// last run started is heard: an earlier one was for a start the person
    /// cancelled, maybe for another server.
    pub fn ssh(&mut self, result: Result<Attach, Failed>, host: String, run: u64, now: Instant) {
        if run != self.ssh_run {
            tracing::debug!(run, last = self.ssh_run, "remote: a cancelled ssh ended, its answer is not taken");
            return;
        }
        if result.is_err() {
            self.failed_at = 0;
        }
        self.host = host;
        self.on(Event::Ssh(result), now);
    }

    /// The wait the session asked for is over.
    pub fn due(&mut self, now: Instant) {
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.on(Event::Due, now);
        }
    }

    /// The window has this many points at this scale now.
    pub fn resized(&mut self, width: u32, height: u32, scale: f64) {
        let before = self.all_screens();
        (self.screen.width, self.screen.height, self.screen.scale) = (width, height, scale);
        self.tell_screens(before);
    }

    /// The window's screen refreshes at `refresh_mhz` now (0: unknown), as
    /// the next Hello says, and `Screens` at once while connected: true when
    /// it changed.
    pub fn refresh(&mut self, refresh_mhz: u32) -> bool {
        if self.screen.refresh_mhz == refresh_mhz {
            return false;
        }
        let before = self.all_screens();
        self.screen.refresh_mhz = refresh_mhz;
        self.tell_screens(before);
        true
    }

    pub fn send(&self, msg: ToNet) {
        if let Some(net) = &self.net {
            net.send(msg);
        }
    }

    /// The Mac's keyboard types `lang` now (read as the window comes to the
    /// front and on every switch): a live session's server takes the layout
    /// of it, told once for each language it changes to. `None` (a source
    /// of no language, or no Mac) keeps the server's layout as it is.
    pub fn language(&mut self, lang: Option<String>) {
        self.language = lang;
        self.tell_language();
    }

    fn tell_language(&mut self) {
        let Some(lang) = self.language.clone() else { return };
        if !matches!(self.state(), State::Live { .. }) || self.told_language.as_ref() == Some(&lang) {
            return;
        }
        self.send(ToNet::Input(Input::Language { lang: lang.clone() }));
        self.told_language = Some(lang);
    }

    fn on(&mut self, event: Event, now: Instant) {
        let was_failed = matches!(self.state(), State::Failed(_));
        for act in self.session.on(event, now) {
            self.act(act);
        }
        // The app opened from Finder has no terminal: its log says why it gave up.
        if let (false, State::Failed(why)) = (was_failed, self.state()) {
            tracing::error!(%why, "remote: the session gave up");
        }
    }

    fn act(&mut self, act: Do) {
        match act {
            Do::RunSsh => {
                let Some(server) = self.server.clone() else { return };
                let wake = self.waker.clone();
                self.ssh_run += 1;
                let run = self.ssh_run;
                if let Some((attach, host)) = self.direct.clone() {
                    return wake(Wake::Ssh(Ok(attach), host, run));
                }
                std::thread::Builder::new()
                    .name("remote-ssh".into())
                    .spawn(move || {
                        let result = bootstrap::attach(&SystemSsh, &server);
                        let host = bootstrap::hostname(&SystemSsh, &server);
                        wake(Wake::Ssh(result, host, run));
                    })
                    .expect("a thread for ssh");
            }
            Do::Connect { port, fingerprint, auth } => {
                self.net = None;
                self.replica.reconnected();
                self.bitmaps.reconnected();
                self.windows.clear();
                self.applied.clear();
                if let Some(scenes) = self.scenes.as_mut() {
                    scenes.clear(&mut self.bitmaps);
                }
                self.dock.clear();
                self.screens_cleared();
                self.trail.clear();
                self.offers = Offers::default();
                self.motion_differs = false;
                self.halo = AgentHalo::default();
                self.wall.new_session();
                self.told_language = None;
                let client = net::peer();
                let hello = Hello::new(auth, client, self.all_screens());
                let wake = self.waker.clone();
                self.net = Some(net::connect(self.host.clone(), port, fingerprint, hello, hearing(), move || wake(Wake::Net)));
            }
            Do::WakeAt(at) => self.wake_at = Some(at),
            Do::Close => {
                self.net = None;
                self.windows.clear();
                self.applied.clear();
                if let Some(scenes) = self.scenes.as_mut() {
                    scenes.clear(&mut self.bitmaps);
                }
            }
        }
    }

    /// The connection's news, as it came. True when the picture changed.
    pub fn read(&mut self, gpu: Option<(&wgpu::Device, &wgpu::Queue)>, now: Instant) -> bool {
        let mut news = Vec::new();
        if let Some(net) = &self.net {
            news.extend(net.from.try_iter());
        }
        let mut changed = false;
        for msg in news {
            changed |= self.news(msg, gpu, now);
        }
        changed
    }

    fn news(&mut self, msg: FromNet, gpu: Option<(&wgpu::Device, &wgpu::Queue)>, now: Instant) -> bool {
        match msg {
            FromNet::Answered(answer) => {
                let welcome = matches!(answer, Answer::Welcome(_));
                if let Answer::Welcome(welcome) = &answer {
                    self.offers = welcome.server.offers;
                    self.motion_differs = welcome.server.motion_code() == nova_remote_protocol::hello::MotionCode::Other;
                    if self.motion_differs {
                        tracing::warn!(
                            server = %welcome.server.motion, client = nova_remote_protocol::hello::MOTION, build = %welcome.server.build,
                            "remote: NovaOS on the server has other motion code than this Remote Navision; its parts come in frames — update Remote Navision"
                        );
                    }
                }
                self.on(Event::Answered(answer), now);
                if welcome {
                    // A new server, or the same one again: its layout follows the Mac's.
                    self.tell_language();
                }
                return true;
            }
            FromNet::Ticket(t) => self.on(Event::Ticket(t), now),
            FromNet::Left(why) => self.on(Event::Left(why), now),
            FromNet::Dropped(why) => {
                tracing::info!(%why, "remote: the connection ended");
                self.failed_at = 2;
                self.net = None;
                self.on(Event::Dropped(why), now);
                return true;
            }
            FromNet::Frame(frame) => return self.frame(frame, now),
            FromNet::Size { id, width, height, .. } => {
                // The window comes by its pixels (again).
                self.session.gone(id);
                if let Some(scenes) = self.scenes.as_mut() {
                    scenes.gone(id, &mut self.bitmaps);
                }
                if let Some((device, _)) = gpu {
                    self.windows.size(device, id, width, height);
                }
            }
            FromNet::Scene(frame) => return self.scene(*frame, now),
            FromNet::Committed { id, serial, upload } => {
                if let Some((device, queue)) = gpu {
                    self.windows.update(device, queue, id, serial, &upload);
                }
                // Shown on the next frame of the Mac: told then, once, for
                // the last commit applied (the server keeps to that pace).
                self.pace.commit(id, upload.rects.iter().map(|(_, px)| px.len()).sum());
                match self.applied.iter_mut().find(|(w, _)| *w == id) {
                    Some(last) => last.1 = last.1.max(serial),
                    None => self.applied.push((id, serial)),
                }
                return true;
            }
            FromNet::Gone(id) => {
                self.session.gone(id);
                if let Some(scenes) = self.scenes.as_mut() {
                    scenes.gone(id, &mut self.bitmaps);
                }
                self.windows.gone(id, now);
                self.applied.retain(|(w, _)| *w != id);
                return true;
            }
            FromNet::Blob(id, bytes) => {
                if let Err(why) = self.bitmaps.arrived(id, bytes) {
                    tracing::warn!(?why, "remote: a picture refused");
                }
                return true;
            }
            FromNet::Part { id, part, of, bytes } => {
                match self.bitmaps.part(id, part, of, bytes) {
                    Ok(()) => {}
                    // The rest of a picture refused already (warned of
                    // then, here or by the connection): no news.
                    Err(why @ Refused::Unasked(_)) => tracing::debug!(?why, part, of, "remote: a part of a picture not asked for, skipped"),
                    Err(why) => tracing::warn!(?why, part, of, "remote: a picture's part refused"),
                }
                return true;
            }
            FromNet::Missing(id) => self.bitmaps.missing(id),
            FromNet::Resend(id) => self.send(ToNet::Surface(surface::ToServer::Resend { id })),
        }
        false
    }

    /// An app window's frame (or a part of one), into the session's
    /// replica and, once whole, to be drawn here. True when there is a new
    /// frame to draw.
    fn scene(&mut self, frame: surface::AppFrame, now: Instant) -> bool {
        let id = frame.id;
        match self.session.scene(frame) {
            apps::Applied::Changed(skipped) => {
                for skip in skipped {
                    tracing::debug!(?id, ?skip, "remote: a hint of an app's frame left out");
                }
                let (Some(scenes), Some(w)) = (self.scenes.as_mut(), self.session.scenes().window(id)) else { return false };
                let frame = scenes::Frame { serial: w.serial, size: w.size, scale: w.scale, list: w.list().to_vec() };
                scenes.frame(id, frame, &mut self.bitmaps, now);
                true
            }
            apps::Applied::Waiting => false,
            apps::Applied::Resend(ask) => {
                tracing::warn!(?id, "remote: an app's frame does not fit the last one; its window is asked again whole");
                self.send(ToNet::Surface(ask));
                false
            }
        }
    }

    /// The screen's prims to draw at `now`, with the dock drawn here and a
    /// dragged window where the pointer is; the pictures they still lack
    /// asked for. `m` measures the dock's text.
    pub fn prims(&mut self, m: &mut dyn Measure, now: Instant) -> &[Prim] {
        self.bitmaps.begin_frame();
        let Self {
            replica,
            bitmaps,
            net,
            dock,
            drawing,
            trail,
            windows,
            scenes,
            session,
            at,
            held,
            hits,
            #[cfg(test)]
            hints,
            ..
        } = self;
        // The app windows that changed or move, drawn before the screen that shows them.
        if let Some(scenes) = scenes.as_mut() {
            // A test's hints in place of the session's.
            #[cfg(test)]
            let motions: &mut dyn Motions = match hints.as_deref_mut() {
                Some(hints) => hints,
                None => session.scenes_mut(),
            };
            #[cfg(not(test))]
            let motions: &mut dyn Motions = session.scenes_mut();
            // The launcher's wave redraws its icons in the session's look.
            let redraw = drawing.look_now().map(|look| scenes::Redraw { theme: &look.theme, mode: look.mode, m: &mut *m });
            scenes.draw_in(windows, bitmaps, motions, redraw, now);
        }
        let screen = replica.screen(SCREEN);
        let docked = screen.is_some_and(|s| s.dock.is_some());
        let layers = screen.map_or_else(Vec::new, |s| s.layers.clone());
        let server_places = screen.map_or_else(Vec::new, |s| s.places.clone());
        // The dock's accent eases in with the parts'.
        if let Some(look) = drawing.look_now() {
            dock.accent(look.theme.accent.chosen);
        }
        let dock_prims = if docked { dock.build(m, &mut |r| bitmaps.get(r), now).to_vec() } else { Vec::new() };
        let moving = screen.and_then(|s| s.moving);
        let hand = match *held {
            Held::Down => Some(*at),
            Held::LetGo(there) => Some(there),
            Held::Up => None,
        };
        let shift = moving.zip(hand).and_then(|(mv, hand)| trail.shift(&mv, hand));
        let dragged = moving.zip(shift).map(|(mv, by)| (mv.window, by));
        // Windows drawn here are posed here, the dragged one with them, and
        // their pixels go where those poses put them, not the server's.
        let own = drawing.shows(Part::Windows);
        drawing.drag(dragged.filter(|_| own));
        // A window waiting for its pixels flies once they are here.
        drawing.pixels(&windows.have(), now);
        let parts = drawing.prims(m, &mut |r| bitmaps.get(r), now);
        windows.shift(dragged.filter(|_| !own));
        let places = if own { drawing.places() } else { server_places };
        windows.local(own.then(|| places.clone()), now);
        windows.cut(&if own { drawing.masks() } else { Vec::new() });
        // A hidden window's texture let go over the budget: the server sends
        // it whole again, so that it is not an empty frame when it shows.
        if let Some(net) = net.as_ref() {
            for id in windows.dropped() {
                net.send(ToNet::Surface(surface::ToServer::Resend { id }));
            }
        }
        // The windows flying into the Dock or out of it over all of it.
        let over = drawing.over();
        let prims = replica.compose_over(SCREEN, bitmaps, Local { dock: &dock_prims, shift, parts: &parts }, &over);
        *hits = under::hits(prims, &over, &places, &layers);
        let wants = bitmaps.wants();
        if let (false, Some(net)) = (wants.is_empty(), net.as_ref()) {
            net.send(ToNet::Want(wants));
        }
        prims
    }

    /// The pointer moved (`motion`, in logical points of the screen): sent,
    /// and remembered for a dragged window. True when the picture changes
    /// with it here, before the server answers.
    pub fn pointer(&mut self, motion: PointerMotion, now: Instant) -> bool {
        self.at = (motion.x, motion.y);
        self.trail.sent(motion.seq, self.at);
        self.send(ToNet::Pointer(motion));
        let dragging = self.held == Held::Down && self.replica.screen(SCREEN).is_some_and(|s| s.moving.is_some());
        let at = (motion.x as f32, motion.y as f32);
        // A part over the dock (an open menu) takes the pointer from it.
        let on_dock = (!self.drawing.takes_pointer(at)).then_some(at);
        self.drawing.pointer(Some(at), now) | self.dock.pointer(on_dock, now) | dragging
    }

    /// The pointer left the window. True when something drawn here looks different.
    pub fn pointer_left(&mut self, now: Instant) -> bool {
        self.drawing.pointer(None, now) | self.dock.pointer(None, now)
    }

    /// A button pressed or let go: sent, a press on a grown dock icon to
    /// that icon at rest, where the server's dock takes it, a press over an
    /// app window drawn from its scene through its hints ([`Session::input`]);
    /// after a release, what the parts drawn here tell of it (`Input::ShotArea`).
    pub fn button(&mut self, mut input: Input, m: &mut dyn Measure, now: Instant) {
        let mut own = false;
        if let Input::Button { button: button::LEFT, pressed, x, y, .. } = &mut input {
            self.held = if *pressed { Held::Down } else { Held::LetGo(self.at) };
            if *pressed {
                let Self { dock, drawing, bitmaps, .. } = self;
                let at = (*x as f32, *y as f32);
                let over_parts = drawing.takes_pointer(at);
                let landed = if over_parts { drawing.click(at, now) } else { dock.click(at, m, &mut |r| bitmaps.get(r), now) };
                self.landed = landed.map(|(x, y)| (f64::from(x), f64::from(y)));
                let scene = if over_parts || self.landed.is_some() { None } else { self.scene_under((*x, *y)) };
                self.pressed = scene.map(|(id, pos)| (id, self.hint(id, apps::Input::Press { pos }, now) == apps::Route::Own));
                own = self.pressed.is_some_and(|(_, own)| own);
            } else if let Some((id, pressed_own)) = self.pressed.take() {
                // The release of a press answered here is not the server's either.
                own = pressed_own;
                self.hint(id, apps::Input::Release, now);
            }
            if let Some(at) = self.landed {
                (*x, *y) = at;
            }
            if !*pressed {
                self.landed = None;
                self.drawing.release(now);
            }
        }
        if !own {
            self.send(ToNet::Input(input));
        }
        // The area the screenshot overlay drawn here let go of.
        if let Some(told) = self.drawing.let_go(SCREEN) {
            self.send(ToNet::Input(told));
        }
    }

    /// The client draws the screen's dock itself (the server asked it to).
    pub fn own_dock(&self) -> bool {
        self.replica.screen(SCREEN).is_some_and(|s| s.dock.is_some())
    }

    /// The parts on the one path this side draws now, by name.
    pub fn own_parts(&self) -> Vec<String> {
        self.drawing.shown().iter().map(|p| format!("{p:?}")).collect()
    }

    /// Time went on: whether anything drawn here still moves (the dock's
    /// magnification, a starting app's hop, a toast sliding in, a new
    /// wallpaper dissolving in), so the next frame is wanted.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.drawn = Some(now);
        let dock = self.own_dock() && self.dock.tick(now);
        // An app window's hints in motion (asked now, before the frame
        // draws them): a frame every refresh, and one at rest after.
        let scenes = self.scenes.as_ref().is_some_and(|s| s.moving(self.motions(), now));
        // The agent's halo fades: a frame every refresh.
        self.drawing.step(now) | self.others_step(now) | dock | self.halo.fading(now) | self.wall.dissolve(now).is_some() | scenes
    }

    /// When something this side draws, at rest now, moves again: a part
    /// ([`Drawing::next`]), the wallpaper's next tick ([`LocalWall::next`])
    /// or the agent's halo ([`AgentHalo::next`]).
    pub fn next_move(&self, now: Instant) -> Option<Instant> {
        // Only the desk moves, and it is drawn (and stepped on) only in a
        // session: on the pages the desk of a session that is over, kept
        // as it was, has nothing to wake the window for.
        if !matches!(self.state(), State::Live { .. } | State::Lost { .. }) {
            return None;
        }
        let wall = self.replica.screen(SCREEN).and_then(|s| s.wall).and_then(|w| self.wall.next(w.runs, now));
        // An app window's pixels are held for its first scene frame a while at most.
        let held = self.scenes.as_ref().and_then(Scenes::next);
        self.drawing.next(now).into_iter().chain(self.others_next(now)).chain(wall).chain(self.halo.next(now)).chain(held).min()
    }

    /// A theme change the server told of: the next frame draws it, the
    /// window's last frame is what opens away.
    pub fn take_reveal(&mut self) -> Option<scene::local::RevealModel> {
        self.reveal.take()
    }

    /// The theme opening at `now` on a screen of `size` points at `scale`,
    /// as the window and `--shots` draw it ([`crate::reveal`]): whether the
    /// frame drawn last is to be kept first (the old theme the new one
    /// opens over: a change just told), and how much of it is still drawn.
    pub fn opening(&mut self, size: (f32, f32), scale: f64, now: Instant) -> (bool, Option<nova_render_wgpu::Uncover>) {
        let told = self.take_reveal();
        if let Some(told) = told {
            self.opening.start(told, self.motion(), now);
        }
        (told.is_some(), self.opening.uncover(size, scale, now))
    }

    /// Whether this side's parts move with less motion off (the server's «Меньше движения»).
    pub fn motion(&self) -> bool {
        self.drawing.look_now().is_none_or(|l| l.motion)
    }

    /// The user did something here.
    pub fn input(&mut self, now: Instant) {
        self.wall.input(now);
    }

    /// The server's wallpaper with this side's clock at `now` ([`LocalWall::wall`]).
    pub fn wall(&mut self, wall: scene::Wall, now: Instant) -> scene::Wall {
        self.wall.motion(self.motion());
        self.wall.wall(wall, now)
    }

    /// While a new wallpaper dissolves in: the look before it and the new
    /// one's opacity over it at `now` ([`LocalWall::dissolve`]), and what
    /// showed under that one if it came in the middle of its own ([`LocalWall::under`]).
    pub fn dissolve(&self, now: Instant) -> (Option<Layer>, Option<Layer>) {
        (self.wall.dissolve(now), self.wall.under(now))
    }

    /// The scene's size and wallpaper; none while the desk restarts: the
    /// ended desk's picture is not what the server has.
    pub fn screen_scene(&self) -> Option<((f32, f32), Option<scene::Wall>)> {
        if self.session.restarting() {
            return None;
        }
        self.replica.screen(SCREEN).map(|s| (s.size, s.wall))
    }

    /// The frame is on the glass: the server may lay out the next, and
    /// the apps whose windows drawn here it shows their next frames.
    pub fn shown(&mut self) {
        // A window no frame places (minimized, on another desktop) is told
        // too: its program would wait for its frame callback forever.
        for (id, serial) in std::mem::take(&mut self.applied) {
            self.send(ToNet::Surface(surface::ToServer::Presented { id, serial }));
        }
        // A list moving on the Mac tells the server where it stands (T48).
        if let Some(at) = self.drawn { self.pace.shown(at); self.scrolled(at); }
        let presented = self.scenes.as_mut().map(Scenes::presented).unwrap_or_default();
        for msg in presented {
            self.send(ToNet::Surface(msg));
        }
        self.tell_all_shown();
    }

    pub fn cursor(&self) -> Option<&Cursor> {
        self.replica.cursor()
    }

    /// The picture a cursor names, if it is here; if not, it is asked for
    /// with the next frame's pictures.
    pub fn bitmap(&mut self, r: &BitmapRef) -> Option<Bitmap> {
        self.bitmaps.get(r)
    }

    /// What is under the pointer now, for the trackpad's next cycle
    /// ([`crate::input::Fingers::wheel`]): `bare`, no window, bar or dock
    /// there; `desks`, the server takes `Input::Desk` (`offers.desk_input`
    /// of its welcome) and the windows are drawn here. ⌥ is the window's to
    /// tell.
    pub fn under(&self) -> Under {
        let at = (self.at.0 as f32, self.at.1 as f32);
        // The windows drawn here, then whatever takes the pointer (the bar's
        // pills, a menu), then the dock.
        let bare = self.drawing.bare(at) && !self.drawing.takes_pointer(at) && !(self.own_dock() && self.dock.over(at));
        let desks = self.offers.desk_input && self.drawing.shows(Part::Windows);
        Under { option: false, bare, desks }
    }

    /// Two fingers carry the desktops' strip (`swipe` at the Mac's time
    /// `at`, as [`crate::input::Wheel::Desks`] gives it): the windows drawn
    /// here follow them; as they start, the server hears that the windows
    /// of the desktops next to this one are seen (`Visible`); as they lift
    /// toward another desktop, where to (`Input::Desk`).
    pub fn swipe(&mut self, swipe: Swipe, at: Duration) {
        if !self.drawing.shows(Part::Windows) {
            return;
        }
        if let Swipe::Start { .. } = swipe {
            for id in self.drawing.beside() {
                self.send(ToNet::Surface(surface::ToServer::Visible { id, visible: true }));
            }
        }
        if let Some(input) = self.drawing.swipe(swipe, at, SCREEN) {
            self.send(ToNet::Input(input));
        }
    }

    /// Where the agent's pointer is drawn at `now`, over the scene with
    /// its halo, while the halo shows (`Frame::agent_pointer`,
    /// [`AgentHalo::pointer`]).
    pub fn agent_pointer(&self, now: Instant) -> Option<(f32, f32)> {
        self.halo.pointer(now)
    }

    /// The agent's halo at `now`, in the accent's `focus_on` as the
    /// compositor draws it ([`AgentHalo::prims`]); none before a look.
    pub fn halo(&self, now: Instant) -> Vec<Prim> {
        self.drawing.look_now().map_or_else(Vec::new, |look| self.halo.prims(now, look.theme.accent.focus_on))
    }
}

#[cfg(test)]
mod tests {
    //! A frame the replica drops (of a generation older than its list's, or
    //! of the lost one while a resync is on its way) changes nothing this
    //! side draws: not the dock, not the look, not the other parts. After a
    //! resync they stay as they were told: the whole frame tells only what
    //! changed of them since.

    use super::*;
    use nova_anim::RectF;
    use nova_paint::TextStyle;
    use nova_remote_protocol::scene::local::{toast::ToastModel, Dock, DockModel, Look, Model, Slot};
    use nova_remote_protocol::scene::{Delta, Frame, Lenient, Piece};
    use nova_theme::{Mode, Theme};

    struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn live() -> Live {
        Live::new(Arc::new(|_: Wake| {}))
    }

    fn look(mode: Mode, motion: bool) -> Look {
        let theme = Theme::from_json(include_str!("../../../design/tokens.json")).expect("the theme's tokens");
        Look { theme, mode, blur: true, solid: false, motion, recolor: None }
    }

    /// A dock laid out in `zone`, with one window.
    fn dock(zone: RectF) -> DockModel {
        DockModel {
            zone,
            windows: vec![(nova_core::WindowId(3), "foot".into())],
            minimized: vec![],
            elsewhere: vec![],
            looks: vec![],
            starting: vec![],
            away: (0.0, 1.0),
            toast: false,
            peak: 1.0,
        }
    }

    fn toast(serial: u64, text: &str) -> Model {
        Model::Toast(ToastModel { serial, text: text.into(), zone: RectF::new(0.0, 32.0, 1280.0, 768.0) })
    }

    fn pieces() -> Vec<Piece> {
        vec![Piece::Prim(Prim::Opacity(1.0)), Piece::Prim(Prim::Opacity(0.5))]
    }

    /// A frame of this window's screen, generation `epoch`, with the dock
    /// at the end of its list and a slot for the toast, saying nothing new
    /// of what they show.
    fn frame(serial: u64, epoch: u64, prims: Delta) -> Frame {
        Frame {
            screen: SCREEN.into(),
            serial,
            epoch,
            size: (1280.0, 800.0),
            wall: None,
            prims,
            places: vec![],
            layers: vec![],
            cursor: None,
            dock: Some(Dock { at: 2, model: None }),
            look: None,
            moving: None,
            slots: vec![Slot { part: Part::Toast, at: 2 }],
            models: vec![],
            reveal: None,
            agent_pointer: None,
        }
    }

    /// A whole frame of generation `epoch` that says what everything shows.
    fn first(serial: u64, epoch: u64, zone: RectF, look: Look, model: Model) -> Frame {
        let mut f = frame(serial, epoch, Delta::whole(&pieces()));
        f.dock = Some(Dock { at: 2, model: Some(Box::new(dock(zone))) });
        f.look = Some(Box::new(look));
        f.models = vec![model];
        f
    }

    /// The same frame, with other news of the dock, the look and the toast.
    fn other(mut f: Frame) -> Frame {
        f.dock = Some(Dock { at: 2, model: Some(Box::new(dock(RectF::new(0.0, 0.0, 1280.0, 500.0)))) });
        f.look = Some(Box::new(look(Mode::Light, true)));
        f.models = vec![toast(2, "Файлы: другой тост, длиннее первого")];
        f
    }

    fn zone() -> RectF {
        RectF::new(0.0, 0.0, 1280.0, 800.0)
    }

    /// The dock's prims, the parts' prims, the look.
    type Drawn = (Vec<Prim>, Vec<(Part, Vec<Prim>)>, Option<Look>);

    /// What this side draws now: the dock's prims, the parts' prims, the look.
    fn drawn(live: &mut Live, now: Instant) -> Drawn {
        let dock = live.dock.build(&mut Mono, &mut |_| None, now).to_vec();
        let parts = live.drawing.prims(&mut Mono, &mut |_| None, now);
        (dock, parts, live.drawing.look_now().cloned())
    }

    fn arrive(live: &mut Live, f: Frame, now: Instant) -> bool {
        live.news(FromNet::Frame(Box::new(f)), None, now)
    }

    /// Generation 2 is on screen, with dock, look and toast; what it draws.
    fn on_screen(live: &mut Live, now: Instant) -> Drawn {
        let f = first(1, 2, zone(), look(Mode::Dark, false), toast(1, "Редактор: появится"));
        assert!(arrive(live, f, now), "the whole frame of generation 2 is taken");
        let before = drawn(live, now);
        assert!(!before.0.is_empty(), "the dock is drawn: it has a model and a look");
        assert!(before.1.iter().any(|(p, prims)| *p == Part::Toast && !prims.is_empty()), "the toast is drawn");
        before
    }

    #[test]
    fn a_frame_of_an_older_generation_does_not_change_the_dock() {
        let (mut live, now) = (live(), Instant::now());
        let (dock_before, _, _) = on_screen(&mut live, now);
        let mut stale = frame(2, 1, Delta::whole(&pieces()));
        stale.dock = Some(Dock { at: 2, model: Some(Box::new(dock(RectF::new(0.0, 0.0, 1280.0, 500.0)))) });
        assert!(!arrive(&mut live, stale, now), "the replica drops a frame of generation 1 after generation 2");
        assert_eq!(live.dock.build(&mut Mono, &mut |_| None, now).to_vec(), dock_before, "the dropped frame's DockModel does not move the dock");
    }

    #[test]
    fn a_frame_of_an_older_generation_does_not_change_the_look() {
        let (mut live, now) = (live(), Instant::now());
        let (dock_before, _, look_before) = on_screen(&mut live, now);
        assert!(!live.motion(), "generation 2 has «Меньше движения» on");
        let mut stale = frame(2, 1, Delta::whole(&pieces()));
        stale.look = Some(Box::new(look(Mode::Light, true)));
        assert!(!arrive(&mut live, stale, now), "dropped");
        assert_eq!(live.drawing.look_now().cloned(), look_before, "the parts keep generation 2's look");
        assert!(!live.motion(), "the dropped frame's look does not turn motion on");
        assert_eq!(live.dock.build(&mut Mono, &mut |_| None, now).to_vec(), dock_before, "the dock keeps generation 2's look");
    }

    #[test]
    fn a_frame_of_an_older_generation_does_not_change_the_parts() {
        let (mut live, now) = (live(), Instant::now());
        let (_, parts_before, _) = on_screen(&mut live, now);
        let mut stale = frame(2, 1, Delta::whole(&pieces()));
        stale.models = vec![toast(2, "Файлы: другой тост, длиннее первого")];
        assert!(!arrive(&mut live, stale, now), "dropped");
        assert_eq!(live.drawing.prims(&mut Mono, &mut |_| None, now), parts_before, "the dropped frame's toast is not shown");
    }

    #[test]
    fn a_frame_of_an_older_generation_does_not_move_the_parts_slots() {
        let (mut live, now) = (live(), Instant::now());
        on_screen(&mut live, now);
        assert_eq!(live.own_parts(), ["Toast"]);
        let mut stale = frame(2, 1, Delta::whole(&pieces()));
        stale.slots = vec![];
        assert!(!arrive(&mut live, stale, now), "dropped");
        assert_eq!(live.own_parts(), ["Toast"], "the dropped frame without slots does not take the toast off");
    }

    #[test]
    fn frames_of_the_lost_generation_during_a_resync_change_nothing() {
        let (mut live, now) = (live(), Instant::now());
        let before = on_screen(&mut live, now);
        // A delta that fits no list: the replica asks for the whole list.
        let broken = other(frame(2, 2, Delta { front: u32::MAX, back: 0, middle: vec![] }));
        assert!(!arrive(&mut live, broken, now), "a delta that does not fit is dropped, a resync asked");
        assert_eq!(drawn(&mut live, now), before, "the frame that did not fit changes nothing drawn here");
        // Laid out before the server heard the resync: of the lost generation.
        let in_flight = other(frame(3, 2, Delta { front: 0, back: 0, middle: vec![Lenient::Known(Piece::Prim(Prim::Opacity(0.3)))] }));
        assert!(!arrive(&mut live, in_flight, now), "a frame of the lost generation is dropped");
        assert_eq!(drawn(&mut live, now), before, "nor does one still in flight");
        assert_eq!(live.own_parts(), ["Toast"]);
    }

    /// The serial the server is told is shown once the frame is on the
    /// glass ([`Live::shown`]), if one is told this time.
    fn tells(live: &mut Live) -> Option<u64> {
        let before = live.told;
        live.shown();
        (live.told != before).then_some(live.told)
    }

    /// T6c. A frame does not fit, the replica asks for the whole list, and
    /// the server's whole frame of the new generation comes as `renewed`:
    /// it and the frames after it are told shown, in the same connection.
    /// The server lays out the next frame only once told the last is
    /// shown, so a frame not told stops the scene until a reconnect.
    fn goes_on_after_a_resync(renewed: u64) {
        let (mut live, now) = (live(), Instant::now());
        on_screen(&mut live, now);
        assert_eq!(tells(&mut live), Some(1), "the first frame is told shown");
        assert_eq!(tells(&mut live), None, "and only once, however often the window is drawn");
        let two = [Piece::Prim(Prim::Opacity(1.0)), Piece::Prim(Prim::Opacity(0.25))];
        assert!(arrive(&mut live, frame(2, 2, scene::diff(&pieces(), &two)), now), "a delta is taken");
        assert_eq!(tells(&mut live), Some(2));

        let broken = frame(3, 2, Delta { front: u32::MAX, back: 0, middle: vec![] });
        assert!(!arrive(&mut live, broken, now), "a delta that does not fit: a resync asked");
        assert_eq!(tells(&mut live), None, "nothing is told shown while the resync is on its way");

        assert!(arrive(&mut live, other(frame(renewed, 3, Delta::whole(&pieces()))), now), "the whole frame of generation 3 is taken");
        assert_eq!(tells(&mut live), Some(renewed), "the whole frame after the resync is told shown");
        assert_eq!(tells(&mut live), None, "once");
        assert!(arrive(&mut live, frame(renewed + 1, 3, scene::diff(&pieces(), &two)), now), "the next delta is taken");
        assert_eq!(tells(&mut live), Some(renewed + 1), "and the frames after it are told shown too");
        assert!(arrive(&mut live, frame(renewed + 2, 3, scene::diff(&two, &pieces())), now));
        assert_eq!(tells(&mut live), Some(renewed + 2));
    }

    /// T6c, guard: a server that numbers on through the resync, from the
    /// last frame it sent (3, the one that did not fit).
    #[test]
    fn after_a_resync_frames_numbered_on_are_told_shown() {
        goes_on_after_a_resync(4);
    }

    /// T6c: a server that counts the screen's frames again from 1 after a
    /// resync, as the compositor did (it forgot the screen on `Resync`), and
    /// as a server of an older build still does. The Mac told 2 before:
    /// frame 1 of the new generation is still on the glass and must be
    /// told, or the scene on the Mac stands still.
    #[test]
    fn after_a_resync_frames_counted_again_from_one_are_told_shown() {
        goes_on_after_a_resync(1);
    }

    /// Guard: a frame the replica takes still brings its news here, also
    /// the first of a new generation after a resync.
    #[test]
    fn a_frame_taken_brings_the_dock_the_look_and_the_parts() {
        let (mut live, now) = (live(), Instant::now());
        let before = on_screen(&mut live, now);
        let broken = frame(2, 2, Delta { front: u32::MAX, back: 0, middle: vec![] });
        assert!(!arrive(&mut live, broken, now), "a resync asked");
        let mut renewed = other(frame(1, 3, Delta::whole(&pieces())));
        renewed.slots = vec![Slot { part: Part::Toast, at: 2 }];
        assert!(arrive(&mut live, renewed, now), "the whole frame of generation 3 is taken");
        let after = drawn(&mut live, now);
        assert_ne!(after.0, before.0, "its DockModel and look are on the dock");
        assert_ne!(after.1, before.1, "its toast is shown");
        assert_eq!(after.2, Some(look(Mode::Light, true)), "its look is the parts'");
        assert!(live.motion());
        assert_eq!(live.own_parts(), ["Toast"]);
    }

    /// T6d, guard: on a resync the Mac drops only the screen's list. The
    /// whole frame after it that tells nothing new of the parts (no dock
    /// model, look, toast model, theme change or cursor, only where they
    /// go) leaves the dock, the look, the toast, the cursor as they were,
    /// and opens no theme change: the server need not tell them again.
    #[test]
    fn a_whole_frame_after_a_resync_that_tells_nothing_new_keeps_what_is_drawn_here() {
        let (mut live, now) = (live(), Instant::now());
        let mut f = first(1, 2, zone(), look(Mode::Dark, false), toast(1, "Редактор: появится"));
        f.reveal = Some(scene::local::RevealModel { serial: 3, x: 10.0, y: 10.0, r0: 4.0, secs: 0.42, ago_ms: 0 });
        f.cursor = Some(Cursor::Named("text".into()));
        assert!(arrive(&mut live, f, now), "the whole frame of generation 2 is taken");
        assert!(live.take_reveal().is_some(), "its theme change opens");
        let before = drawn(&mut live, now);
        assert!(!before.0.is_empty() && !before.1.is_empty(), "the dock and the toast are drawn");

        let broken = frame(2, 2, Delta { front: u32::MAX, back: 0, middle: vec![] });
        assert!(!arrive(&mut live, broken, now), "a resync asked");
        assert!(arrive(&mut live, frame(3, 3, Delta::whole(&pieces())), now), "the whole frame of generation 3 is taken");
        assert_eq!(drawn(&mut live, now), before, "the dock, the toast and the look are as they were");
        assert!(live.own_dock() && !live.motion(), "the dock drawn here, «Меньше движения» kept");
        assert_eq!(live.own_parts(), ["Toast"]);
        assert_eq!(live.take_reveal(), None, "no theme change opens again");
        assert_eq!(live.cursor(), Some(&Cursor::Named("text".into())), "the cursor kept");
    }

    // ---- T16b: the refresh of the Mac's screen goes to the server ----

    #[test]
    fn the_screens_refresh_goes_in_hello_and_in_screens() {
        let mut live = live();
        live.resized(1512, 982, 2.0);
        // The window opens on the Mac's 120 Hz screen. `Hello` carries
        // `self.screen` (`Do::Connect`), `Screens` the same.
        assert!(live.refresh(120_000), "the screen's refresh is news, yet the server is not told");
        assert_eq!(live.screen.refresh_mhz, 120_000, "the screen in Hello and Screens says {} mHz, the Mac's is 120 Hz", live.screen.refresh_mhz);
        assert!(!live.refresh(120_000), "the same refresh again: Screens for nothing");
        // Moved to a 60 Hz screen of the same size and scale: only the
        // refresh changed, and that alone tells the server.
        assert!(live.refresh(60_000), "moved to a 60 Hz screen: the server is not told");
        assert_eq!(live.screen.refresh_mhz, 60_000);
        // A resize keeps it.
        live.resized(1600, 1000, 2.0);
        assert_eq!(live.screen.refresh_mhz, 60_000, "a resize lost the refresh");
    }

    // ---- T25: a picture too big for one message comes in parts ----

    /// A picture of `w`×`h` whose bytes say where they are.
    fn picture(w: u32, h: u32) -> (BitmapRef, Vec<u8>) {
        let rgba: Vec<u8> = (0..(w * h * 4) as usize).map(|i| (i / 4093 % 253) as u8).collect();
        (BitmapRef { width: w, height: h, blob: nova_remote_protocol::BlobId::of(&rgba) }, rgba)
    }

    #[test]
    fn parts_from_the_net_make_one_picture() {
        // A 4K screenshot: 33 MB, over the 16 MiB of one message.
        let mut live = live();
        let now = Instant::now();
        let (r, rgba) = picture(3840, 2160);
        assert_eq!(live.bitmap(&r), None, "asked for");
        let chunks: Vec<&[u8]> = rgba.chunks(surface::BATCH_BYTES).collect();
        let of = chunks.len() as u32;
        assert!(of > 4, "{of} parts");
        for (n, chunk) in chunks.iter().enumerate() {
            live.news(FromNet::Part { id: r.blob, part: n as u32, of, bytes: chunk.to_vec() }, None, now);
        }
        let got = live.bitmap(&r).expect("the picture is here once its last part came");
        assert_eq!((got.width, got.height), (3840, 2160));
        assert!(got.rgba[..] == rgba[..], "its pixels are the parts joined in order");
    }
}

/// T-wire: a window's session for tests, the server's news
/// fed by hand and what the window sends read back (also for `app.rs`).
#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use nova_anim::RectF;
    use nova_paint::TextStyle;
    use nova_remote_protocol::hello::{Offers, Welcome};
    use nova_remote_protocol::scene::local::bar::{Agents, BarModel, Lit};
    use nova_remote_protocol::scene::local::windows::{Desks, RestWindow, SurfaceAt, WinStart, WindowsModel};
    use nova_remote_protocol::scene::local::{Dock, DockModel, Look, Model, Slot};
    use nova_remote_protocol::scene::{Delta, Frame, Piece};
    use nova_remote_protocol::surface::SurfaceId;
    use nova_remote_protocol::Peer;
    use nova_theme::{Mode, Theme};
    use std::sync::Mutex;
    use tokio::sync::mpsc::UnboundedReceiver;

    pub struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    pub fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    pub fn look(motion: bool) -> Look {
        let theme = Theme::from_json(include_str!("../../../design/tokens.json")).expect("the theme's tokens");
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
    }

    /// A window's session on a connection with no network, and what it sends.
    pub fn wired() -> (Live, UnboundedReceiver<ToNet>) {
        let mut live = Live::new(Arc::new(|_: Wake| {}));
        let (net, sent, _) = Net::faked();
        live.net = Some(net);
        (live, sent)
    }

    /// What the window sent since last asked.
    pub fn sent(rx: &mut UnboundedReceiver<ToNet>) -> Vec<ToNet> {
        let mut all = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            all.push(msg);
        }
        all
    }

    /// The server welcomed the window, offering `offers`.
    pub fn welcomed(live: &mut Live, offers: Offers, now: Instant) {
        let attach = Attach { port: 1, fingerprint: "f".into(), token: "t".into(), versions: (1, 1), build: String::new() };
        live.session.on(Event::Connect, now);
        live.session.on(Event::Ssh(Ok(attach)), now);
        let server = Peer { offers, ..Peer::default() };
        let welcome = Welcome { version: 1, session: "s".into(), ticket: "t".into(), server };
        live.news(FromNet::Answered(nova_remote_protocol::Answer::Welcome(welcome)), None, now);
        assert!(matches!(live.state(), State::Live { .. }), "the harness: the session is live");
    }

    pub const ZONE: RectF = RectF { x: 0.0, y: 32.0, w: 1280.0, h: 768.0 };

    /// Window `id` resting at `frame`, its one surface numbered as it is.
    pub fn rest(id: u64, frame: RectF) -> RestWindow {
        RestWindow {
            id: nova_core::WindowId(id),
            frame,
            title: format!("Окно {id}"),
            app_id: "foot".into(),
            focused: false,
            maximized: false,
            fullscreen: false,
            decorated: true,
            strip: None,
            clear: false,
            shadow: true,
            input: frame,
            dialog: false,
            scale: 1.0,
            alpha: 1.0,
            shade: 0.0,
            tabs: vec![],
            content: (0.0, 44.0),
            surfaces: vec![SurfaceAt { surface: SurfaceId(id), at: (0.0, 0.0), size: (frame.w, frame.h - 44.0), root: true }],
            spark: false,
            parent: None,
            modal: false,
        }
    }

    pub fn windows(windows: Vec<RestWindow>, starts: Vec<(u64, WinStart)>, desks: Desks) -> Model {
        Model::Windows(Box::new(WindowsModel { zone: ZONE, windows, starts, spark: false, desks }))
    }

    pub fn bar() -> Model {
        Model::Bar(Box::new(BarModel {
            output: (1280.0, 800.0),
            zone: RectF::new(0.0, 0.0, 1280.0, 800.0),
            workspaces: 3,
            active_workspace: 1,
            own_desks: vec![],
            game: (false, false, false),
            focused: None,
            looks: vec![],
            clock: "14:20".into(),
            date: "вс 1 нояб.".into(),
            layout: "RU".into(),
            agents: Agents { count: 0, busy: false, service: 0, sessions: 0, working: 0, waiting: 0, ..Agents::default() },
            tray: vec![],
            pins: vec![],
            pin_drop: 0,
            music: None,
            lit: Lit::default(),
            dev_build: false,
            recording: None,
            away: (0.0, 1.0),
            away_to: None,
            focus: None,
        }))
    }

    /// A dock laid out over the whole screen, with one window.
    pub fn dock_model() -> DockModel {
        DockModel {
            zone: RectF::new(0.0, 0.0, 1280.0, 800.0),
            windows: vec![(nova_core::WindowId(3), "foot".into())],
            minimized: vec![],
            elsewhere: vec![],
            looks: vec![],
            starting: vec![],
            away: (0.0, 1.0),
            toast: false,
            peak: 1.0,
        }
    }

    pub fn pieces() -> Vec<Piece> {
        vec![Piece::Prim(Prim::Opacity(1.0)), Piece::Prim(Prim::Opacity(0.5))]
    }

    /// Frame `serial` of this window's screen, with slots for `parts` at
    /// the end of its list and `models` of them; no dock, no look.
    pub fn frame(serial: u64, parts: &[Part], models: Vec<Model>) -> Frame {
        Frame {
            screen: SCREEN.into(),
            serial,
            epoch: 1,
            size: (1280.0, 800.0),
            wall: None,
            prims: Delta::whole(&pieces()),
            places: vec![],
            layers: vec![],
            cursor: None,
            dock: None,
            look: None,
            moving: None,
            slots: parts.iter().map(|&part| Slot { part, at: 2 }).collect(),
            models,
            reveal: None,
            agent_pointer: None,
        }
    }

    pub fn with_dock(mut f: Frame) -> Frame {
        f.dock = Some(Dock { at: 2, model: Some(Box::new(dock_model())) });
        f
    }

    pub fn arrive(live: &mut Live, f: Frame, now: Instant) -> bool {
        live.news(FromNet::Frame(Box::new(f)), None, now)
    }

    /// T37b: the server's news `msg` as the connection hands
    /// it over (an app window's frame, `Gone`, `Size`), with no GPU or `gpu`.
    pub fn hear(live: &mut Live, msg: FromNet, gpu: Option<(&wgpu::Device, &wgpu::Queue)>, now: Instant) -> bool {
        live.news(msg, gpu, now)
    }

    /// One frame of the window at `now`, as `app.rs` draws it: what moves
    /// here steps on, then the screen's prims. Whether frames are still due.
    pub fn draw(live: &mut Live, now: Instant) -> bool {
        let moving = live.tick(now);
        live.prims(&mut Mono, now);
        moving
    }

    /// Where the pixels of surface `id` go now, and how opaque; none when
    /// nothing here places them.
    pub fn placed(live: &Live, id: u64) -> Option<(RectF, f32)> {
        live.drawing.places().into_iter().find(|p| p.surface == SurfaceId(id)).map(|p| (p.rect, p.alpha))
    }

    // ---- logs ----

    struct Catch(Arc<Mutex<Vec<(tracing::Level, String)>>>);

    struct Text(String);

    impl tracing::field::Visit for Text {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push_str(&format!("{}={:?} ", field.name(), value));
        }
    }

    impl tracing::Subscriber for Catch {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0.lock().unwrap().push((*event.metadata().level(), text.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The process-wide subscriber: drops everything but answers every
    /// callsite "sometimes", so that a line first reached outside `warned`
    /// is not cached as "never" (as in `net.rs`'s tests).
    struct Quiet;

    impl tracing::Subscriber for Quiet {
        fn register_callsite(&self, _: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
            tracing::subscriber::Interest::sometimes()
        }
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            false
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    static QUIET: std::sync::Once = std::sync::Once::new();

    /// The warnings logged on this thread while `run` runs.
    pub fn warned<T>(run: impl FnOnce() -> T) -> (T, Vec<String>) {
        QUIET.call_once(|| {
            let _ = tracing::subscriber::set_global_default(Quiet);
        });
        let lines = Arc::new(Mutex::new(Vec::new()));
        let out = tracing::subscriber::with_default(Catch(lines.clone()), run);
        let warnings = lines.lock().unwrap().iter().filter(|(l, _)| *l == tracing::Level::WARN).map(|(_, t)| t.clone()).collect();
        (out, warnings)
    }

    /// T65d: every line logged on this thread while `run`
    /// runs, with its level.
    pub fn logged<T>(run: impl FnOnce() -> T) -> (T, Vec<(tracing::Level, String)>) {
        QUIET.call_once(|| {
            let _ = tracing::subscriber::set_global_default(Quiet);
        });
        let lines = Arc::new(Mutex::new(Vec::new()));
        let out = tracing::subscriber::with_default(Catch(lines.clone()), run);
        let all = lines.lock().unwrap().clone();
        (out, all)
    }
}


/// T-wire: the Mac's window wired to what the client crates run (T25b,
/// T29b, T30b, T31b, T32).
#[cfg(test)]
mod wire_tests {
    use super::testkit::*;
    use super::*;
    use nova_anim::RectF;
    use nova_remote_client::local::LocalDock;
    use nova_remote_protocol::hello::Offers;
    use nova_remote_protocol::scene::local::windows::{Desks, RestWindow, WinStart};
    use nova_remote_protocol::scene::local::{Dock, DockModel, Look, RecolorModel};
    use nova_remote_protocol::scene::{AgentPointer, Delta, Frame, Piece};
    use nova_remote_protocol::surface::{SurfaceId, BATCH_BYTES};
    use nova_theme::{Color, Recolor};

    // ---- T25b: one warning for a picture refused, not one a part ----

    /// A picture of `w`×`h` whose bytes say where they are, and its parts.
    fn picture(w: u32, h: u32) -> (BitmapRef, Vec<Vec<u8>>) {
        let rgba: Vec<u8> = (0..(w * h * 4) as usize).map(|i| (i / 4093 % 253) as u8).collect();
        let r = BitmapRef { width: w, height: h, blob: nova_remote_protocol::BlobId::of(&rgba) };
        (r, rgba.chunks(BATCH_BYTES).map(<[u8]>::to_vec).collect())
    }

    fn part(live: &mut Live, r: &BitmapRef, parts: &[Vec<u8>], n: usize) {
        let of = parts.len() as u32;
        live.news(FromNet::Part { id: r.blob, part: n as u32, of, bytes: parts[n].clone() }, None, Instant::now());
    }

    /// Asked again, as a frame showing it asks, the picture comes whole.
    fn comes_again_whole(live: &mut Live, r: &BitmapRef, parts: &[Vec<u8>]) {
        assert_eq!(live.bitmap(r), None, "the picture refused is asked for again");
        for n in 0..parts.len() {
            part(live, r, parts, n);
        }
        assert!(live.bitmap(r).is_some(), "and taken when it comes again whole");
    }

    #[test]
    fn a_picture_whose_part_is_refused_is_one_warning() {
        let (mut live, _sent) = wired();
        let (r, parts) = picture(3840, 2160);
        assert!(parts.len() > 4, "{} parts", parts.len());
        assert_eq!(live.bitmap(&r), None, "asked for");
        let ((), warnings) = warned(|| {
            part(&mut live, &r, &parts, 0);
            part(&mut live, &r, &parts, 1);
            // Part 1 again (a broken server): the picture is refused.
            part(&mut live, &r, &parts, 1);
            // The rest of it is still on its way.
            for n in 2..parts.len() {
                part(&mut live, &r, &parts, n);
            }
        });
        assert_eq!(warnings.len(), 1, "one picture refused is one warning, not one for each part after it: {warnings:#?}");
        comes_again_whole(&mut live, &r, &parts);
    }

    #[test]
    fn the_rest_of_a_picture_the_connection_refused_is_no_warning_here() {
        // The connection could not unpack part 1: it warned and said the
        // picture is missing (`net.rs`, `Blob::Part`). Its other parts
        // still come.
        let (mut live, _sent) = wired();
        let (r, parts) = picture(3840, 2160);
        assert_eq!(live.bitmap(&r), None, "asked for");
        let ((), warnings) = warned(|| {
            part(&mut live, &r, &parts, 0);
            live.news(FromNet::Missing(r.blob), None, Instant::now());
            for n in 2..parts.len() {
                part(&mut live, &r, &parts, n);
            }
        });
        assert!(warnings.is_empty(), "the connection warned of it already: the parts after it are no news: {warnings:#?}");
        comes_again_whole(&mut live, &r, &parts);
    }

    // ---- T29b: a window shown again, its pixels awaited ----

    const ICON: RectF = RectF { x: 611.5, y: 728.0, w: 48.0, h: 48.0 };

    fn two() -> Vec<RestWindow> {
        vec![rest(1, RectF::new(80.0, 120.0, 600.0, 400.0)), rest(2, RectF::new(400.0, 200.0, 700.0, 500.0))]
    }

    /// Where window 2's pixels go at rest: under its title bar.
    const TWO_AT_REST: RectF = RectF { x: 400.0, y: 244.0, w: 700.0, h: 456.0 };

    fn minimized() -> (u64, WinStart) {
        (1, WinStart::Minimized { id: nova_core::WindowId(2), icon: ICON })
    }

    fn restored() -> (u64, WinStart) {
        (2, WinStart::Restored { id: nova_core::WindowId(2), icon: ICON })
    }

    /// Windows 1 and 2 drawn here, come at `t0`.
    fn two_shown(live: &mut Live, t0: Instant) {
        let mut f = frame(1, &[Part::Windows], vec![windows(two(), vec![], Desks::default())]);
        f.look = Some(Box::new(look(true)));
        assert!(arrive(live, f, t0), "the harness: the frame is taken");
        draw(live, t0);
        assert_eq!(placed(live, 2), Some((TWO_AT_REST, 1.0)), "the harness: window 2 at rest");
    }

    /// Window 2 minimized at `at`, its flight drawn frame by frame to its end.
    fn minimize_two(live: &mut Live, at: Instant) -> Instant {
        assert!(arrive(live, frame(2, &[Part::Windows], vec![windows(two()[..1].to_vec(), vec![minimized()], Desks::default())]), at));
        let mut t = at;
        while draw(live, t) {
            t += ms(16);
            assert!(t < at + ms(5000), "the harness: the flight into the dock ends");
        }
        assert_eq!(placed(live, 2), None, "the harness: window 2 is in the dock");
        t
    }

    fn restore_two(live: &mut Live, at: Instant) {
        assert!(arrive(live, frame(3, &[Part::Windows], vec![windows(two(), vec![minimized(), restored()], Desks::default())]), at));
    }

    #[test]
    fn a_window_shown_again_waits_for_its_pixels_at_most_a_second() {
        // No pixels of window 2 here (no GPU in this test: no window has
        // any): shown again, it waits for them, placed unseen so that the
        // server sends them, but not forever: a lost Resend, a server that
        // never sends, and the window would stay invisible.
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        welcomed(&mut live, Offers::default(), t0);
        two_shown(&mut live, t0);
        let r = minimize_two(&mut live, t0 + ms(16)) + ms(16);
        restore_two(&mut live, r);
        for n in [0, 100, 300, 500] {
            draw(&mut live, r + ms(n));
            let got = placed(&live, 2);
            assert!(
                got.is_some_and(|(_, alpha)| alpha == 0.0),
                "{n} ms after it was shown again, with no pixels here: window 2 waits for them, placed unseen ({got:?})"
            );
        }
        let wake = live.next_move(r + ms(500));
        assert!(wake.is_some_and(|at| at <= r + ms(1000)), "the window wakes to stop waiting by 1 s after Restored: {:?}", wake.map(|w| w - r));
        for n in (516..4000).step_by(16) {
            draw(&mut live, r + ms(n));
        }
        assert_eq!(placed(&live, 2), Some((TWO_AT_REST, 1.0)), "out of the dock in the end, its pixels or not");
    }

    /// A commit of the whole 100 × 100 window `id`.
    fn whole(id: u64) -> FromNet {
        let rect = nova_remote_protocol::surface::Rect::new(0, 0, 100, 100);
        let upload = crate::windows::Upload { moves: vec![], rects: vec![(rect, vec![id as u8; 100 * 100 * 4])] };
        FromNet::Committed { id: SurfaceId(id), serial: 1, upload }
    }

    fn resends(told: &[ToNet]) -> Vec<SurfaceId> {
        told.iter().filter_map(|m| if let ToNet::Surface(surface::ToServer::Resend { id }) = m { Some(*id) } else { None }).collect()
    }

    // T60: a tile of a window that did not decode (`FromNet::Resend`, from
    // the connection) is a `Resend` of that window to the server.
    #[test]
    fn a_tile_that_did_not_decode_asks_the_server_for_the_window_again() {
        let (mut live, mut rx) = wired();
        live.news(FromNet::Resend(SurfaceId(4)), None, Instant::now());
        assert_eq!(resends(&sent(&mut rx)), [SurfaceId(4)]);
    }

    #[test]
    fn a_window_whose_texture_went_over_the_budget_is_asked_again_once_and_flies_out_with_its_pixels() {
        let Some((device, queue)) = nova_render_wgpu::offscreen::for_test() else {
            return;
        };
        let gpu = Some((&device, &queue));
        let (mut live, mut rx) = wired();
        // Room for one window's texture and a bit: 40 000 bytes each.
        live.windows = crate::windows::Windows::with_budget(50_000);
        let t0 = Instant::now();
        let mut f = frame(1, &[Part::Windows], vec![windows(two(), vec![], Desks::default())]);
        f.look = Some(Box::new(look(true)));
        assert!(arrive(&mut live, f, t0));
        for id in [1, 2] {
            live.news(FromNet::Size { id: SurfaceId(id), width: 100, height: 100, scale: 1.0 }, gpu, t0);
            live.news(whole(id), gpu, t0);
        }
        draw(&mut live, t0);
        let landed = minimize_two(&mut live, t0 + ms(16));
        // Hidden, window 2's texture goes over the budget.
        for n in 1..=10 {
            draw(&mut live, landed + ms(16 * n));
        }
        let mut told = sent(&mut rx);
        assert_eq!(resends(&told), [SurfaceId(2)], "the window whose texture went is asked again, whole, once (Resend)");

        let r = landed + ms(200);
        restore_two(&mut live, r);
        for n in [0, 16, 100] {
            draw(&mut live, r + ms(n));
            let got = placed(&live, 2);
            assert!(got.is_some_and(|(_, alpha)| alpha == 0.0), "{n} ms after Restored: its pixels went, it waits for them unseen: {got:?}");
        }
        // Its pixels come again.
        live.news(whole(2), gpu, r + ms(120));
        draw(&mut live, r + ms(136));
        let flying = placed(&live, 2);
        assert!(flying.is_some_and(|(rect, _)| rect != TWO_AT_REST), "its flight out of the dock starts with its pixels: {flying:?}");
        for n in (152..3000).step_by(16) {
            draw(&mut live, r + ms(n));
        }
        assert_eq!(placed(&live, 2), Some((TWO_AT_REST, 1.0)), "out of the dock, where the server has it");
        told.extend(sent(&mut rx));
        assert_eq!(resends(&told), [SurfaceId(2)], "and asked again only once in all");
    }

    // ---- T30b: the dock's accent eases in with the parts' ----

    const INDIGO: [Color; 2] = [Color::hex(0x7F97F8), Color::hex(0x4B5DDF)];
    const ROSE: [Color; 2] = [Color::hex(0xF28CB4), Color::hex(0xE3578E)];

    /// The compositor's accent `n` ms into a change from indigo to rose.
    fn compositor(n: u64) -> [Color; 2] {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        r.to(ROSE, t0, true);
        r.tick(t0 + ms(n));
        r.now()
    }

    fn close(a: [Color; 2], b: [Color; 2]) -> bool {
        let near = |a: Color, b: Color| (a.r - b.r).abs() < 1e-3 && (a.g - b.g).abs() < 1e-3 && (a.b - b.b).abs() < 1e-3;
        near(a[0], b[0]) && near(a[1], b[1])
    }

    fn in_accent(accent: [Color; 2]) -> Look {
        let mut l = look(true);
        l.theme.accent.chosen = accent;
        l
    }

    /// A dock with the password window open: its icon wears the accent
    /// (`nova_shell_ui` `own_apps.rs`, `OwnApp::Polkit`).
    fn asking_dock() -> DockModel {
        let mut m = dock_model();
        m.windows.push((nova_core::WindowId(4), "nova-polkit-agent".into()));
        m
    }

    /// The dock of [`asking_dock`] in `look`, laid out at `now`.
    fn dock_in(look: Look, came: Instant, now: Instant) -> Vec<Prim> {
        let mut d = LocalDock::default();
        d.model(asking_dock(), came);
        d.look(look);
        d.build(&mut Mono, &mut |_| None, now).to_vec()
    }

    fn contains(screen: &[Prim], part: &[Prim]) -> bool {
        !part.is_empty() && screen.windows(part.len()).any(|w| w == part)
    }

    #[test]
    fn the_dock_eases_to_the_new_accent_with_the_parts() {
        let t0 = Instant::now();
        assert_ne!(dock_in(in_accent(INDIGO), t0, t0), dock_in(in_accent(ROSE), t0, t0), "the harness: the dock shows the accent");
        let (mut live, _sent) = wired();
        let mut sent = in_accent(ROSE);
        sent.recolor = Some(RecolorModel { from: INDIGO, event: 1, ago_ms: 0 });
        let mut f = frame(1, &[], vec![]);
        f.dock = Some(Dock { at: 2, model: Some(Box::new(asking_dock())) });
        f.look = Some(Box::new(sent));
        assert!(arrive(&mut live, f, t0));
        for n in [0, 150, 300] {
            let now = t0 + ms(n);
            live.tick(now);
            let screen = live.prims(&mut Mono, now).to_vec();
            let accent = live.drawing.look_now().expect("a look").theme.accent.chosen;
            assert!(close(accent, compositor(n)), "the harness: the parts' accent at {n} ms is NovaOS's (T30)");
            let midway = if n == 150 { " (midway)" } else { "" };
            assert!(
                contains(&screen, &dock_in(in_accent(accent), t0, now)),
                "at {n} ms{midway} the dock is drawn in the accent NovaOS has then ({accent:?}), as the parts are, not in the one it goes to"
            );
        }
    }

    #[test]
    fn a_dock_in_a_look_without_a_change_is_in_its_accent() {
        // Guard: an older server, or a look changed for another reason.
        let t0 = Instant::now();
        let (mut live, _sent) = wired();
        let mut f = frame(1, &[], vec![]);
        f.dock = Some(Dock { at: 2, model: Some(Box::new(asking_dock())) });
        f.look = Some(Box::new(in_accent(ROSE)));
        assert!(arrive(&mut live, f, t0));
        live.tick(t0 + ms(16));
        let screen = live.prims(&mut Mono, t0 + ms(16)).to_vec();
        assert!(contains(&screen, &dock_in(in_accent(ROSE), t0, t0 + ms(16))), "the dock in the look's own accent");
    }

    // ---- T31b: the agent's pointer and its halo, on the frames' word ----

    fn pointing(serial: u64, pointer: Option<AgentPointer>) -> Frame {
        let mut f = frame(serial, &[], vec![]);
        f.agent_pointer = pointer;
        f
    }

    #[test]
    fn the_agents_pointer_shows_with_its_halo_and_wakes_the_window_for_its_fade_only() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        welcomed(&mut live, Offers::default(), t0);
        // The gesture ended as the frame went: the halo holds 1 s, then fades 0.5 s.
        let p = AgentPointer { pos: (640.5, 400.0), event: 1, ago_ms: 0, left_ms: 1500 };
        assert!(arrive(&mut live, pointing(1, Some(p)), t0));
        assert_eq!(live.agent_pointer(t0), Some(p.pos), "the agent's pointer is drawn where the frame says");
        assert_eq!(live.agent_pointer(t0 + ms(999)), Some(p.pos));
        assert!(!live.tick(t0 + ms(500)), "it holds: no frames for it");
        assert_eq!(live.next_move(t0 + ms(500)), Some(t0 + ms(1000)), "the window wakes when it starts to fade, and not before");
        // A later frame with the same event: the fade goes on from when it first came.
        assert!(arrive(&mut live, pointing(2, Some(p)), t0 + ms(1050)));
        assert!(live.tick(t0 + ms(1100)), "it fades: a frame every refresh");
        assert!(live.tick(t0 + ms(1250)), "still fading");
        assert_eq!(live.next_move(t0 + ms(1100)), Some(t0 + ms(1500)), "and it wakes when the halo is gone");
        assert_eq!(live.agent_pointer(t0 + ms(1500)), None, "gone with its halo");
        assert!(!live.tick(t0 + ms(1600)), "nothing moves after");
        assert_eq!(live.next_move(t0 + ms(1600)), None, "nothing to wake for");
    }

    #[test]
    fn a_frame_without_the_agents_pointer_takes_it_away() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        let driving = AgentPointer { pos: (10.0, 20.0), event: 3, ago_ms: 0, left_ms: u32::MAX };
        assert!(arrive(&mut live, pointing(1, Some(driving)), t0));
        assert_eq!(live.agent_pointer(t0 + ms(60_000)), Some((10.0, 20.0)), "full while the agent drives");
        assert!(!live.tick(t0 + ms(16)), "no frames while it holds");
        assert_eq!(live.next_move(t0 + ms(16)), None);
        assert!(arrive(&mut live, pointing(2, None), t0 + ms(32)));
        assert_eq!(live.agent_pointer(t0 + ms(32)), None, "a frame without the agent's pointer: it is gone");
    }

    #[test]
    fn no_agent_no_halo_and_no_frames() {
        // Guard: frames that never name the agent's pointer.
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        assert!(arrive(&mut live, pointing(1, None), t0));
        assert_eq!(live.agent_pointer(t0), None);
        assert!(!live.tick(t0 + ms(16)), "nothing moves");
        assert_eq!(live.next_move(t0 + ms(16)), None, "nothing to wake for");
    }

    // ---- T32: the desktops' strip on the Mac ----

    /// Desktop 1 of 3, window 5 on it; window 1 on desktop 0, window 2 on desktop 2.
    fn desks() -> Desks {
        Desks { shown: 1, count: 3, others: vec![(0, vec![rest(1, RectF::new(80.0, 120.0, 600.0, 400.0))]), (2, vec![rest(2, RectF::new(400.0, 200.0, 700.0, 500.0))])], look: None }
    }

    /// The server (offering `offers`) leaves the windows, the bar and the
    /// dock to the window; drawn at `t0`.
    fn on_desk_1(live: &mut Live, offers: Offers, parts: &[Part], t0: Instant) {
        welcomed(live, offers, t0);
        let mut f = with_dock(frame(1, parts, vec![windows(vec![rest(5, RectF::new(300.0, 150.0, 600.0, 400.0))], vec![], desks()), bar()]));
        f.look = Some(Box::new(look(true)));
        assert!(arrive(live, f, t0));
        draw(live, t0);
    }

    fn point(live: &mut Live, (x, y): (f64, f64), now: Instant) {
        live.pointer(PointerMotion { seq: 1, x, y, time: 0 }, now);
    }

    const OFFERED: Offers = Offers { desk_input: true };
    const DRAWN_HERE: [Part; 2] = [Part::Windows, Part::Bar];
    /// On the dock's icon «Редактор» (`dock_model` at rest).
    const ON_DOCK: (f64, f64) = (635.0, 752.0);

    #[test]
    fn under_the_pointer_the_bare_desktop_and_the_servers_offer() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        on_desk_1(&mut live, OFFERED, &DRAWN_HERE, t0);
        for (what, at, bare) in [("the bare desktop", (100.0, 640.0), true), ("window 5", (600.0, 300.0), false), ("the bar", (640.0, 16.0), false), ("the dock", ON_DOCK, false)] {
            point(&mut live, at, t0);
            assert_eq!(live.under(), Under { option: false, bare, desks: true }, "over {what} at {at:?}");
        }
    }

    #[test]
    fn under_an_older_server_or_the_servers_windows_nothing_is_the_desktops() {
        // Guard: a server without `offers.desk_input` slides its own desktops
        // (the trackpad scrolls as before); nor does one whose windows are
        // in its frame, not drawn here.
        let t0 = Instant::now();
        for (what, offers, parts) in [("an older server", Offers::default(), &DRAWN_HERE[..]), ("the windows the server's", OFFERED, &[Part::Bar][..])] {
            let (mut live, _sent) = wired();
            on_desk_1(&mut live, offers, parts, t0);
            for at in [(100.0, 640.0), (600.0, 300.0)] {
                point(&mut live, at, t0);
                assert!(!live.under().desks, "{what}: nothing is the desktops' at {at:?}");
            }
        }
    }

    fn visible(told: &[ToNet], id: u64) -> bool {
        told.iter().any(|m| matches!(m, ToNet::Surface(surface::ToServer::Visible { id: s, visible: true }) if *s == SurfaceId(id)))
    }

    #[test]
    fn a_swipe_shows_the_next_desktop_and_its_lift_goes_to_the_server() {
        let (mut live, mut rx) = wired();
        let t0 = Instant::now();
        on_desk_1(&mut live, OFFERED, &DRAWN_HERE, t0);
        sent(&mut rx);
        // Fingers to the left: desktop 2 comes in from the right.
        live.swipe(Swipe::Start { dx: -32.0 }, ms(8));
        let told = sent(&mut rx);
        assert!(visible(&told, 2), "as the strip starts, desktop 2's window is seen: the server sends its pixels again (Visible): {told:?}");
        for i in 1..=6u64 {
            live.swipe(Swipe::Move { dx: -48.0 }, ms(8 + 8 * i));
        }
        draw(&mut live, t0 + ms(56));
        let five = placed(&live, 5).map(|(r, _)| r);
        assert!(five.is_some_and(|r| r.x < 300.0), "window 5 goes left with the fingers: {five:?}");
        assert!(placed(&live, 2).is_some(), "window 2 comes in with the strip");
        assert!(sent(&mut rx).iter().all(|m| !matches!(m, ToNet::Input(Input::Desk { .. }))), "nothing for the server while the fingers hold it");
        live.swipe(Swipe::End { cancelled: false }, ms(64));
        let desk: Vec<Input> = sent(&mut rx).into_iter().filter_map(|m| if let ToNet::Input(i @ Input::Desk { .. }) = m { Some(i) } else { None }).collect();
        let [Input::Desk { screen, to, origin }] = &desk[..] else { panic!("the lift toward desktop 2 tells the server once: {desk:?}") };
        assert_eq!((screen.as_str(), *to), (SCREEN, 2), "this window's screen, the desktop the strip goes to");
        assert!(*origin > 1.0 && *origin < 2.0, "from where the strip stood: {origin}");
    }

    #[test]
    fn a_swipe_with_the_windows_the_servers_tells_nothing() {
        // Guard: no windows drawn here, no strip here.
        let (mut live, mut rx) = wired();
        let t0 = Instant::now();
        on_desk_1(&mut live, OFFERED, &[Part::Bar], t0);
        sent(&mut rx);
        live.swipe(Swipe::Start { dx: -32.0 }, ms(8));
        live.swipe(Swipe::Move { dx: -300.0 }, ms(16));
        live.swipe(Swipe::End { cancelled: false }, ms(24));
        let told = sent(&mut rx);
        assert!(told.iter().all(|m| !matches!(m, ToNet::Input(Input::Desk { .. }))), "{told:?}");
    }

    // ---- w4-b: before a resync, the last frame taken is told shown ----

    fn scenes(told: &[ToNet]) -> Vec<scene::ToServer> {
        told.iter().filter_map(|m| if let ToNet::Scene(s) = m { Some(s.clone()) } else { None }).collect()
    }

    #[test]
    fn before_a_resync_the_last_frame_taken_is_told_shown() {
        // Frame 2 is taken and its news played here (the dock's model);
        // frame 3 does not fit before the window drew 2. The server lays
        // the whole frame out from the last frame it was told shown: told
        // of 2 first, it does not tell 2's news again (the dock would hop
        // twice). Then, told of 2 already, a resync is only the resync.
        let (mut live, mut rx) = wired();
        let t0 = Instant::now();
        assert!(arrive(&mut live, with_dock(frame(1, &[], vec![])), t0));
        draw(&mut live, t0);
        live.shown();
        let two = [Piece::Prim(Prim::Opacity(1.0)), Piece::Prim(Prim::Opacity(0.25))];
        let mut f = with_dock(frame(2, &[], vec![]));
        f.prims = scene::diff(&pieces(), &two);
        assert!(arrive(&mut live, f, t0), "frame 2 is taken");
        assert_eq!(scenes(&sent(&mut rx)), [scene::ToServer::Shown { screen: SCREEN.into(), serial: 1 }], "the harness: frame 1 was told shown");
        let broken = |serial, epoch| {
            let mut f = frame(serial, &[], vec![]);
            f.epoch = epoch;
            f.prims = Delta { front: u32::MAX, back: 0, middle: vec![] };
            f
        };
        assert!(!arrive(&mut live, broken(3, 1), t0), "frame 3 does not fit");
        let resync = scene::ToServer::Resync { screen: SCREEN.into() };
        assert_eq!(scenes(&sent(&mut rx)), [scene::ToServer::Shown { screen: SCREEN.into(), serial: 2 }, resync.clone()], "frame 2 told shown, then the resync");

        // Guard: the whole frame comes back, is drawn and told shown; the
        // next resync has nothing new to tell first.
        let mut whole = with_dock(frame(4, &[], vec![]));
        whole.epoch = 2;
        assert!(arrive(&mut live, whole, t0));
        draw(&mut live, t0);
        live.shown();
        sent(&mut rx);
        assert!(!arrive(&mut live, broken(5, 2), t0));
        assert_eq!(scenes(&sent(&mut rx)), [resync], "frame 4 was told shown already");
    }

    /// The languages the window told the server, in order.
    fn languages(rx: &mut tokio::sync::mpsc::UnboundedReceiver<ToNet>) -> Vec<String> {
        sent(rx).into_iter().filter_map(|m| if let ToNet::Input(Input::Language { lang }) = m { Some(lang) } else { None }).collect()
    }

    #[test]
    fn the_server_hears_the_macs_language_as_it_connects_and_as_it_switches() {
        let t0 = Instant::now();
        let (mut live, mut rx) = wired();
        // Read as the window opened, before any server: nothing to tell yet.
        live.language(Some("ru".into()));
        assert_eq!(languages(&mut rx), Vec::<String>::new(), "no session yet");
        welcomed(&mut live, Offers::default(), t0);
        assert_eq!(languages(&mut rx), ["ru"], "told as the server welcomes the window");

        // The window comes to the front with the same language: told once.
        live.language(Some("ru".into()));
        assert_eq!(languages(&mut rx), Vec::<String>::new());
        // ⌘Space on the Mac: the server hears the new one, and the old again.
        live.language(Some("en".into()));
        live.language(Some("ru".into()));
        assert_eq!(languages(&mut rx), ["en", "ru"]);
        // A source of no language (or no Mac): the server's layout stays.
        live.language(None);
        assert_eq!(languages(&mut rx), Vec::<String>::new());
        live.language(Some("ru".into()));
        assert_eq!(languages(&mut rx), Vec::<String>::new(), "still the one told");
    }
}

/// T37b: a window drawn from its scene leaves the session's
/// replica as it goes, or comes by its pixels again; a press over it still
/// goes to the server, where the pointer is on the screen.
#[cfg(test)]
mod t37b {
    use super::testkit::*;
    use super::*;
    use nova_anim::RectF;
    use nova_core::WindowId;
    use nova_remote_protocol::hello::Offers;
    use nova_remote_protocol::scene::{Lenient, Piece, Place};
    use nova_remote_protocol::surface::{AppBody, AppFrame, SurfaceId};

    const A: SurfaceId = SurfaceId(5);
    const B: SurfaceId = SurfaceId(9);
    /// Where the scene puts window A on the screen.
    const AT: RectF = RectF { x: 200.0, y: 100.0, w: 640.0, h: 480.0 };

    fn app_frame(id: SurfaceId, serial: u64) -> AppFrame {
        let body = AppBody::Whole(vec![Lenient::Known(Piece::Prim(Prim::Opacity(0.5)))]);
        AppFrame { id, serial, epoch: 1, at_us: 0, size: (AT.w, AT.h), scale: 2.0, motion: true, body, hints: None, done: true }
    }

    /// A live window's session with app windows A and B in the replica, A
    /// placed by the screen's frame at [`AT`].
    fn with_scenes(now: Instant) -> (Live, tokio::sync::mpsc::UnboundedReceiver<ToNet>) {
        let (mut live, mut rx) = wired();
        welcomed(&mut live, Offers::default(), now);
        let mut screen = frame(1, &[], vec![]);
        screen.places = vec![Place { window: WindowId(A.0), surface: A, rect: AT, radius: 0.0, alpha: 1.0 }];
        arrive(&mut live, screen, now);
        for id in [A, B] {
            hear(&mut live, FromNet::Scene(Box::new(app_frame(id, 1))), None, now);
            assert!(live.session.scenes().window(id).is_some(), "the harness: window {id:?} is in the replica");
        }
        sent(&mut rx);
        (live, rx)
    }

    /// Acceptance (2): `Gone` takes the window's replica out of the
    /// session; the other window keeps its own.
    #[test]
    fn gone_takes_the_windows_replica_away() {
        let now = Instant::now();
        let (mut live, _rx) = with_scenes(now);
        hear(&mut live, FromNet::Gone(A), None, now);
        assert!(live.session.scenes().window(A).is_none(), "A went: its replica with it");
        assert!(live.session.scenes().window(B).is_some(), "B stays");
    }

    /// Acceptance (2): `Size` (the window comes by its pixels again) takes
    /// its replica out of the session too.
    #[test]
    fn size_takes_the_windows_replica_away() {
        let now = Instant::now();
        let (mut live, _rx) = with_scenes(now);
        hear(&mut live, FromNet::Size { id: A, width: 1280, height: 960, scale: 2.0 }, None, now);
        assert!(live.session.scenes().window(A).is_none(), "A comes by its pixels: its replica goes");
        assert!(live.session.scenes().window(B).is_some(), "B stays");
    }

    /// Guard, acceptance (1): a press over an app window its hints send to
    /// the server (all of them do, for now) goes as before: the button
    /// where the pointer is on the screen, not in the window.
    #[test]
    fn a_press_over_an_apps_window_its_hints_send_on_goes_as_before() {
        let now = Instant::now();
        let (mut live, mut rx) = with_scenes(now);
        let (x, y) = (f64::from(AT.x) + 30.0, f64::from(AT.y) + 20.0);
        live.button(Input::Button { button: button::LEFT, pressed: true, x, y, time: 7 }, &mut Mono, now);
        let presses: Vec<Input> = sent(&mut rx).into_iter().filter_map(|m| if let ToNet::Input(i) = m { Some(i) } else { None }).collect();
        assert_eq!(presses, [Input::Button { button: button::LEFT, pressed: true, x, y, time: 7 }], "the press goes to the server where it was made");
    }
}

/// T65: on the Mac's desk, «Выйти в терминал» is «Перезапустить стол».
/// The desk ends; the server says it stops (`Bye(Stopping)`) and the link
/// drops; coming back with the ticket finds no desk (nova-remoted refuses:
/// nobody to attach to), and only `nova-remote attach` starts one. So the
/// Mac starts over over SSH by itself and gets a new desk, instead of
/// stopping at «NovaOS на сервере не запущена…» until the person presses
/// «Подключиться». The session is driven as the window drives it, but
/// what it asks to do is read, not done: no SSH, no network.
#[cfg(test)]
mod t65 {
    use super::testkit::{look, Mono};
    use super::*;
    use nova_anim::RectF;
    use nova_remote_client::session::FIRST_RETRY;
    use nova_remote_protocol::hello::{Auth, Peer, Refusal, Welcome};
    use nova_remote_protocol::scene::local::menus::{MenuModel, MenusModel, PowerModel, PowerPick};
    use nova_remote_protocol::scene::local::{Model, Slot};
    use nova_remote_protocol::Leave;

    /// What today's nova-remoted says when a client comes back to a desk
    /// that ended (`hub.rs`, `ensure_feed`).
    const NO_DESK: &str = "NovaOS на сервере не запущена в режиме Remote Navision (nova-comp --backend remote).";

    fn attach(token: &str) -> Attach {
        Attach { port: 60001, fingerprint: "fp".into(), token: token.into(), versions: (1, 1), build: String::new() }
    }

    fn welcome(ticket: &str) -> Event {
        Event::Answered(Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: ticket.into(), server: Peer::default() }))
    }

    /// A window on its desk, with the ticket `tk1`.
    fn on_the_desk(now: Instant) -> Live {
        let mut live = Live::new(Arc::new(|_: Wake| {}));
        assert_eq!(live.session.on(Event::Connect, now), [Do::RunSsh]);
        live.session.on(Event::Ssh(Ok(attach("t1"))), now);
        live.session.on(welcome("tk1"), now);
        assert!(matches!(live.state(), State::Live { .. }), "the harness: the session is live");
        live
    }

    /// The desk ended: the server said it stops, then the link dropped.
    /// Whatever the session asks to do, the server answers as nova-remoted
    /// does with no desk, until it runs SSH; the steps it went through.
    fn the_desk_ends(live: &mut Live, now: Instant) -> Vec<Do> {
        let mut did = live.session.on(Event::Left(Leave::Stopping), now);
        did.extend(live.session.on(Event::Dropped("the compositor went away".into()), now));
        let mut todo = did.clone();
        let mut at = now;
        for _ in 0..8 {
            let Some(next) = todo.pop() else { break };
            let event = match next {
                Do::WakeAt(due) => {
                    at = due;
                    Event::Due
                }
                Do::Connect { auth: Auth::Ticket(_), .. } => Event::Answered(Answer::Refused(Refusal::Other(NO_DESK.into()))),
                Do::Connect { .. } | Do::RunSsh | Do::Close => continue,
            };
            assert!(!matches!(live.state(), State::Failed(_)), "the desk ended: the Mac does not give up ({:?}) after {did:?}", live.state());
            let more = live.session.on(event, at);
            did.extend(more.iter().cloned());
            todo.extend(more);
            if did.contains(&Do::RunSsh) {
                break;
            }
        }
        assert!(at <= now + FIRST_RETRY, "it comes back as soon as after a drop: {:?}", at - now);
        did
    }

    #[test]
    fn t65_after_the_desk_ended_the_mac_starts_a_new_one_over_ssh() {
        let now = Instant::now();
        let mut live = on_the_desk(now);
        let did = the_desk_ends(&mut live, now);
        assert!(did.contains(&Do::RunSsh), "`nova-remote attach` starts a new desk: {did:?}, now {:?}", live.state());
        assert_eq!(live.state(), &State::Ssh);
        // The new desk's token, not the ended desk's ticket.
        let go = live.session.on(Event::Ssh(Ok(attach("t2"))), now);
        assert_eq!(go, [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Token("t2".into()) }]);
        assert!(live.session.on(welcome("tk2"), now).is_empty());
        assert!(matches!(live.state(), State::Live { .. }), "on the new desk: {:?}", live.state());
    }

    #[test]
    fn t65_a_new_desk_that_does_not_come_up_is_said_not_tried_forever() {
        let now = Instant::now();
        let mut live = on_the_desk(now);
        the_desk_ends(&mut live, now);
        assert_eq!(live.state(), &State::Ssh, "the harness: it went to SSH");
        live.session.on(Event::Ssh(Ok(attach("t2"))), now);
        let did = live.session.on(Event::Answered(Answer::Refused(Refusal::Other(NO_DESK.into()))), now);
        assert!(!did.contains(&Do::RunSsh), "a fresh start refused is not started again: {did:?}");
        assert!(matches!(live.state(), State::Failed(why) if why == NO_DESK), "the person reads why: {:?}", live.state());
    }

    /// Guard: a link that dropped with no word of the server (Wi‑Fi) comes
    /// back to the same desk with the ticket, the same windows on it.
    #[test]
    fn t65_a_plain_drop_comes_back_to_the_same_desk() {
        let now = Instant::now();
        let mut live = on_the_desk(now);
        assert_eq!(live.session.on(Event::Dropped("timeout".into()), now), [Do::WakeAt(now + FIRST_RETRY)]);
        let go = live.session.on(Event::Due, now + FIRST_RETRY);
        assert_eq!(go, [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Ticket("tk1".into()) }]);
    }

    /// The texts the Mac draws of its power menu, open as the server says.
    fn power_menu(confirm: Option<PowerPick>) -> Vec<String> {
        let now = Instant::now();
        let mut drawing = Drawing::default();
        drawing.look(look(true));
        let power = PowerModel { name: "владелец".into(), account: "novamac@nova".into(), confirm, ..PowerModel::default() };
        let menus = MenusModel { size: (1280.0, 800.0), zone: RectF::new(0.0, 0.0, 1280.0, 800.0), open: vec![MenuModel::Power(power)] };
        drawing.frame(vec![Model::Menus(menus)], &[Slot { part: Part::Menus, at: 0 }], now);
        let later = now + Duration::from_secs(2);
        drawing.step(later);
        let parts = drawing.prims(&mut Mono, &mut |_| None, later);
        let texts: Vec<String> = parts.into_iter().flat_map(|(_, prims)| prims).filter_map(|p| match p { Prim::Text { text, .. } => Some(text), _ => None }).collect();
        assert!(texts.iter().any(|t| t == "владелец"), "the harness: the power menu is drawn: {texts:?}");
        texts
    }

    #[test]
    fn t65_the_macs_power_menu_restarts_the_desk() {
        let texts = power_menu(None);
        assert!(texts.iter().any(|t| t == "Перезапустить стол"), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("терминал")), "no console to quit to on the Mac: {texts:?}");
        let ask = power_menu(Some(PowerPick::ExitToConsole));
        assert!(ask.iter().any(|t| t == "Перезапустить стол?"), "{ask:?}");
        assert!(!ask.iter().any(|t| t.contains("novaos") || t.contains("Ubuntu")), "no «команда novaos» on the Mac: {ask:?}");
    }
}

/// T37d: what the observer of T37b found. A hint's motion
/// begun since the last frame asks for the Mac's next frame at once, and
/// a wheel the server takes does too while the hint it started moves.
/// Input over an app window goes into its hints only where nothing is
/// drawn over it on the screen (the server's popover, the dock, a part
/// drawn here) and only to a window that is seen (not one waiting unseen
/// for its pixels, not a picture flying into the Dock); its point is in
/// the window's own points however its place is scaled; the fingers'
/// scroll stays with the window they began over until they lift, and
/// the hints hear the source. The session's hints move nothing and
/// answer nothing yet (T45–T48): a test's hints ([`Live::hints`]) take
/// their place and tell what they were given.
#[cfg(test)]
mod t37d {
    use super::testkit::*;
    use super::*;
    use nova_anim::RectF;
    use nova_core::WindowId;
    use nova_paint::PlateStyle;
    use nova_remote_protocol::hello::Offers;
    use nova_remote_protocol::input::ScrollSource;
    use nova_remote_protocol::scene::local::menus::{MenuModel, MenusModel, PowerModel};
    use nova_remote_protocol::scene::local::windows::{Desks, RestWindow, WinStart};
    use nova_remote_protocol::scene::local::Model;
    use nova_remote_protocol::scene::{Delta, Frame, Lenient, Piece, Place};
    use nova_remote_protocol::surface::{AppBody, AppFrame, SurfaceId};
    use nova_theme::Color;
    use std::sync::Mutex;

    const A: SurfaceId = SurfaceId(5);
    const B: SurfaceId = SurfaceId(9);
    /// The server's window that comes by its pixels.
    const P: SurfaceId = SurfaceId(3);
    /// Where the scene puts window A on the screen, at rest: as big as the window.
    const AT: RectF = RectF { x: 200.0, y: 100.0, w: 640.0, h: 480.0 };

    /// What the test's hints were told, and how they move.
    #[derive(Default)]
    struct Heard {
        /// The input they were given, over which window, in order (a
        /// release apart, in `releases`).
        inputs: Vec<(SurfaceId, apps::Input)>,
        /// T45b: the windows the mouse's button was let go to, in order.
        releases: Vec<SurfaceId>,
        /// Window, from, until: its hints move meanwhile.
        motion: Option<(SurfaceId, Instant, Instant)>,
        /// An input starts a motion this long on its window (a press
        /// easing in), and still goes to the server.
        starts: Option<Duration>,
    }

    struct Hints(Arc<Mutex<Heard>>);

    impl Motions for Hints {
        fn moving(&self, id: SurfaceId, now: Instant) -> bool {
            self.0.lock().unwrap().motion.is_some_and(|(w, from, until)| w == id && from <= now && now < until)
        }

        fn frame(&mut self, _: SurfaceId, _: &mut Vec<(u32, Prim)>, _: Instant) {}

        fn input(&mut self, id: SurfaceId, input: apps::Input, now: Instant) -> apps::Route {
            let mut heard = self.0.lock().unwrap();
            if input == apps::Input::Release {
                heard.releases.push(id);
                return apps::Route::Server;
            }
            heard.inputs.push((id, input));
            if let Some(long) = heard.starts {
                heard.motion = Some((id, now, now + long));
            }
            apps::Route::Server
        }
    }

    /// The test's hints in place of the session's.
    fn hints(live: &mut Live) -> Arc<Mutex<Heard>> {
        let heard = Arc::new(Mutex::new(Heard::default()));
        live.hints = Some(Box::new(Hints(heard.clone())));
        heard
    }

    fn inputs(heard: &Arc<Mutex<Heard>>) -> Vec<(SurfaceId, apps::Input)> {
        std::mem::take(&mut heard.lock().unwrap().inputs)
    }

    fn ids(heard: &Arc<Mutex<Heard>>) -> Vec<SurfaceId> {
        inputs(heard).into_iter().map(|(id, _)| id).collect()
    }

    /// App window `id`'s frame: a window of `size` points.
    fn app_frame(id: SurfaceId, size: (f32, f32)) -> AppFrame {
        let body = AppBody::Whole(vec![Lenient::Known(Piece::Prim(Prim::Opacity(1.0)))]);
        AppFrame { id, serial: 1, epoch: 1, at_us: 0, size, scale: 2.0, motion: true, body, hints: None, done: true }
    }

    fn place(id: SurfaceId, rect: RectF, alpha: f32) -> Place {
        Place { window: WindowId(id.0), surface: id, rect, radius: 0.0, alpha }
    }

    fn content(id: SurfaceId) -> Piece {
        Piece::Prim(Prim::Content { window: WindowId(id.0) })
    }

    fn plate(id: &str, rect: RectF) -> Piece {
        let grey = Color::hex(0x808080);
        Piece::Prim(Prim::Plate { id: id.into(), rect, style: PlateStyle::fill(8.0, grey, grey) })
    }

    /// The screen's frame `serial`: `list`, the windows where `places` say.
    fn screen(serial: u64, list: Vec<Piece>, places: Vec<Place>) -> Frame {
        let mut f = frame(serial, &[], vec![]);
        f.prims = Delta::whole(&list);
        f.places = places;
        f
    }

    /// A live session, the screen `f` drawn once at `now`, app windows
    /// `apps` (id and size) in the replica, the test's hints in place.
    fn session(f: Frame, apps: &[(SurfaceId, (f32, f32))], now: Instant) -> (Live, tokio::sync::mpsc::UnboundedReceiver<ToNet>, Arc<Mutex<Heard>>) {
        let (mut live, mut rx) = wired();
        welcomed(&mut live, Offers::default(), now);
        assert!(arrive(&mut live, f, now), "the harness: the screen's frame is taken");
        for &(id, size) in apps {
            hear(&mut live, FromNet::Scene(Box::new(app_frame(id, size))), None, now);
            assert!(live.session.scenes().window(id).is_some(), "the harness: window {id:?} is in the replica");
        }
        draw(&mut live, now);
        sent(&mut rx);
        let heard = hints(&mut live);
        (live, rx, heard)
    }

    fn press(live: &mut Live, (x, y): (f64, f64), now: Instant) {
        live.button(Input::Button { button: button::LEFT, pressed: true, x, y, time: 1 }, &mut Mono, now);
        live.button(Input::Button { button: button::LEFT, pressed: false, x, y, time: 2 }, &mut Mono, now);
    }

    fn point(live: &mut Live, (x, y): (f64, f64), now: Instant) {
        live.pointer(PointerMotion { seq: 1, x, y, time: 0 }, now);
    }

    fn scroll(amount: f64, source: ScrollSource, stop: bool) -> Input {
        let v120 = if source == ScrollSource::Wheel { 120 } else { 0 };
        Input::Scroll { axis: Axis::Vertical, amount, v120, source, stop, time: 3 }
    }

    /// The wheel's event `input` with the pointer at `at`.
    fn wheel_at(live: &mut Live, at: (f64, f64), input: Input, now: Instant) -> bool {
        point(live, at, now);
        live.wheel(vec![input], now)
    }

    fn told(rx: &mut tokio::sync::mpsc::UnboundedReceiver<ToNet>) -> Vec<Input> {
        sent(rx).into_iter().filter_map(|m| if let ToNet::Input(i) = m { Some(i) } else { None }).collect()
    }

    fn scrolls(told: &[Input]) -> usize {
        told.iter().filter(|i| matches!(i, Input::Scroll { .. })).count()
    }

    fn presses(told: &[Input]) -> usize {
        told.iter().filter(|i| matches!(i, Input::Button { pressed: true, .. })).count()
    }

    fn centre(r: RectF) -> (f64, f64) {
        (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0))
    }

    // ---- (1) a motion begun between frames, a wheel the server takes ----

    /// The GPU the app windows are drawn with here; none in the macOS
    /// sandbox of an agent (Metal hidden): the test is skipped.
    fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
                nova_render_wgpu::offscreen::for_test()
    }

    /// A live session drawing its app windows with `device`, window A
    /// drawn once at `now` where the scene puts it.
    fn drawn_here(device: &wgpu::Device, queue: &wgpu::Queue, now: Instant) -> (Live, tokio::sync::mpsc::UnboundedReceiver<ToNet>, Arc<Mutex<Heard>>, nova_render_wgpu::Renderer) {
        let (mut live, mut rx) = wired();
        let renderer = crate::shot::renderer(device, queue, &mut live);
        welcomed(&mut live, Offers::default(), now);
        assert!(arrive(&mut live, screen(1, vec![content(A)], vec![place(A, AT, 1.0)]), now));
        hear(&mut live, FromNet::Scene(Box::new(app_frame(A, (AT.w, AT.h)))), Some((device, queue)), now);
        let heard = hints(&mut live);
        assert!(!draw(&mut live, now), "the harness: A drawn at rest, nothing wanted after");
        sent(&mut rx);
        (live, rx, heard, renderer)
    }

    /// Acceptance (1): a hint's motion that begins between two frames of
    /// the Mac (a press, a wheel, a frame of the server started it) asks
    /// for the next frame in the very frame it begins: the window's loop
    /// asks what moves before it draws (`tick`, then the screen's prims),
    /// so what moves is asked at that moment, not as the last frame drew
    /// it. The frame after the motion ends draws it once more at rest,
    /// then none is asked.
    #[test]
    fn t37d_a_motion_begun_between_frames_asks_for_the_next_frame_at_once() {
        let Some((device, queue)) = gpu() else { return };
        let t0 = Instant::now();
        let (mut live, _rx, heard, _renderer) = drawn_here(&device, &queue, t0);
        let t1 = t0 + ms(40);
        heard.lock().unwrap().motion = Some((A, t1, t1 + ms(100)));
        assert!(!draw(&mut live, t0 + ms(16)), "before the motion: no frame wanted");
        assert!(draw(&mut live, t1), "the frame the motion begins in asks for the next one");
        assert!(draw(&mut live, t1 + ms(16)), "and so on while it moves");
        assert!(draw(&mut live, t1 + ms(100)), "the frame after it ends: once more, at rest");
        assert!(!draw(&mut live, t1 + ms(116)), "then nothing moves: no frame wanted");
    }

    /// Acceptance (1): a wheel over an app window that its hints send on
    /// to the server still asks for a frame here when the hint it started
    /// moves (a press would ease in, say); the scroll goes to the server
    /// as before. One that starts nothing asks for no frame.
    #[test]
    fn t37d_a_wheel_the_server_takes_draws_while_the_hint_it_started_moves() {
        let Some((device, queue)) = gpu() else { return };
        let t0 = Instant::now();
        let (mut live, mut rx, heard, _renderer) = drawn_here(&device, &queue, t0);
        let over_a = centre(AT);
        assert!(!wheel_at(&mut live, over_a, scroll(-6.0, ScrollSource::Finger, false), t0 + ms(16)), "a wheel that starts nothing: no frame here");
        assert_eq!(ids(&heard), [A], "the harness: A's hints heard it");
        heard.lock().unwrap().starts = Some(ms(100));
        assert!(wheel_at(&mut live, over_a, scroll(-6.0, ScrollSource::Finger, false), t0 + ms(32)), "the hint the wheel started moves: a frame here, though the server takes the scroll");
        assert_eq!(ids(&heard), [A]);
        assert_eq!(scrolls(&told(&mut rx)), 2, "both scrolls went to the server");
    }

    // ---- (3) what is over the window on the screen takes its input ----

    /// Acceptance (3): a popover, a notification, the lock screen, the
    /// server's dock: what the screen draws over an app window takes the
    /// press and the wheel over it (they go to the server, not into the
    /// window's hints); beside it the window takes them, its desktop's
    /// plates under it notwithstanding.
    #[test]
    fn t37d_what_the_server_draws_over_the_window_takes_its_input() {
        let t0 = Instant::now();
        let popover = RectF::new(300.0, 150.0, 200.0, 120.0);
        let list = vec![plate("desktop", RectF::new(0.0, 0.0, 1280.0, 800.0)), content(A), plate("popover", popover)];
        let (mut live, mut rx, heard) = session(screen(1, list, vec![place(A, AT, 1.0)]), &[(A, (AT.w, AT.h))], t0);

        press(&mut live, centre(popover), t0);
        assert_eq!(inputs(&heard), [], "a press over the popover is not the window's");
        wheel_at(&mut live, centre(popover), scroll(-6.0, ScrollSource::Finger, true), t0);
        assert_eq!(inputs(&heard), [], "nor a wheel over it");
        let told = told(&mut rx);
        assert_eq!((presses(&told), scrolls(&told)), (1, 1), "both went to the server: {told:?}");

        press(&mut live, (700.0, 500.0), t0);
        assert_eq!(inputs(&heard), [(A, apps::Input::Press { pos: (500.0, 400.0) })], "beside the popover the window takes it, in its own points");
    }

    /// Acceptance (3): the dock drawn here over an app window (the window
    /// under all of it) takes the wheel and the press over it; neither
    /// goes into the window's hints.
    #[test]
    fn t37d_the_dock_drawn_here_over_the_window_takes_its_input() {
        let t0 = Instant::now();
        let whole = RectF::new(0.0, 0.0, 1280.0, 800.0);
        let mut f = with_dock(screen(1, vec![content(A), Piece::Prim(Prim::Opacity(1.0))], vec![place(A, whole, 1.0)]));
        f.look = Some(Box::new(look(true)));
        let (mut live, mut rx, heard) = session(f, &[(A, (whole.w, whole.h))], t0);
        assert!(live.own_dock(), "the harness: the dock is drawn here");
        let over = (0..1280).step_by(8).flat_map(|x| (0..800).step_by(8).map(move |y| (x as f32, y as f32))).find(|&at| live.dock.over(at));
        let (x, y) = over.expect("the harness: the dock is somewhere on the screen");
        let at = (f64::from(x), f64::from(y));
        wheel_at(&mut live, at, scroll(-6.0, ScrollSource::Finger, true), t0);
        assert_eq!(inputs(&heard), [], "a wheel over the dock is not the window's");
        press(&mut live, at, t0);
        assert_eq!(inputs(&heard), [], "nor a press");
        assert_eq!(scrolls(&told(&mut rx)), 1, "the wheel went to the server");
    }

    /// Acceptance (3): a part drawn here that takes the pointer (an open
    /// menu takes it everywhere: a click beside it closes it) takes the
    /// wheel over an app window as it takes the press.
    #[test]
    fn t37d_a_part_drawn_here_over_the_window_takes_its_wheel() {
        let t0 = Instant::now();
        let power = PowerModel { name: "владелец".into(), account: "novamac@nova".into(), ..PowerModel::default() };
        let menus = MenusModel { size: (1280.0, 800.0), zone: RectF::new(0.0, 0.0, 1280.0, 800.0), open: vec![MenuModel::Power(power)] };
        let mut f = screen(1, vec![content(A), Piece::Prim(Prim::Opacity(1.0))], vec![place(A, AT, 1.0)]);
        f.slots = vec![nova_remote_protocol::scene::local::Slot { part: Part::Menus, at: 2 }];
        f.models = vec![Model::Menus(menus)];
        f.look = Some(Box::new(look(true)));
        let (mut live, mut rx, heard) = session(f, &[(A, (AT.w, AT.h))], t0);
        let at = centre(AT);
        assert!(live.drawing.takes_pointer((at.0 as f32, at.1 as f32)), "the harness: the open menu takes the pointer over A");
        wheel_at(&mut live, at, scroll(-6.0, ScrollSource::Finger, true), t0);
        assert_eq!(inputs(&heard), [], "a wheel the open menu takes is not the window's");
        press(&mut live, at, t0);
        assert_eq!(inputs(&heard), [], "nor a press (guard)");
        assert_eq!(scrolls(&told(&mut rx)), 1, "the wheel went to the server");
    }

    /// Acceptance (3): a window the scene places but does not show (its
    /// alpha 0) does not take the input over the window under it.
    #[test]
    fn t37d_a_window_placed_unseen_by_the_server_takes_no_input() {
        let t0 = Instant::now();
        let over = RectF::new(400.0, 200.0, 300.0, 200.0);
        let places = vec![place(A, AT, 1.0), place(B, over, 0.0)];
        let (mut live, _rx, heard) = session(screen(1, vec![content(A), content(B)], places), &[(A, (AT.w, AT.h)), (B, (over.w, over.h))], t0);
        press(&mut live, centre(over), t0);
        assert_eq!(ids(&heard), [A], "the press is A's: B over it is not seen");
        wheel_at(&mut live, centre(over), scroll(-6.0, ScrollSource::Finger, true), t0);
        assert_eq!(ids(&heard), [A], "and so is the wheel");
    }

    // The windows drawn here (`Part::Windows`): windows 1 and 2, both
    // apps' windows drawn from their scenes; window 2 over window 1.

    const ICON: RectF = RectF { x: 611.5, y: 728.0, w: 48.0, h: 48.0 };
    /// Where window 2's pixels go at rest: under its title bar.
    const TWO_AT_REST: RectF = RectF { x: 400.0, y: 244.0, w: 700.0, h: 456.0 };
    const ONE: SurfaceId = SurfaceId(1);
    const TWO: SurfaceId = SurfaceId(2);

    fn two() -> Vec<RestWindow> {
        vec![rest(1, RectF::new(80.0, 120.0, 600.0, 400.0)), rest(2, RectF::new(400.0, 200.0, 700.0, 500.0))]
    }

    fn minimized() -> (u64, WinStart) {
        (1, WinStart::Minimized { id: WindowId(2), icon: ICON })
    }

    fn restored() -> (u64, WinStart) {
        (2, WinStart::Restored { id: WindowId(2), icon: ICON })
    }

    /// Windows 1 and 2 drawn here at `t0`; where window 1's pixels go.
    fn two_shown(t0: Instant) -> (Live, Arc<Mutex<Heard>>, RectF) {
        let mut f = frame(1, &[Part::Windows], vec![windows(two(), vec![], Desks::default())]);
        f.look = Some(Box::new(look(true)));
        let (live, _rx, heard) = session(f, &[(ONE, (600.0, 356.0)), (TWO, (TWO_AT_REST.w, TWO_AT_REST.h))], t0);
        assert_eq!(placed(&live, 2), Some((TWO_AT_REST, 1.0)), "the harness: window 2 at rest");
        let (one, alpha) = placed(&live, 1).expect("the harness: window 1 is placed");
        assert_eq!(alpha, 1.0, "the harness: window 1 seen");
        (live, heard, one)
    }

    fn minimize_two(live: &mut Live, at: Instant) {
        assert!(arrive(live, frame(2, &[Part::Windows], vec![windows(two()[..1].to_vec(), vec![minimized()], Desks::default())]), at));
    }

    /// Where `a` and `b` overlap.
    fn overlap(a: RectF, b: RectF) -> Option<RectF> {
        let (x, y) = (a.x.max(b.x), a.y.max(b.y));
        let (r, d) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
        (r > x && d > y).then(|| RectF::new(x, y, r - x, d - y))
    }

    /// Acceptance (3): a window shown again that waits for its pixels is
    /// placed unseen (alpha 0) over the others, so that the server sends
    /// them; it takes neither the press nor the wheel of the window seen
    /// under it.
    #[test]
    fn t37d_a_window_waiting_unseen_for_its_pixels_takes_no_input() {
        let t0 = Instant::now();
        let (mut live, heard, one) = two_shown(t0);
        minimize_two(&mut live, t0 + ms(16));
        let mut t = t0 + ms(16);
        while draw(&mut live, t) {
            t += ms(16);
            assert!(t < t0 + ms(5000), "the harness: the flight into the dock ends");
        }
        assert_eq!(placed(&live, 2), None, "the harness: window 2 is in the dock");
        let r = t + ms(16);
        assert!(arrive(&mut live, frame(3, &[Part::Windows], vec![windows(two(), vec![minimized(), restored()], Desks::default())]), r));
        draw(&mut live, r);
        let waits = placed(&live, 2);
        assert!(waits.is_some_and(|(_, alpha)| alpha == 0.0), "the harness: window 2 waits for its pixels, unseen: {waits:?}");
        let both = overlap(one, waits.unwrap().0).expect("the harness: window 2 lies over window 1");
        let at = centre(both);
        inputs(&heard);
        press(&mut live, at, r);
        let pos = ((at.0 - f64::from(one.x)) as f32, (at.1 - f64::from(one.y)) as f32);
        assert_eq!(inputs(&heard), [(ONE, apps::Input::Press { pos })], "the press is window 1's, the one seen there");
        wheel_at(&mut live, at, scroll(-6.0, ScrollSource::Finger, true), r);
        assert_eq!(ids(&heard), [ONE], "and so is the wheel");
    }

    /// Acceptance (3): a window flying into the Dock is a picture over the
    /// others, drawn, never pressed: what is under it takes the input.
    #[test]
    fn t37d_a_window_flying_into_the_dock_takes_no_input() {
        let t0 = Instant::now();
        let (mut live, heard, one) = two_shown(t0);
        let t1 = t0 + ms(16);
        minimize_two(&mut live, t1);
        draw(&mut live, t1);
        draw(&mut live, t1 + ms(16));
        let flying = placed(&live, 2);
        let (rect, _) = flying.expect("the harness: window 2 flies");
        assert_ne!(rect, TWO_AT_REST, "the harness: window 2 is on its way into the dock");
        let both = overlap(one, rect).expect("the harness: the flying picture lies over window 1");
        let at = centre(both);
        inputs(&heard);
        press(&mut live, at, t1 + ms(16));
        assert_eq!(ids(&heard), [ONE], "the press is window 1's, under the flying picture");
        wheel_at(&mut live, at, scroll(-6.0, ScrollSource::Finger, true), t1 + ms(16));
        assert_eq!(ids(&heard), [ONE], "and so is the wheel");
    }

    // ---- (4) the point in the window, its place scaled ----

    /// Acceptance (4): the scene places a window scaled (it grows in as it
    /// opens, morphs, flies, shows in «Обзор»): the point in it is in the
    /// window's own points, the place's scale taken out, for the press
    /// and the wheel.
    #[test]
    fn t37d_a_point_in_a_scaled_window_is_in_its_own_points() {
        let t0 = Instant::now();
        // A window of 640 × 480 points drawn at 3/4 its width and half its height.
        let scaled = RectF::new(360.0, 220.0, 480.0, 240.0);
        let (mut live, _rx, heard) = session(screen(1, vec![content(A)], vec![place(A, scaled, 1.0)]), &[(A, (AT.w, AT.h))], t0);
        press(&mut live, (420.0, 250.0), t0);
        assert_eq!(inputs(&heard), [(A, apps::Input::Press { pos: (80.0, 60.0) })], "60 points into a place 3/4 wide are 80 of the window's");
        wheel_at(&mut live, (840.0 - 48.0, 460.0 - 24.0), scroll(-6.0, ScrollSource::Finger, true), t0);
        let got = inputs(&heard);
        assert!(
            matches!(got[..], [(A, apps::Input::Wheel { pos: (x, y), .. })] if (x - 576.0).abs() < 1e-3 && (y - 432.0).abs() < 1e-3),
            "the wheel's point too: {got:?}"
        );
    }

    // ---- (5) the wheel's target for the whole gesture ----

    const LEFT: RectF = RectF { x: 0.0, y: 100.0, w: 600.0, h: 400.0 };
    const RIGHT: RectF = RectF { x: 640.0, y: 100.0, w: 600.0, h: 400.0 };

    /// What the hints heard of the wheel: the window, the source, the lift.
    fn wheels(heard: &Arc<Mutex<Heard>>) -> Vec<(SurfaceId, ScrollSource, bool)> {
        inputs(heard)
            .into_iter()
            .map(|(id, input)| match input {
                apps::Input::Wheel { source, stop, .. } => (id, source, stop),
                other => panic!("only the wheel here: {other:?}"),
            })
            .collect()
    }

    /// Acceptance (5): the fingers' scroll stays with the app window they
    /// began over until they lift, though the pointer crosses into
    /// another window or off them on the way (the client's copy of the
    /// list hears its gesture whole, its lift with it); the next gesture
    /// takes the window it begins over. The hints hear the source.
    #[test]
    fn t37d_the_fingers_scroll_the_window_they_began_over_until_they_lift() {
        let t0 = Instant::now();
        let places = vec![place(A, LEFT, 1.0), place(B, RIGHT, 1.0)];
        let (mut live, mut rx, heard) = session(screen(1, vec![content(A), content(B)], places), &[(A, (LEFT.w, LEFT.h)), (B, (RIGHT.w, RIGHT.h))], t0);
        let finger = |stop| scroll(-6.0, ScrollSource::Finger, stop);
        let over_a = centre(LEFT);
        let over_b = centre(RIGHT);
        let between = (620.0, 300.0);
        for (at, stop) in [(over_a, false), (over_a, false), (over_b, false), (over_b, false), (between, false), (over_b, true)] {
            wheel_at(&mut live, at, finger(stop), t0);
        }
        let fin = ScrollSource::Finger;
        assert_eq!(
            wheels(&heard),
            [(A, fin, false), (A, fin, false), (A, fin, false), (A, fin, false), (A, fin, false), (A, fin, true)],
            "the gesture begun over A is A's to its lift"
        );
        wheel_at(&mut live, over_b, finger(false), t0);
        assert_eq!(wheels(&heard), [(B, fin, false)], "the next gesture is B's, where it begins");
        assert_eq!(scrolls(&told(&mut rx)), 7, "every scroll went to the server, as the hints said");
    }

    /// Acceptance (5): fingers that began over the server's window (it
    /// comes by its pixels) stay with the server when the pointer crosses
    /// into an app window: none of that gesture goes into the window's
    /// hints. After they lift, a gesture over the app window is its own.
    #[test]
    fn t37d_fingers_that_began_over_the_servers_window_stay_with_it() {
        let t0 = Instant::now();
        let places = vec![place(P, LEFT, 1.0), place(A, RIGHT, 1.0)];
        let (mut live, mut rx, heard) = session(screen(1, vec![content(P), content(A)], places), &[(A, (RIGHT.w, RIGHT.h))], t0);
        let finger = |stop| scroll(-6.0, ScrollSource::Finger, stop);
        for (at, stop) in [(centre(LEFT), false), (centre(RIGHT), false), (centre(RIGHT), true)] {
            wheel_at(&mut live, at, finger(stop), t0);
        }
        assert_eq!(wheels(&heard), [], "the gesture begun over the server's window is the server's to its lift");
        wheel_at(&mut live, centre(RIGHT), finger(false), t0);
        assert_eq!(wheels(&heard), [(A, ScrollSource::Finger, false)], "the next one, begun over A, is A's");
        assert_eq!(scrolls(&told(&mut rx)), 4, "every scroll went to the server");
    }

    /// Guard, acceptance (5): a mouse's wheel has no fingers to lift: each
    /// notch goes where the pointer is, none holds the next one.
    #[test]
    fn t37d_each_notch_of_a_mouse_wheel_goes_where_the_pointer_is() {
        let t0 = Instant::now();
        let places = vec![place(A, LEFT, 1.0), place(B, RIGHT, 1.0)];
        let (mut live, _rx, heard) = session(screen(1, vec![content(A), content(B)], places), &[(A, (LEFT.w, LEFT.h)), (B, (RIGHT.w, RIGHT.h))], t0);
        let notch = scroll(40.0, ScrollSource::Wheel, false);
        for at in [centre(LEFT), centre(RIGHT), centre(LEFT)] {
            wheel_at(&mut live, at, notch.clone(), t0);
        }
        let w = ScrollSource::Wheel;
        assert_eq!(wheels(&heard), [(A, w, false), (B, w, false), (A, w, false)], "each notch is the window's under the pointer");
    }

    // ---- T45b: the mouse's button let go reaches the hints ----

    fn down(live: &mut Live, (x, y): (f64, f64), now: Instant) {
        live.button(Input::Button { button: button::LEFT, pressed: true, x, y, time: 1 }, &mut Mono, now);
    }

    fn up(live: &mut Live, (x, y): (f64, f64), now: Instant) {
        live.button(Input::Button { button: button::LEFT, pressed: false, x, y, time: 2 }, &mut Mono, now);
    }

    fn releases(heard: &Arc<Mutex<Heard>>) -> Vec<SurfaceId> {
        std::mem::take(&mut heard.lock().unwrap().releases)
    }

    fn buttons(told: &[Input]) -> Vec<bool> {
        told.iter().filter_map(|i| if let Input::Button { pressed, .. } = i { Some(*pressed) } else { None }).collect()
    }

    /// T45b: the mouse's button let go after a press over an app window
    /// reaches that window's hints (`apps::Input::Release`), once, after
    /// the press: a glass button pressed there springs back. Both the
    /// press and the release still go to the server, as before.
    #[test]
    fn t45b_the_release_reaches_the_window_pressed() {
        let t0 = Instant::now();
        let (mut live, mut rx, heard) = session(screen(1, vec![content(A)], vec![place(A, AT, 1.0)]), &[(A, (AT.w, AT.h))], t0);
        down(&mut live, (700.0, 500.0), t0);
        assert_eq!(inputs(&heard), [(A, apps::Input::Press { pos: (500.0, 400.0) })], "the press is A's");
        assert_eq!(releases(&heard), [], "held: nothing let go yet");
        up(&mut live, (700.0, 500.0), t0 + ms(120));
        assert_eq!(releases(&heard), [A], "let go: A's hints hear it");
        assert_eq!(inputs(&heard), [], "and nothing else");
        assert_eq!(buttons(&told(&mut rx)), [true, false], "the press and the release went to the server");
        up(&mut live, (700.0, 500.0), t0 + ms(140));
        assert_eq!(releases(&heard), [], "a second release with nothing pressed reaches no hints");
    }

    /// T45b: the release goes to the window the press was over, wherever
    /// the pointer is let go (dragged off it onto another window, off
    /// every window); the window it is let go over hears nothing.
    #[test]
    fn t45b_the_release_goes_to_the_window_pressed_wherever_it_is_let_go() {
        let t0 = Instant::now();
        let places = vec![place(A, LEFT, 1.0), place(B, RIGHT, 1.0)];
        let (mut live, mut rx, heard) = session(screen(1, vec![content(A), content(B)], places), &[(A, (LEFT.w, LEFT.h)), (B, (RIGHT.w, RIGHT.h))], t0);
        for off in [centre(RIGHT), (1270.0, 790.0)] {
            down(&mut live, centre(LEFT), t0);
            assert_eq!(ids(&heard), [A], "the harness: the press is A's");
            point(&mut live, off, t0 + ms(40));
            up(&mut live, off, t0 + ms(80));
            assert_eq!(releases(&heard), [A], "let go at {off:?}: A's, the window pressed");
            assert_eq!(inputs(&heard), [], "the window under the pointer hears nothing of it");
        }
        assert_eq!(buttons(&told(&mut rx)), [true, false, true, false], "all went to the server");
    }

    /// T45b: a press no app window's hints took (over a popover the server
    /// draws over the window, over the server's window by its pixels) is
    /// let go without the hints, though let go over an app window.
    #[test]
    fn t45b_a_release_of_a_press_not_on_a_window_reaches_no_hints() {
        let t0 = Instant::now();
        let popover = RectF::new(300.0, 150.0, 200.0, 120.0);
        let list = vec![content(P), content(A), plate("popover", popover)];
        let places = vec![place(P, RectF::new(900.0, 600.0, 300.0, 150.0), 1.0), place(A, AT, 1.0)];
        let (mut live, mut rx, heard) = session(screen(1, list, places), &[(A, (AT.w, AT.h))], t0);
        for at in [centre(popover), (1000.0, 700.0)] {
            down(&mut live, at, t0);
            up(&mut live, (700.0, 500.0), t0 + ms(80));
            assert_eq!(inputs(&heard), [], "the press at {at:?} is not an app window's");
            assert_eq!(releases(&heard), [], "nor the release over A after it");
        }
        assert_eq!(buttons(&told(&mut rx)), [true, false, true, false], "all went to the server");
    }
}

#[cfg(test)]
mod t65d;

#[cfg(test)]
mod late_ssh;

#[cfg(test)]
mod t37e;

#[cfg(test)]
mod motion_code;

#[cfg(test)]
mod t50;

#[cfg(test)]
mod t64a;

#[cfg(test)]
mod rest;

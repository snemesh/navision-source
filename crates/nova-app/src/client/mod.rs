// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Wayland side of an app: connection, window, scale, input,
//! activation, and the event loop that draws only when something changed
//! and the compositor is ready for a frame. Drawing, scale, the window's
//! life, launches, the look, the seat, the clipboard, drops and text input
//! live in submodules, and so do the window for assistive clients, drags out of the window and the title
//! strip an app may take from the compositor's frame. When the compositor
//! restarts, the window comes back on the new one ([`reconnect`]). While
//! NovaOS is shown remotely the window goes to the viewer as a scene
//! ([`scene`]), and rasters only when the server needs its pixels.

mod access;
mod clipboard;
mod connect;
mod dnd;
mod drag;
mod frame;
mod launch;
mod layer;
mod link;
mod look_watch;
mod parent;
mod probe;
mod receive;
mod reconnect;
mod repeat;
mod scale;
mod scene;
mod seat;
mod startup;
mod strip;
mod text_input;
mod zoom;
mod window;

use crate::{
    gl::Gl,
    input::{Clicks, Mods},
    instance::{self, Claim, Forward, Primary},
    look::{self, Looks},
    transfer::offer::Offer,
    App, Config, Cx, Event, Request, Waker,
};
use smithay_client_toolkit::{
    activation::ActivationState,
    compositor::CompositorState,
    data_device_manager::{data_device::DataDevice, data_source::CopyPasteSource, DataDeviceManagerState},
    delegate_activation, delegate_compositor, delegate_data_device, delegate_keyboard, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window,
    output::OutputState,
    reexports::{
        calloop::{
            self,
            channel::{self as calloop_channel, Sender},
            generic::Generic,
            EventLoop, Interest, LoopHandle, LoopSignal, PostAction, RegistrationToken,
        },
        calloop_wayland_source::WaylandSource,
        client::{
            globals::{registry_queue_init, GlobalList},
            protocol::{
                wl_keyboard::WlKeyboard,
                wl_seat::WlSeat,
                wl_surface::WlSurface,
            },
            Connection, Dispatch, Proxy, QueueHandle,
        },
        protocols::wp::{
            fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1,
            text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
            viewporter::client::wp_viewport::WpViewport,
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{pointer::ThemedPointer, SeatState},
    shell::{
        xdg::window::Window,
        WaylandSurface,
    },
    shm::{
        slot::{Buffer, SlotPool},
        Shm, ShmHandler,
    },
};
use nova_frame_protocol::scene::client::{
    nova_remote_scene_manager_v1::NovaRemoteSceneManagerV1,
    nova_remote_scene_v1::{self, NovaRemoteSceneV1},
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use launch::LaunchData;
use receive::Received;
use text_input::TextInput;

struct Client {
    /// EGL being made ready for the first frame ([`crate::gl_start`]):
    /// first, so that its thread is joined before the connection goes.
    egl: Option<crate::gl_start::EglStart>,
    app: Box<dyn App>,
    config: Config,
    /// A surface of the desktop in place of a window ([`crate::run_layer`]).
    on_layer: Option<crate::Layer>,
    conn: Connection,
    qh: QueueHandle<Client>,
    handle: LoopHandle<'static, Client>,
    signal: LoopSignal,
    /// The loop's source for the connection, while there is one.
    wayland: Option<RegistrationToken>,
    /// Up, or lost and waiting for the desktop to come back.
    link: link::Link,
    /// What that wait holds, only while it lasts.
    waiting: Option<reconnect::Waiting>,
    registry: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor: CompositorState,
    shm: Shm,
    activation: Option<ActivationState>,
    data_manager: Option<DataDeviceManagerState>,
    text_manager: Option<ZwpTextInputManagerV3>,

    // The window. `gl` goes before `window`: EGL draws into its surface.
    gl: Option<Gl>,
    viewport: Option<WpViewport>,
    fraction: Option<WpFractionalScaleV1>,
    window: Option<Window>,
    /// Or the desktop's layer surface it is instead ([`crate::Layer`]),
    /// and where it last said it takes the pointer.
    layer: Option<smithay_client_toolkit::shell::wlr_layer::LayerSurface>,
    input: Option<Vec<(i32, i32, i32, i32)>>,
    /// It is on the top layer now ([`crate::App::raised`]).
    raised: bool,
    /// The other app's window this one is a dialog of.
    imported: Option<smithay_client_toolkit::reexports::protocols::xdg::foreign::zv2::client::zxdg_imported_v2::ZxdgImportedV2>,
    /// The title strip of the compositor's frame, asked for ([`Config::strip`]).
    frame: Option<nova_frame_protocol::client::nova_frame_v1::NovaFrameV1>,
    /// ... and granted: where the compositor's controls are.
    strip: Option<crate::Strip>,
    /// The window as a scene for the remote viewer: what each frame does.
    scene: scene::Scene,
    /// Its object, when the compositor has nova-remote-scene-v1 (only the
    /// remote backend does), the loop's watches of its socket (for reading,
    /// and for writing while a frame's rest waits), and the 1×1 buffer of a
    /// resize ([`scene::Pixels::OnePixel`]).
    scene_object: Option<NovaRemoteSceneV1>,
    scene_watch: Option<RegistrationToken>,
    scene_tail: Option<RegistrationToken>,
    one_pixel: Option<(SlotPool, Buffer)>,
    /// The compositor shows the window maximized, or fullscreen.
    maximized: bool,
    fullscreen: bool,
    /// Body size, logical px.
    size: (u32, u32),
    /// The size the window had before the desktop went away, asked for
    /// again when it comes back.
    again: Option<(u32, u32)>,
    /// Scale from wp-fractional-scale, when the compositor has it.
    fractional_scale: Option<f64>,
    /// Integer scale (preferred buffer scale or the outputs').
    int_scale: i32,
    /// How much larger than the app lays it out the window shows it
    /// ([`crate::zoom`]): 1 unless the app [`crate::App::zooms`].
    zoom: f64,
    /// The zoom chosen and how it follows the settings file
    /// (`client/zoom.rs`); [`Client::zoom`] is the one shown.
    zooming: zoom::Zooming,
    /// The size and scale the surface was last set up for.
    shown: Option<((u32, u32), f64)>,
    configured: bool,
    dirty: bool,
    /// A frame callback was asked for and has not come yet.
    frame_pending: bool,
    title: String,
    /// The launch's activation token, used once the window is up.
    startup_token: Option<String>,

    // Input.
    seat: Option<WlSeat>,
    pointer: Option<ThemedPointer>,
    keyboard: Option<WlKeyboard>,
    repeat: repeat::KeyRepeat,
    focused: bool,
    pointer_pos: (f32, f32),
    pointer_icon: Option<crate::CursorIcon>,
    /// Fingers scroll on the touchpad: the last axis event's time, until
    /// their stop.
    fingers: Option<u32>,
    clicks: Clicks,
    mods: Mods,
    /// Serial of the latest press (key or button): it proves what the user
    /// did when asking for activation tokens or the clipboard.
    serial: u32,
    /// Serial of the latest press of a pointer button: a drag starts from it.
    button_serial: u32,
    data_device: Option<DataDevice>,
    /// What the app copied last, while it is still the clipboard.
    clipboard: Option<(CopyPasteSource, Offer)>,
    /// Reader threads (pastes, drops) send what they read here.
    received: Sender<Received>,
    /// The drag over the window the app takes, and the mime it would get.
    drag: Option<(crate::PasteKind, String)>,
    /// The drag out of the window under way.
    outgoing: Option<drag::Outgoing>,
    text_input: Option<TextInput>,

    /// Where the window's controls go for assistive clients.
    access: Box<dyn crate::access::Publisher>,
    /// The tree last published, while one listens.
    access_tree: Option<crate::access::Tree>,
    /// What each frame laid out, for layout checks (`NOVA_LAYOUT_PROBE`).
    probe: probe::Probe,

    // Look.
    looks: Looks,
    settings: PathBuf,

    deadline: Option<(Instant, RegistrationToken)>,
    woken: bool,
    instance: Option<Primary>,
    /// The ping that brings launches the instance answered to the window.
    launches: Option<RegistrationToken>,
    /// The app asked to close the window ([`Cx::close`]).
    wants_close: bool,
    /// The window was closed while the app was busy: exit when it is done.
    closing: bool,
    exit: bool,
    /// When each step of the start ended, logged with the first frame.
    start: startup::Timeline,
    first_frame: bool,
}

pub fn run(config: Config, layer: Option<crate::Layer>, args: Vec<String>, make: impl FnOnce(Waker, &[String]) -> Box<dyn App>) -> i32 {
    let started = Instant::now();
    // The launch's token is for this window, not for what it starts later.
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok().filter(|t| !t.is_empty());
    std::env::remove_var("XDG_ACTIVATION_TOKEN");
    std::env::remove_var("DESKTOP_STARTUP_ID");
    let display = std::env::var("WAYLAND_DISPLAY").ok();
    // Where a restarted compositor listens again (read before the
    // connection takes `WAYLAND_SOCKET` out of the environment).
    let socket = link::socket_path(
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
        std::env::var_os("WAYLAND_SOCKET").is_some(),
    );

    let mut instance = None;
    if config.single_instance {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let base = instance::base_path(&runtime, config.app_id, display.as_deref());
        match instance::claim(&base, &Forward { args: args.clone(), token: token.clone() }) {
            Claim::Forwarded => {
                tracing::info!("handed over to the running window");
                return 0;
            }
            Claim::Primary(p) => instance = Some(p),
            Claim::Alone => {}
        }
    }

    let mut timeline = startup::Timeline::new(started);
    timeline.mark(startup::Step::Instance);
    let conn = match Connection::connect_to_env() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("{}: no Wayland desktop to show the window on: {err}", config.app_id);
            return 1;
        }
    };
    timeline.mark(startup::Step::Connected);
    let start = Start { config, layer, args, token, instance, timeline, socket };
    match setup(conn, start, make) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

/// What `run` found out before connecting.
struct Start {
    config: Config,
    layer: Option<crate::Layer>,
    args: Vec<String>,
    token: Option<String>,
    instance: Option<Primary>,
    timeline: startup::Timeline,
    socket: Option<PathBuf>,
}

fn setup(conn: Connection, start: Start, make: impl FnOnce(Waker, &[String]) -> Box<dyn App>) -> Result<(), String> {
    let Start { config, layer, args, token, instance, mut timeline, socket } = start;
    // The fonts load and the GPU driver loads beside everything up to the
    // first configure. The fonts' thread first: a thread made while the
    // driver is being loaded waits for the loader.
    let theme = look::load_theme();
    nova_render::preload_fonts(&[&theme.fonts.ui, &theme.fonts.mono]);
    let egl = crate::gl_start::EglStart::begin(&conn);
    let (globals, queue) = registry_queue_init::<Client>(&conn).map_err(|e| format!("Wayland registry: {e}"))?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'static, Client> = EventLoop::try_new().map_err(|e| format!("event loop: {e}"))?;
    let handle = event_loop.handle();
    let wayland = WaylandSource::new(conn.clone(), queue).insert(handle.clone()).map_err(|e| format!("Wayland source: {e}"))?;
    let connect::Globals { registry, seat_state, output_state, compositor, shm, xdg_shell, activation, data_manager, text_manager } = connect::bind(&globals, &qh)?;
    timeline.mark(startup::Step::Globals);

    // Background work wakes the loop through a ping.
    let (ping, ping_source) = calloop::ping::make_ping().map_err(|e| format!("wake-up source: {e}"))?;
    handle
        .insert_source(ping_source, |_, _, c: &mut Client| c.woken = true)
        .map_err(|e| format!("wake-up source: {}", e.error))?;
    let waker: Waker = Arc::new(move || ping.ping());
    // What reader threads read for a paste or a drop.
    let (received, received_source) = calloop_channel::channel::<Received>();
    handle
        .insert_source(received_source, |event, _, c: &mut Client| {
            if let calloop_channel::Event::Msg(r) = event {
                c.deliver(r);
            }
        })
        .map_err(|e| format!("clipboard source: {}", e.error))?;

    let settings = look::settings_path();
    let looks = Looks::new(theme, &std::fs::read_to_string(&settings).unwrap_or_default(), look::local_hour().0);
    timeline.mark(startup::Step::Look);

    let app = make(waker, &args);
    let title = app.title();
    let scene = scene::Scene::new(config.app_id, env!("CARGO_PKG_VERSION"));
    timeline.mark(startup::Step::App);

    let mut client = Client {
        egl: Some(egl),
        app,
        config,
        on_layer: layer,
        conn: conn.clone(),
        qh: qh.clone(),
        handle: handle.clone(),
        signal: event_loop.get_signal(),
        wayland: Some(wayland),
        link: link::Link::new(socket),
        waiting: None,
        registry,
        seat_state,
        output_state,
        compositor,
        shm,
        activation,
        data_manager,
        text_manager,
        gl: None,
        viewport: None,
        fraction: None,
        window: None,
        layer: None,
        input: None,
        raised: false,
        imported: None,
        frame: None,
        strip: None,
        scene,
        scene_object: None,
        scene_watch: None,
        scene_tail: None,
        one_pixel: None,
        maximized: false,
        fullscreen: false,
        size: (0, 0),
        again: None,
        fractional_scale: None,
        int_scale: 1,
        zoom: 1.0,
        zooming: zoom::Zooming::default(),
        shown: None,
        configured: false,
        dirty: true,
        frame_pending: false,
        title,
        startup_token: token,
        seat: None,
        pointer: None,
        keyboard: None,
        repeat: Default::default(),
        focused: false,
        pointer_pos: (0.0, 0.0),
        pointer_icon: None,
        fingers: None,
        clicks: Clicks::default(),
        mods: Mods::default(),
        serial: 0,
        button_serial: 0,
        data_device: None,
        clipboard: None,
        received,
        drag: None,
        outgoing: None,
        text_input: None,
        access: Box::new(crate::access::Silent),
        access_tree: None,
        probe: probe::Probe::from_env(),
        looks,
        settings,
        deadline: None,
        woken: false,
        instance,
        launches: None,
        closing: false,
        exit: false,
        wants_close: false,
        start: timeline,
        first_frame: true,
    };
    client.load_zoom();
    client.open_window(&globals, &xdg_shell);
    client.take_scene(&globals);
    client.start.mark(startup::Step::Window);
    client.watch_look();
    client.listen_for_launches();
    client.start_access();
    // Outputs and seats arrive with the first roundtrip.
    event_loop.dispatch(Some(std::time::Duration::ZERO), &mut client).map_err(|e| format!("event loop: {e}"))?;
    client.int_scale = client.output_scale();
    // The loop stops on an error when the connection breaks (a restart, a
    // crash): the window waits for the desktop to come back, or the work
    // in progress (a copy) finishes and the app exits (`reconnect`).
    while let Err(err) = event_loop.run(None, &mut client, |c| c.after_dispatch()) {
        client.disconnected(err);
        if client.exit {
            return Ok(());
        }
    }
    // EGL before the surface it draws into.
    client.gl = None;
    // The window before its title strip (see `Client::close`).
    client.window = None;
    client.layer = None;
    if let Some(f) = client.frame.take() {
        f.destroy();
    }
    if let Some(i) = client.imported.take() {
        i.destroy();
    }
    if let Some(s) = client.scene_object.take() {
        s.destroy();
    }
    let _ = client.conn.flush();
    Ok(())
}

/// A global this app can do without.
fn bind<I>(globals: &GlobalList, qh: &QueueHandle<Client>) -> Option<I>
where
    I: Proxy + 'static,
    Client: Dispatch<I, ()>,
{
    globals.bind::<I, Client, ()>(qh, 1..=1, ()).ok()
}

impl Client {
    fn surface(&self) -> Option<&WlSurface> {
        self.window.as_ref().map(|w| w.wl_surface()).or_else(|| self.layer.as_ref().map(|l| l.wl_surface()))
    }

    /// Run `f` on the app, then do what it asked for.
    fn call(&mut self, f: impl FnOnce(&mut dyn App, &mut Cx)) {
        let mut cx = Cx::default();
        f(self.app.as_mut(), &mut cx);
        if cx.redraw {
            self.dirty = true;
        }
        for request in cx.requests {
            match request {
                Request::Launch(argv) => self.launch(argv),
                Request::Copy(text) => self.copy(Offer::text(text)),
                Request::CopyFiles { paths, cut } => self.copy(Offer::files(&paths, cut)),
                Request::Paste => self.paste(false),
                Request::PasteAny => self.paste(true),
                Request::Drag(drag) => self.start_drag(drag),
                Request::Maximize => {
                    if let Some(w) = &self.window {
                        w.set_maximized();
                    }
                }
                // Closed after the dispatch, not in the middle of the app's call.
                Request::Close => self.wants_close = true,
            }
        }
    }

    fn event(&mut self, event: Event) {
        self.call(|app, cx| app.event(cx, event));
    }

    /// Housekeeping after every dispatch, then the frame if one is due.
    fn after_dispatch(&mut self) {
        if std::mem::take(&mut self.woken) {
            self.call(|app, cx| app.wake(cx));
        }
        if std::mem::take(&mut self.wants_close) {
            self.close();
        }
        if self.closing && !self.app.busy() {
            self.exit = true;
        }
        if self.exit {
            self.signal.stop();
            return;
        }
        if self.closing {
            return;
        }
        let title = self.app.title();
        if title != self.title {
            if let Some(w) = &self.window {
                w.set_title(title.clone());
            }
            self.title = title;
        }
        if self.dirty && self.configured && !self.frame_pending {
            self.draw();
        }
        // After drawing: a field that just got focus knows where it is.
        let field = self.app.text_field().map(|r| self.to_window(r));
        let purpose = self.app.text_purpose();
        if let Some(t) = &mut self.text_input {
            t.sync(field, purpose);
        }
        if self.exit {
            self.signal.stop();
        }
        self.arm_deadline();
        self.follow_scene();
        let _ = self.conn.flush();
    }

    /// Ask for the scene of the surface the app draws on (its window's or
    /// its layer's), when the compositor shows NovaOS remotely: pixels
    /// until it wants one.
    fn take_scene(&mut self, globals: &GlobalList) {
        let Some(surface) = self.surface().cloned() else { return };
        let Some(manager) = bind::<NovaRemoteSceneManagerV1>(globals, &self.qh) else { return };
        self.scene_object = Some(manager.get_scene(&surface, &self.qh, ()));
        manager.destroy();
    }

    /// The compositor wants the window as a scene on `fd`: the loop reads
    /// what the daemon says there.
    fn scene_wanted(&mut self, fd: std::os::fd::OwnedFd) {
        self.stop_scene_watch();
        self.scene.wanted(fd);
        let Some(socket) = self.scene.socket() else { return };
        // The loop's own descriptor of the socket: it goes with the watch.
        let fd = match socket.try_clone_to_owned() {
            Ok(fd) => fd,
            Err(err) => {
                tracing::warn!(%err, "cannot watch the scene socket; the window goes as pixels");
                return self.scene.unwanted();
            }
        };
        let source = Generic::new(fd, Interest::READ, calloop::Mode::Level);
        match self.handle.insert_source(source, |_, _, c: &mut Client| {
            if c.scene.heard() {
                c.dirty = true;
            }
            Ok(PostAction::Continue)
        }) {
            Ok(token) => self.scene_watch = Some(token),
            Err(err) => {
                tracing::warn!(error = %err.error, "cannot watch the scene socket; the window goes as pixels");
                self.scene.unwanted();
            }
        }
    }

    /// After a dispatch. The scene's socket closed (`unwanted`, `Gone`, a
    /// broken write): the watches' descriptors go too, or the daemon would
    /// not see it close. A frame's rest waits for the socket: watch it for
    /// writing, and only while it waits — a socket that takes more, watched
    /// by level, would spin the loop.
    fn follow_scene(&mut self) {
        if self.scene.socket().is_none() {
            return self.stop_scene_watch();
        }
        let pending = self.scene.pending();
        if pending && self.scene_tail.is_none() {
            self.watch_scene_tail();
        } else if !pending {
            if let Some(token) = self.scene_tail.take() {
                self.handle.remove(token);
            }
        }
    }

    /// Write a frame's rest when the socket takes it. Without the watch the
    /// rest goes with the next frame or read, as it can.
    fn watch_scene_tail(&mut self) {
        let Some(socket) = self.scene.socket() else { return };
        let fd = match socket.try_clone_to_owned() {
            Ok(fd) => fd,
            Err(err) => return tracing::warn!(%err, "cannot watch the scene socket for writing; a frame's rest waits for the next write"),
        };
        let source = Generic::new(fd, Interest::WRITE, calloop::Mode::Level);
        match self.handle.insert_source(source, |_, _, c: &mut Client| {
            if c.scene.wrote() {
                c.dirty = true;
            }
            Ok(PostAction::Continue)
        }) {
            Ok(token) => self.scene_tail = Some(token),
            Err(err) => tracing::warn!(error = %err.error, "cannot watch the scene socket for writing; a frame's rest waits for the next write"),
        }
    }

    /// Stop watching the scene's socket, for reading and for writing.
    fn stop_scene_watch(&mut self) {
        for token in [self.scene_watch.take(), self.scene_tail.take()].into_iter().flatten() {
            self.handle.remove(token);
        }
    }
}

impl ShmHandler for Client {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Client {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Client);
delegate_output!(Client);
delegate_shm!(Client);
delegate_seat!(Client);
delegate_keyboard!(Client);
delegate_pointer!(Client);
delegate_xdg_shell!(Client);
delegate_xdg_window!(Client);
delegate_activation!(Client, LaunchData);
delegate_data_device!(Client);
delegate_registry!(Client);

impl Dispatch<NovaRemoteSceneManagerV1, ()> for Client {
    fn event(_: &mut Self, _: &NovaRemoteSceneManagerV1, _: <NovaRemoteSceneManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<NovaRemoteSceneV1, ()> for Client {
    fn event(client: &mut Self, _: &NovaRemoteSceneV1, event: nova_remote_scene_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            nova_remote_scene_v1::Event::Wanted { fd } => client.scene_wanted(fd),
            nova_remote_scene_v1::Event::Unwanted => {
                client.scene.unwanted();
                client.stop_scene_watch();
            }
            _ => return,
        }
        // Whole to the new socket, or pixels at once.
        client.dirty = true;
    }
}

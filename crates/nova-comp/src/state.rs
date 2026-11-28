// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Compositor state: the handles to the display and the event loop, and
//! the parts that own everything else — Wayland protocol state, window
//! management, the shell's chrome, input, the frame clock, what Settings
//! knows about the agent CLIs — each with its own job. What coordinates several parts is an
//! `impl NovaState` here or next to the feature it belongs to.

use crate::{
    agent::assistant::Assistants, screen::capture::Capture, frame::clock::FrameClock, handlers::Protocols, input::InputState, ipc::Ipc,
    programs::launch::Commands, windows::layers::Layers, lock::ScreenLock, session::power::Session, settings::Settings, chrome::shell::Shell, voice::Voice,
    windows::wm::WindowManager, Options,
};
use nova_theme::Theme;
use smithay::{
    input::{keyboard::XkbConfig, Seat, SeatState},
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction},
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            Display, DisplayHandle,
        },
    },
    wayland::{compositor::CompositorClientState, socket::ListeningSocketSource},
};
use std::{ffi::OsString, time::Instant};

pub struct NovaState {
    // Handles every part reaches the outside world through.
    pub dh: DisplayHandle,
    pub loop_handle: LoopHandle<'static, NovaState>,
    pub loop_signal: LoopSignal,
    pub socket_name: OsString,
    /// The zero of the input clock: CLOCK_MONOTONIC's, the clock libinput
    /// and the kernel stamp events with. Every time a client hears — of an
    /// input event, synthetic or real, and of a frame callback — is
    /// `start.elapsed()` or a stamp of that clock, so all of them share one
    /// base, as in Mutter, KWin and wlroots (`docs/FRAME-PACING.md`, «Ввод»).
    /// Its seconds are large (the machine's uptime): animations that need
    /// `f32` seconds count from [`FrameClock::started`].
    pub start: Instant,
    pub seat: Seat<NovaState>,

    /// Wayland protocol state: compositor, xdg-shell, seat, data device,
    /// dmabuf, text-input, popups, activation, idle… (see `handlers`).
    pub protocols: Protocols,
    /// The outputs, their desktops and the client windows on them.
    pub wm: WindowManager,
    /// Other programs' panels, docks and wallpapers (wlr-layer-shell).
    pub layers: Layers,
    /// The locked session (ext-session-lock): what it hides, who holds it.
    pub lock: ScreenLock,
    /// Theme, open panels, layout badge, clock, wallpaper animation and the
    /// last scene drawn.
    pub shell: Shell,
    /// Pointer position, cursor, held keys, key capture, last input.
    pub input: InputState,
    /// Whether a frame is due, the monitors' pace, the wake-up timer and
    /// the frame statistics.
    pub frame: FrameClock,
    /// Screenshots and screen sharing waiting for a frame or for the GPU.
    pub capture: Capture,
    /// The screenshot picker, its captures and their thumbnail (⇧⊞3/4/5).
    pub shot: crate::screen::shot::Shots,
    /// What Settings knows about the agent CLIs behind Помощник.
    pub assistants: Assistants,
    pub servers: crate::agent::servers::Servers,
    /// The active output backend: draws due frames, finishes captures,
    /// plugs virtual monitors, tells and changes the monitors. Set by the
    /// backend at start (winit's only paces its frames and finishes captures).
    pub backend: Option<std::rc::Rc<dyn crate::backend::Backend>>,
    /// Changing the monitors: a mode on trial, the one Settings shows.
    pub displays: crate::outputs::control::Displays,

    pub settings: Settings,
    pub voice: Voice,
    /// Wi‑Fi, Bluetooth, sound, brightness and batteries from `nova-sysd`.
    pub system: crate::system::System,
    /// The night mode's warm layer and the software brightness.
    pub night: crate::chrome::night::Night,
    /// The light round the Помощник's window while an agent works.
    pub spark: nova_shell_live::spark::SparkMotion,
    /// Dialogs coming in and the scrims over their parents.
    pub dialogs: crate::windows::dialogs::Dialogs,
    /// Menus and popovers coming in and going ([`crate::chrome::menus`]).
    pub menus: crate::chrome::menus::Menus,
    /// Windows coming in, closed ones fading out, focus lighting frames.
    pub window_motion: crate::windows::motion::WindowMotion,
    /// Desktops sliding sideways, and fingers on the touchpad carrying them.
    pub desk_slide: crate::windows::desk_slide::Slides,
    /// Interface sounds (`chrome::sounds`): no thread until the first.
    pub sounds: crate::chrome::sounds::Sounds,
    /// NovaOS's password dialog (a Wi‑Fi network's), the one shown first.
    pub passwords: crate::chrome::password::Passwords,
    /// A new theme opening over the old one.
    pub reveal: crate::chrome::reveal::Reveal,
    /// The control socket (`nova-ctl`, agents).
    pub ipc: Ipc,
    /// What sandboxed agents reach: their Wayland and control sockets.
    pub agent_folder: crate::agent::folder::AgentFolder,
    /// The polkit agent this compositor started: the agent's hands keep
    /// off its password window (`crate::session::polkit_agent`).
    pub polkit_agent: Option<u32>,
    /// The user's yes or no to an agent's request, on screen (`crate::agent::ask`).
    pub(crate) agent_ask: crate::agent::ask::Asking,
    /// What "terminal", "claude" and "browser" start.
    pub launch: Commands,
    /// Where the windows are, for those that come back after a restart.
    pub layout: crate::session::layout_snapshot::Snapshot,
    /// Programs a restart starts again (`reopen`).
    pub reopen: crate::session::reopen::Reopen,
    /// The desktops with Claude open, reopened at start (`Options::reopen_claude`).
    pub claude_desks: crate::session::claude_desks::ClaudeDesks,
    /// Other apps' look, kept like NovaOS's (`Options::app_look`).
    pub app_look: crate::programs::look::AppLook,
    /// The TTY seat session and how NovaOS ends (restart or not).
    pub session: Session,
    /// Игровой режим: Steam on a console of its own, on or off.
    pub game: crate::session::game::Game,
    /// X11 apps: the X display, Xwayland while one runs, its window manager.
    pub xwayland: crate::xwayland::Xwayland,
    /// The agent's hands: its gesture, the halo, settle requests.
    pub agent: crate::agent::hands::AgentInput,
    /// Recordings of the screen for the control socket (test sessions' videos).
    pub record: crate::screen::record::Recordings,
    /// The screen recording the user started (⇧⊞5).
    pub screencast: crate::screen::screencast::Screencast,
    /// «Стол агента» this compositor started (`crate::agent::desk`).
    pub agent_desk: crate::agent::desk::AgentDesk,
    /// The layout switcher (`crate::keyboard::autolayout`).
    pub autolayout: crate::keyboard::autolayout::AutoLayout,
    /// Programs without a window in the top bar, from `nova-trayd`.
    pub tray: crate::top_bar::tray::Tray,
    pub pins: crate::top_bar::pins::Pins,
    /// The music playing, in the top bar (`nova-mediad`).
    pub media: crate::top_bar::media::Media,
    /// Terminals asked for as tabs whose window has not come yet.
    pub tab_asks: crate::windows::tabs::TabAsks,
    /// New tabs coming in: their drops and their screens opening.
    pub tab_drops: crate::windows::tabs::drop::TabDrops,
}

/// Clients repeat a held key after this long (ms) and this many times a
/// second, until Settings → Клавиатура say otherwise
/// ([`crate::keyboard::access::prefs::KeyPrefs`], applied as the state is made).
pub const REPEAT_DELAY_MS: i32 = nova_settings::KeySlider::RepeatDelay.default_value() as i32;

impl NovaState {
    pub fn new(
        event_loop: &mut EventLoop<'static, NovaState>,
        display: Display<NovaState>,
        theme: Theme,
        opts: &Options,
    ) -> anyhow::Result<Self> {
        let dh = display.handle();
        let mut settings = Settings::load();
        if opts.agent_desk {
            crate::agent::desk::nested::still_wallpaper(&mut settings);
        }
        let night_on = settings.night();
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&dh, "seat0");
        let layouts = settings.xkb_layouts();
        let repeat = settings.keys().repeat();
        // Until a keyboard shows up, "automatic" means PC layouts.
        let variants = settings.xkb_variants(settings.mac_layout().unwrap_or(false));
        seat.add_keyboard(
            XkbConfig { layout: &layouts, variant: &variants, options: Some(settings.switch().xkb_option().into()), ..Default::default() },
            repeat.1,
            repeat.0,
        )?;
        seat.add_pointer();

        let (w, h) = (opts.size.0 as f32, opts.size.1 as f32);

        let socket_name = Self::listen(display, event_loop, opts.backend)?;
        // Vox runs in the nova-voxd service; its messages wake the loop.
        // The login screen has no one's voice key to check (no nova-voxd for it).
        let mut voice = Voice::new(event_loop.handle(), !opts.agent_desk && opts.greeter.is_none(), settings.voice_engine());
        voice.gesture_mut().set_timing(crate::dictation::gesture::Timing::new(settings.voice_hold_ms(), settings.voice_hands_free()));
        let keymap = crate::keyboard::keymap::Keymap::new(settings.shortcuts(), theme.shell.workspaces, settings.super_space_switches());
        // Settings and the screenshots name the user's folders; a worker reads them.
        crate::screen::shot::files::reread_user_dirs();
        Ok(Self {
            protocols: Protocols::new(&dh, event_loop.handle(), seat_state),
            seat,
            wm: WindowManager::new(&theme.shell, (w, h))
                .keeping_dock_room(settings.dock().keeps_room())
                .tiling_from(settings.tiling()),
            layers: Layers::default(),
            lock: ScreenLock::new(&socket_name),
            shell: Shell::new(theme, &settings, opts),
            input: InputState::new((w, h), keymap),
            frame: FrameClock::new(),
            capture: Capture::default(),
            shot: Default::default(),
            assistants: Assistants::default(),
            servers: Default::default(),
            backend: None,
            displays: Default::default(),
            settings,
            voice,
            system: crate::system::System::new(event_loop.handle(), opts.backend == crate::BackendKind::Headless),
            night: crate::chrome::night::Night::new(night_on),
            spark: Default::default(),
            dialogs: Default::default(),
            menus: Default::default(),
            window_motion: Default::default(),
            desk_slide: Default::default(),
            sounds: Default::default(),
            passwords: Default::default(),
            reveal: Default::default(),
            ipc: Ipc::default(),
            agent_folder: Default::default(),
            polkit_agent: None,
            agent_ask: crate::agent::ask::Asking::at(opts.backend),
            launch: Commands::new(opts),
            app_look: crate::programs::look::AppLook::new(opts.app_look),
            layout: if opts.layout_snapshot { crate::session::layout_snapshot::Snapshot::load() } else { Default::default() },
            reopen: Default::default(),
            claude_desks: if opts.reopen_claude { crate::session::claude_desks::ClaudeDesks::load(crate::session::claude_desks::path()) } else { Default::default() },
            session: Session::new(opts.restart_exit),
            game: Default::default(),
            xwayland: Default::default(),
            agent: Default::default(),
            record: Default::default(),
            screencast: Default::default(),
            agent_desk: crate::agent::desk::AgentDesk::new(opts.tokens.clone()),
            autolayout: {
                let mut a = crate::keyboard::autolayout::AutoLayout::default();
                a.set_repeat_delay(repeat.1 as u32);
                a
            },
            tray: crate::top_bar::tray::Tray::new(event_loop.handle()),
            pins: crate::top_bar::pins::Pins::new(),
            media: crate::top_bar::media::Media::new(event_loop.handle()),
            tab_asks: Default::default(),
            tab_drops: Default::default(),
            loop_handle: event_loop.handle(),
            loop_signal: event_loop.get_signal(),
            start: crate::input::clock::epoch(),
            socket_name,
            dh,
        })
    }

    fn listen(display: Display<NovaState>, event_loop: &mut EventLoop<'static, NovaState>, backend: crate::BackendKind) -> anyhow::Result<OsString> {
        let handle = event_loop.handle();
        handle.insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, display, state| {
            // Safety: the display is owned by this source and never dropped while dispatching.
            unsafe { display.get_mut().dispatch_clients(state)? };
            Ok(PostAction::Continue)
        }).map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
        // The session's holder keeps the socket open across restarts: clients
        // that came back while no compositor ran are waiting on it.
        if let Some(listener) = crate::session::held_socket::take() {
            handle.insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, listener, state| {
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            match crate::programs::wire::insert(&mut state.dh, stream, ClientState::default()) {
                                Ok(client) => state.client_connected(&client),
                                Err(err) => tracing::warn!(?err, "rejecting client"),
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(err) => {
                            tracing::warn!(%err, "accepting a client failed");
                            break;
                        }
                    }
                }
                Ok(PostAction::Continue)
            }).map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
            // The holder's name: the session's (nova-hold binds NOVA_WAYLAND_SOCKET, else the desktop's).
            let name = std::env::var("NOVA_WAYLAND_SOCKET").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| nova_ipc::DESKTOP_WAYLAND.into());
            tracing::info!(socket = name, "taking clients on the socket the session holds");
            return Ok(name.into());
        }
        // A fixed name lets programs that outlived a restart reach the new instance.
        let fixed = crate::programs::launch::socket_name(backend);
        let socket = match fixed.as_deref().map(ListeningSocketSource::with_name) {
            Some(Ok(socket)) => socket,
            Some(Err(err)) => {
                tracing::warn!(%err, ?fixed, "fixed socket name is taken, using a free one");
                ListeningSocketSource::new_auto()?
            }
            None => ListeningSocketSource::new_auto()?,
        };
        let name = socket.socket_name().to_os_string();
        handle.insert_source(socket, |stream, _, state| match crate::programs::wire::insert(&mut state.dh, stream, ClientState::default()) {
            Ok(client) => state.client_connected(&client),
            Err(err) => tracing::warn!(?err, "rejecting client"),
        }).map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
        Ok(name)
    }

    /// A Wayland client connected: a program awaited after a restart may
    /// be back by itself (`reopen`).
    fn client_connected(&mut self, client: &smithay::reexports::wayland_server::Client) {
        if let Ok(creds) = client.get_credentials(&self.dh) {
            if let Ok(pid) = u32::try_from(creds.pid) {
                self.reopen_connected(pid);
            }
        }
    }

    pub fn spawn(&mut self, cmd: &str) {
        // The app may focus the window it opens (xdg-activation).
        let token = self.protocols.launch_token();
        let cmd = self.launch.resolve(cmd);
        crate::programs::launch::spawn(cmd, &self.socket_name, self.wm.desktop().active_workspace() + 1, Some(&token));
    }

    /// A click on the dock's `cmd` ("terminal", "browser", "claude"), as on
    /// a macOS dock icon: the app's window on this desktop comes forward;
    /// without one the app starts, and its icon bounces until its window
    /// shows. Clicks while it starts wait for it rather than start copies.
    /// (Each desktop has its own Claude profile and its own terminals, so a
    /// window on another desktop does not count.)
    pub fn open_or_launch(&mut self, cmd: &'static str) {
        let output = self.wm.desktop().active_output();
        let slot = (output, self.wm.desktop().active_workspace());
        let placements = self.wm.desktop().output_placements(output);
        if let Some(id) = placements.iter().rev().map(|p| p.id).find(|&id| nova_apps::launched_by(cmd, self.wm.app_id(id))) {
            self.exec(nova_core::Command::Focus(id));
            return;
        }
        let Some(entry) = nova_apps::DockEntry::ALL.into_iter().find(|e| e.app_ids().iter().any(|id| nova_apps::launched_by(cmd, id))) else {
            return self.spawn(cmd);
        };
        if self.shell.starting().iter().any(|s| *s.entry() == entry && s.slot() == slot) {
            return;
        }
        let argv = crate::programs::launch::argv_of(self.launch.resolve(cmd));
        let workspace = slot.1 + 1;
        let pid = self.launch_entry(entry, &argv, false, nova_launch::Scope::Before);
        // The browser comes back with its tabs after a restart of NovaOS
        // (`reopen`); terminals and Claude have ways of their own.
        if let (Some(pid), "browser") = (pid, cmd) {
            self.reopen_launched(pid, "Браузер", crate::session::reopen::launch::How::Browser, workspace);
        }
    }

    /// Dock "Файлы" and `--files`: start Files (`nova-files`, next to the
    /// compositor, else on PATH) in `view`. A Files window that is already
    /// open comes forward instead: the new process hands it the view and
    /// its activation token and exits.
    pub fn open_files(&mut self, view: Option<&str>) {
        let mut argv = vec![nova_launch::sibling("nova-files").into_os_string()];
        if let Some(view) = view {
            argv.extend(["--view".into(), view.into()]);
        }
        self.launch_entry(nova_apps::DockEntry::Files, &argv, true, OWN_SCOPE);
    }

    /// Dock «Редактор»: start the editor (`nova-editor`), or bring the
    /// desktop's editor window forward (it is one window per desktop).
    pub fn open_editor(&mut self) {
        let argv = vec![nova_launch::sibling("nova-editor").into_os_string()];
        self.launch_entry(nova_apps::DockEntry::Editor, &argv, true, OWN_SCOPE);
    }

    /// Dock «Мониторинг»: its window where it is (that desktop shown), else
    /// it starts; it gets a desktop of its own as it opens
    /// ([`crate::windows::own_desk`]).
    pub fn open_monitor(&mut self) {
        let open = self.wm.desktop().all_windows().find(|id| self.wm.app_id(*id) == "nova-monitor");
        if let Some(id) = open {
            self.activate_window(id);
            return;
        }
        // A second click while it starts: it is on its way to its desktop.
        if self.shell.starting().iter().any(|s| *s.entry() == nova_apps::DockEntry::Monitor) {
            return;
        }
        let argv = vec![nova_launch::sibling("nova-monitor").into_os_string()];
        self.launch_entry(nova_apps::DockEntry::Monitor, &argv, true, OWN_SCOPE);
    }

    /// Files showing `dir`, brought forward if it is open (System Brain's
    /// `open_folder`).
    pub fn open_folder_in_files(&mut self, dir: &std::path::Path) {
        let argv = files_argv(dir);
        self.launch_entry(nova_apps::DockEntry::Files, &argv, true, OWN_SCOPE);
    }

    /// Whether the focused window is Files: ⌘ shortcuts reach it as
    /// Ctrl + the key, as in Finder (see `mac_key`).
    pub fn files_focused(&self) -> bool {
        self.wm.desktop().focused().is_some_and(|id| self.wm.app_id(id) == "nova-files")
    }

    /// Dock "Помощник", `--brain` and the `ask` request: start Помощник
    /// (`nova-brain`, next to the compositor, else on PATH) with `args`
    /// (`--cwd DIR --ask TEXT`, `--session ID`, `--new`). A Помощник window
    /// that is already open takes the launch and comes forward instead, as
    /// Files does.
    pub fn open_brain(&mut self, args: &[String]) {
        let mut argv = vec![nova_launch::sibling("nova-brain").into_os_string()];
        argv.extend(args.iter().map(Into::into));
        // Помощник may run git and gh as it comes up: its scope comes first.
        self.launch_entry(nova_apps::DockEntry::Brain, &argv, true, nova_launch::Scope::Before);
    }

    /// Whether the focused window is NovaOS's own text app — Помощник or
    /// the editor: its text gets ⌘⌫ and ⌘⌦ as deletions to the line's ends
    /// (`mackeys::Receiver::Fields`).
    pub fn own_fields_focused(&self) -> bool {
        self.wm.desktop().focused().is_some_and(|id| matches!(self.wm.app_id(id), "nova-brain" | "nova-editor"))
    }

    /// The process of window `id`: an X11 window's `_NET_WM_PID` (its
    /// surface is Xwayland's), else the Wayland client's credentials.
    pub fn window_pid(&self, id: nova_core::WindowId) -> Option<u32> {
        use smithay::{reexports::wayland_server::Resource, wayland::seat::WaylandFocus};
        let w = self.wm.window(id)?;
        if let Some(x11) = w.x11_surface() {
            return x11.pid();
        }
        let pid = w.wl_surface()?.client()?.get_credentials(&self.dh).ok()?.pid;
        u32::try_from(pid).ok()
    }

    /// A waker for background work: pinging it wakes the event loop, and
    /// the work's answers are taken in after dispatch.
    pub fn loop_waker(&self, what: &str) -> (std::sync::Arc<dyn Fn() + Send + Sync>, Option<smithay::reexports::calloop::RegistrationToken>) {
        use smithay::reexports::calloop::ping;
        match ping::make_ping() {
            Ok((ping, source)) => match self.loop_handle.insert_source(source, |_, _, _| {}) {
                Ok(token) => return (std::sync::Arc::new(move || ping.ping()), Some(token)),
                Err(err) => tracing::warn!(%err, what, "no wake-up source, answers show on the next event"),
            },
            Err(err) => tracing::warn!(%err, what, "no wake-up source, answers show on the next event"),
        }
        (std::sync::Arc::new(|| {}), None)
    }

    /// «Программы»: the app `nova-programs` beside the compositor, or the
    /// window it has open comes forward. The installed programs are read
    /// again ([`crate::programs::scan`]) for the command bar and the window's size.
    pub fn open_apps(&mut self) {
        self.scan_apps();
        let app = nova_launch::sibling("nova-programs");
        if !app.is_absolute() {
            return self.toast("«Программы» не установлены: рядом с NovaOS нет программы nova-programs");
        }
        self.launch_entry(nova_apps::DockEntry::Programs, &[app.into_os_string()], true, OWN_SCOPE);
    }

    /// Start the program of an installed app's `exec` line; `name` is the
    /// app's. A restart of NovaOS starts it again while it has a window (`reopen`).
    pub fn launch_exec(&mut self, name: &str, exec: Vec<String>) {
        // A pin or an app entry with no command (a hand-edited file, a
        // command line of spaces) starts nothing; it must not end the session.
        let Some(first) = exec.first() else {
            tracing::warn!(name, "nothing to start: the program has no command");
            return self.toast(format!("«{name}» не запускается: у программы нет команды"));
        };
        let prog = std::path::Path::new(first).file_name().and_then(|p| p.to_str()).unwrap_or("");
        match prog {
            "google-chrome-stable" | "google-chrome" | "chromium" | "chromium-browser" => self.open_or_launch("browser"),
            "claude-desktop" => self.open_or_launch("claude"),
            "foot" => self.open_or_launch("terminal"),
            _ => {
                if self.launch_again(name) {
                    return;
                }
                let token = self.protocols.launch_token();
                let workspace = self.wm.desktop().active_workspace() + 1;
                match self.launch_carded(name, &exec, workspace, &token) {
                    Ok(pid) => {
                        tracing::info!(pid, cmd = %exec.join(" "), "spawned client");
                        self.reopen_launched(pid, name, crate::session::reopen::launch::How::Exec { argv: exec }, workspace);
                    }
                    Err(err) => tracing::warn!(%err, cmd = %exec.join(" "), "cannot spawn client"),
                }
            }
        }
    }

    pub fn pointer_grabbed(&self) -> bool {
        self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
    }

    /// Housekeeping after each event-loop dispatch (every ticker of
    /// [`crate::tick::table::TICKERS`], in its order), then the frame if one
    /// is due. Nothing polls: the loop sleeps until a client, an input
    /// device, a worker or the next deadline ([`Self::next_wakeup`]) wakes it.
    pub fn after_dispatch(&mut self) {
        let watch = crate::frame::profile::CpuWatch::start(self.frame.profile().is_some());
        // What the dispatch brought (input, requests, the control socket),
        // apart from commits, which are counted on their own.
        self.marked_by_if("events");
        crate::tick::run(crate::tick::table::TICKERS, self, Instant::now());
        if let Some(stats) = self.frame.profile_mut() {
            stats.tickers(watch.took());
        }
        // What the dispatch and the tickers gave the clients — input events
        // above all — goes out now, not after the frame: a late draw in this
        // pass takes milliseconds, and a client that hears a key or a motion
        // only after it draws for it a period later (Mutter: «deliver events
        // sooner», `docs/FRAME-PACING.md`, «Ввод»). Nothing to send costs no
        // system call.
        let _ = self.dh.flush_clients();
        if let Some(stats) = self.frame.profile_mut() {
            stats.input_mut().flushed(Instant::now());
        }
        if let Some(backend) = self.backend.clone() {
            backend.draw(self);
        }
        // Windows may have closed or moved under a pointer at rest.
        self.refresh_pointer();
        self.marked_by_if("pointer");
        // Taken every pass, profiled or not: they count since the last call
        // (as the glass, `Chrome::frame_glass`).
        let resized = self.wm.sizes_mut().take_counts();
        if let Some(stats) = self.frame.profile_mut() {
            stats.resize(resized);
        }
        if let Some(report) = self.frame.profile_mut().and_then(|s| s.report(Instant::now())) {
            tracing::info!("frame stats {report}");
            self.frame.set_profile_last(format!("frame stats {report}"));
        }
        self.arm_wakeup();
        let _ = self.dh.flush_clients();
    }

    /// `NOVA_PROFILE`: the scene marked changed is counted for its first
    /// [`crate::frame::clock::Redraw`] cause, or for `by` where only an
    /// output's scene was marked, unless its marks are counted already.
    fn marked_by_if(&mut self, by: &'static str) {
        let by = self.frame.redraw_cause().map_or(by, |why| why.name());
        if let (true, Some(stats)) = (self.frame.scene_marked(), self.frame.profile_mut()) {
            stats.marked(by);
        }
    }

    /// The next moment time-based work is due: the soonest deadline of the
    /// same tickers [`Self::after_dispatch`] runs, or the next vblank while
    /// anything animates ([`crate::frame::clock::Motion`]). The clock's
    /// minute always has one; the fallback only guards an empty table.
    fn next_wakeup(&self, now: Instant) -> Instant {
        crate::tick::next_due(crate::tick::table::TICKERS, self, now).unwrap_or_else(|| now + crate::top_bar::clock::until_next_minute())
    }

    /// Keep the frame clock's one timer armed for [`Self::next_wakeup`].
    fn arm_wakeup(&mut self) {
        let at = self.next_wakeup(Instant::now());
        self.frame.arm_wakeup(&self.loop_handle, at);
    }
}

/// When NovaOS's own apps that start nothing while they come up (Files,
/// the editor, Settings, «Программы») get their systemd scope: right after
/// they start, so they run at once ([`nova_launch::Scope::After`]).
pub(crate) const OWN_SCOPE: nova_launch::Scope = nova_launch::Scope::After;

/// The command line that shows `dir` in Files.
pub fn files_argv(dir: &std::path::Path) -> Vec<std::ffi::OsString> {
    vec![nova_launch::sibling("nova-files").into_os_string(), "--folder".into(), dir.as_os_str().to_owned()]
}

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// The sandbox the client came from: a sandbox's listener
    /// (wp-security-context-v1) or the agents' socket; none for NovaOS's own.
    pub sandbox: Option<crate::handlers::Sandbox>,
    /// Its connection: who it is and how it went (`programs::wire`).
    pub wire: crate::programs::wire::Wire,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, client_id: ClientId, reason: DisconnectReason) {
        self.wire.gone(&client_id, &reason);
    }
}

#[cfg(test)]
mod tests {
    /// Subsystems already closed (docs/shell/state.md):
    /// their fields are private, what they hold changes only through their
    /// methods. A subsystem joins the list when it is closed, and the test
    /// keeps a `pub` field from coming back. A closed subsystem may lend
    /// `&mut` only to a type that is closed too (its own methods guard it):
    /// those types are listed here as well.
    const CLOSED: &[(&str, &str)] = &[
        ("Layers", include_str!("windows/layers.rs")),
        ("ScreenLock", include_str!("lock/mod.rs")),
        ("Capture", include_str!("screen/capture/mod.rs")),
        ("Xwayland", include_str!("xwayland/mod.rs")),
        ("Tray", include_str!("top_bar/tray/mod.rs")),
        ("Pins", include_str!("top_bar/pins/mod.rs")),
        ("Media", include_str!("top_bar/media/mod.rs")),
        ("Protocols", include_str!("handlers/mod.rs")),
        ("Shots", include_str!("screen/shot/mod.rs")),
        ("System", include_str!("system/mod.rs")),
        ("Assistants", include_str!("agent/assistant.rs")),
        ("Displays", include_str!("outputs/control.rs")),
        ("Commands", include_str!("programs/launch/mod.rs")),
        ("Session", include_str!("session/power.rs")),
        ("Game", include_str!("session/game/mod.rs")),
        ("AgentInput", include_str!("agent/hands/mod.rs")),
        ("Night", include_str!("chrome/night.rs")),
        ("SparkMotion", include_str!("../../nova-shell-live/src/spark.rs")),
        ("Dialogs", include_str!("windows/dialogs/mod.rs")),
        ("WindowMotion", include_str!("windows/motion/mod.rs")),
        ("Slides", include_str!("windows/desk_slide/slides.rs")),
        ("Reveal", include_str!("chrome/reveal/mod.rs")),
        ("Ipc", include_str!("ipc/mod.rs")),
        ("AgentFolder", include_str!("agent/folder.rs")),
        ("ClaudeDesks", include_str!("session/claude_desks.rs")),
        ("AppLook", include_str!("programs/look/mod.rs")),
        ("Recordings", include_str!("screen/record/mod.rs")),
        ("AgentDesk", include_str!("agent/desk/mod.rs")),
        ("AutoLayout", include_str!("keyboard/autolayout/mod.rs")),
        ("Voice", include_str!("voice/mod.rs")),
        ("VoiceHud", include_str!("dictation/orb.rs")),
        ("FrameClock", include_str!("frame/clock.rs")),
        ("WindowManager", include_str!("windows/wm/mod.rs")),
        ("Sizes", include_str!("windows/resize/sizing.rs")),
        ("InputState", include_str!("input/mod.rs")),
        ("DndIcon", include_str!("pointer/dnd_icon.rs")),
        ("Settings", include_str!("settings/mod.rs")),
        ("Shell", include_str!("chrome/shell/mod.rs")),
        // Parts of the shell lent out as `&mut`.
        ("PowerMenu", include_str!("session/power.rs")),
        ("WindowMenu", include_str!("top_bar/window_menu.rs")),
        ("Control", include_str!("chrome/control/mod.rs")),
        ("CommandBar", include_str!("chrome/command_bar/mod.rs")),
        ("Pop", include_str!("top_bar/pop.rs")),
        ("Manage", include_str!("programs/manage/mod.rs")),
        ("Ambient", include_str!("../../nova-shell-live/src/ambient.rs")),
        ("Starting", include_str!("programs/launch/starting.rs")),
        ("Toast", include_str!("../../nova-shell-live/src/toast.rs")),
        ("Hud", include_str!("../../nova-shell-live/src/hud.rs")),
        ("Agents", include_str!("agent/service/mod.rs")),
        ("DockBar", include_str!("chrome/dock_bar/bar.rs")),
        // Lent out as `&mut` by closed subsystems.
        ("TextInputState", include_str!("keyboard/text_input.rs")),
        ("Pending", include_str!("../../nova-agent-shell/src/pending.rs")),
        ("BrightnessWait", include_str!("keyboard/system_keys/brightness.rs")),
        ("FrameStats", include_str!("frame/profile.rs")),
    ];

    /// The fields of `pub struct name { … }` or `pub struct name(…);` in
    /// `src` declared `pub` or `pub(…)`. Comments are dropped first, so a
    /// brace in a doc comment does not end the body.
    fn public_fields(src: &str, name: &str) -> Vec<String> {
        let code: String = src.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
        let key = format!("pub struct {name}");
        let start = code
            .match_indices(&key)
            .map(|(i, _)| i + key.len())
            .find(|&i| !code[i..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
            .unwrap_or_else(|| panic!("no struct {name}"));
        let rest = &code[start..];
        let Some(open) = rest.find(['{', '(', ';']) else { return Vec::new() };
        // Generics and `where` come before the body: skip a `<…>` first.
        let open = match rest[..open].contains('<') {
            true => rest.find(['{', '(']).filter(|&o| rest[..o].matches('<').count() == rest[..o].matches('>').count()).unwrap_or(open),
            false => open,
        };
        // Items at the body's top level, split on its commas.
        let (mut depth, mut item, mut items, mut last) = (0, String::new(), Vec::new(), ' ');
        for c in rest[open..].chars() {
            match c {
                '{' | '(' | '[' | '<' => depth += 1,
                // `->` in a `Box<dyn Fn() -> T>` closes nothing.
                '>' if last == '-' => {}
                '}' | ')' | ']' | '>' => depth -= 1,
                _ => {}
            }
            last = c;
            if depth == 0 {
                break;
            }
            if c == ',' && depth == 1 {
                items.push(std::mem::take(&mut item));
            } else if depth > 1 || !matches!(c, '{' | '(') {
                item.push(c);
            }
        }
        items.push(item);
        items
            .iter()
            .map(|i| i.split_whitespace().collect::<Vec<_>>().join(" "))
            .map(|i| match i.find("pub") {
                // Attributes (`#[serde(default)]`) go before the field.
                Some(at) if i[..at].trim().is_empty() || i[..at].trim_end().ends_with(']') => i[at..].to_string(),
                _ => i,
            })
            .filter(|i| i.starts_with("pub ") || i.starts_with("pub("))
            .collect()
    }

    #[test]
    fn closed_subsystems_have_no_public_fields() {
        for (name, src) in CLOSED {
            assert_eq!(public_fields(src, name), Vec::<String>::new(), "{name} has public fields again");
        }
    }

    #[test]
    fn public_fields_are_found() {
        let src = "pub struct S {\n    pub a: u8,\n    b: Option<T>,\n    pub(crate) c: u8,\n}\npub struct T { pub d: u8 }";
        assert_eq!(public_fields(src, "S"), ["pub a: u8", "pub(crate) c: u8"]);
        assert_eq!(public_fields(src, "T"), ["pub d: u8"]);
    }

    #[test]
    fn braces_in_comments_generics_and_tuples_do_not_fool_it() {
        let src = "pub struct SS { pub x: u8 }\npub struct S {\n    /// shows `{name}` and `}`\n    a: HashMap<u8, (u8, u8)>,\n    #[allow(dead_code)]\n    pub b: u8,\n}";
        assert_eq!(public_fields(src, "S"), ["pub b: u8"], "SS is another struct; the comment's braces are no body");
        assert_eq!(public_fields("pub struct G<T: Copy> where T: Eq { pub t: T, u: Vec<T> }", "G"), ["pub t: T"]);
        assert_eq!(public_fields("pub struct P(pub u8, Option<(u8, u8)>);", "P"), ["pub u8"]);
        assert_eq!(public_fields("pub struct Q(u8);", "Q"), Vec::<String>::new());
        assert_eq!(public_fields("pub struct U;", "U"), Vec::<String>::new());
        assert_eq!(public_fields("pub struct F { f: Box<dyn Fn() -> u8>, pub g: u8 }", "F"), ["pub g: u8"]);
    }

    /// Modules behind a narrow port (docs/shell/state.md, «Узкие порты»): they
    /// never see the whole `NovaState`, only the part they need — the
    /// planes and scan-out get the windows (`&WindowManager`), the dock's
    /// motion plain values, the monitors' modes and links their own
    /// types. A module joins when it is narrowed; the test keeps
    /// `NovaState` from coming back.
    const NARROW: &[(&str, &str)] = &[
        ("backend/udev/scanout/mod.rs", include_str!("backend/udev/scanout/mod.rs")),
        ("backend/udev/scanout/lift.rs", include_str!("backend/udev/scanout/lift.rs")),
        ("backend/udev/scanout/pointer.rs", include_str!("backend/udev/scanout/pointer.rs")),
        ("backend/udev/color.rs", include_str!("backend/udev/color.rs")),
        ("backend/udev/cursor_thread.rs", include_str!("backend/udev/cursor_thread.rs")),
        ("backend/udev/takeover.rs", include_str!("backend/udev/takeover.rs")),
        ("backend/remote/copy.rs", include_str!("backend/remote/copy.rs")),
        ("backend/remote/flow.rs", include_str!("backend/remote/flow.rs")),
        ("backend/remote/input.rs", include_str!("backend/remote/input.rs")),
        ("backend/remote/link.rs", include_str!("backend/remote/link.rs")),
        ("backend/remote/mod.rs", include_str!("backend/remote/mod.rs")),
        ("backend/remote/scene.rs", include_str!("backend/remote/scene.rs")),
        ("backend/remote/screens.rs", include_str!("backend/remote/screens.rs")),
        ("backend/remote/tree.rs", include_str!("backend/remote/tree.rs")),
        ("backend/remote/windows.rs", include_str!("backend/remote/windows.rs")),
        ("render/compose/mod.rs", include_str!("render/compose/mod.rs")),
        ("render/compose/split.rs", include_str!("render/compose/split.rs")),
        ("render/content.rs", include_str!("render/content.rs")),
        ("render/glass.rs", include_str!("render/glass.rs")),
        ("render/cursor/plane.rs", include_str!("render/cursor/plane.rs")),
        ("render/cursor/client.rs", include_str!("render/cursor/client.rs")),
        ("chrome/dock_bar/bar.rs", include_str!("chrome/dock_bar/bar.rs")),
        ("chrome/dock_bar/magnify.rs", include_str!("chrome/dock_bar/magnify.rs")),
        ("chrome/dock_bar/mode.rs", include_str!("chrome/dock_bar/mode.rs")),
        ("chrome/dock_bar/peek.rs", include_str!("chrome/dock_bar/peek.rs")),
        ("outputs/density.rs", include_str!("outputs/density.rs")),
        ("outputs/edid.rs", include_str!("outputs/edid.rs")),
        ("outputs/link.rs", include_str!("outputs/link.rs")),
        ("outputs/modes.rs", include_str!("outputs/modes.rs")),
        ("outputs/page.rs", include_str!("outputs/page.rs")),
        ("outputs/stand_in.rs", include_str!("outputs/stand_in.rs")),
        ("outputs/trial.rs", include_str!("outputs/trial.rs")),
        ("outputs/vrr.rs", include_str!("outputs/vrr.rs")),
        ("screen/shot/trash.rs", include_str!("screen/shot/trash.rs")),
    ];

    #[test]
    fn narrow_modules_do_not_see_the_whole_state() {
        for (path, src) in NARROW {
            let code: String = src.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
            assert!(!code.contains("NovaState"), "{path} reaches NovaState again: hand it the part it needs (docs/shell/state.md, «Узкие порты»)");
        }
    }

    /// Ratchets on the whole state (docs/shell/state.md, «Узкие порты»):
    /// how many public fields `NovaState` has and how many files of `src`
    /// name it. Both only go down: a new subsystem gets a type of its own
    /// behind a field it already has or a narrow port, and a change that
    /// narrows a module or folds a field away lowers the number here.
    /// Raising one takes its reason in docs/shell/state.md, as `TOP_ENTRIES`.
    const PUB_FIELDS: usize = 52;
    const FILES_NAMING_IT: usize = 256;

    /// `text` without its `//` comments.
    fn code_of(text: &str) -> String {
        text.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn the_whole_state_does_not_grow() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let state = std::fs::read_to_string(src.join("state.rs")).unwrap();
        let body = state.split("pub struct NovaState {").nth(1).and_then(|b| b.split("\n}").next()).expect("the struct");
        let fields = body.lines().filter(|l| l.starts_with("    pub ") && l.contains(':')).count();
        assert!(fields <= PUB_FIELDS, "NovaState has {fields} public fields, at most {PUB_FIELDS}: give the new state a type of its own behind a field it has");
        let mut files = 0;
        let mut dirs = vec![src];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && code_of(&std::fs::read_to_string(&path).unwrap()).contains("NovaState") {
                    files += 1;
                }
            }
        }
        assert!(files <= FILES_NAMING_IT, "{files} files of nova-comp/src name NovaState, at most {FILES_NAMING_IT}: hand the new module the part it needs");
        if (fields, files) < (PUB_FIELDS, FILES_NAMING_IT) {
            println!("NovaState narrowed to {fields} public fields and {files} files: lower PUB_FIELDS and FILES_NAMING_IT to that");
        }
    }

    /// Folders of `src` that only group modules by subsystem (docs/shell/state.md,
    /// «Каталоги nova-comp»): their `mod.rs` is a doc comment and `mod`
    /// lines, so a module in them sees its siblings' methods, not their
    /// fields.
    const NAMESPACES: &[&str] = &["agent", "chrome", "dictation", "frame", "fs", "keyboard", "pointer", "programs", "screen", "session", "top_bar", "windows"];

    /// What `src` holds at its top: `main.rs`, `state.rs`, the subsystems
    /// and the namespace folders. A new module goes into the folder of its
    /// subsystem; a new folder here raises the number, with its reason in
    /// docs/shell/state.md.
    const TOP_ENTRIES: usize = 28;

    #[test]
    fn src_stays_laid_out_by_subsystem() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut top: Vec<String> = std::fs::read_dir(&src).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        top.sort();
        assert!(top.len() <= TOP_ENTRIES, "{} entries at the top of nova-comp/src, at most {TOP_ENTRIES}: put the new module into its subsystem's folder\n{top:?}", top.len());
        for ns in NAMESPACES {
            let path = src.join(ns).join("mod.rs");
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let code = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//"));
            for line in code {
                let item = line.trim_start_matches("pub(crate) ").trim_start_matches("pub ");
                assert!(item.starts_with("mod ") && item.ends_with(';'), "{ns}/mod.rs only groups modules, found `{line}`: code goes into a module of its own");
            }
        }
    }
}

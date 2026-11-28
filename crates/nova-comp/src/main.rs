// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS compositor entry point.
//!
//! `nova-comp --backend headless --screenshot out.png --after 2 --spawn foot`
//! renders on the GPU without a monitor and saves a frame — the way the shell
//! is tested on servers and in CI. `--backend winit` runs nested inside another
//! desktop, `--backend udev` drives the real monitor from a TTY.
//! `--agent-desk` is «Стол агента»: the agent's own NovaOS in a window of
//! the user's ([`agent::desk`]).

mod agent;
mod backend;
mod chrome;
mod dictation;
mod frame;
mod fs;
mod handlers;
mod input;
mod ipc;
mod keyboard;
mod lock;
mod outputs;
mod pointer;
mod programs;
mod render;
mod screen;
mod session;
mod settings;
mod settings_page;
mod state;
mod system;
mod tick;
mod top_bar;
mod voice;
mod windows;
mod xwayland;

use anyhow::{bail, Context};
use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use state::NovaState;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    Headless,
    Winit,
    Udev,
    /// No monitor: a Remote Navision client shows and drives the desktop.
    Remote,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub backend: BackendKind,
    /// Logical output size for the headless backend, and of the nested
    /// window when given (`size_set`).
    pub size: (i32, i32),
    pub size_set: bool,
    /// «Стол агента»: nested (winit unless `--backend` says otherwise),
    /// with sockets, terminals and profiles of its own and the user's
    /// settings read-only ([`agent::desk::nested`]).
    pub agent_desk: bool,
    /// `--backend remote` started by `nova-remote attach`: the desk ends by
    /// itself 10 min after its last client left with no window open
    /// (`backend/remote/linger.rs`).
    pub linger: bool,
    /// «Стенд» `NAME` (`--stand`): an agent desk under a name of its own,
    /// for a build under test (`nova_ipc::stand_wayland`).
    pub stand: Option<String>,
    /// Headless: several virtual monitors, left to right, instead of one
    /// of `size` (`--outputs 1920x1080@2,1280x1024`).
    pub outputs: Vec<outputs::Virtual>,
    /// Output scale; 0 = automatic (2× on 4K monitors).
    pub scale: f64,
    pub screenshot: Option<PathBuf>,
    /// Save the screenshot (and exit) after this long.
    pub after: Duration,
    /// Headless: every frame drawn written into this folder as raw RGBA
    /// (`--frames DIR`), for checks that look at each frame of a motion.
    pub frames: Option<PathBuf>,
    pub spawn: Vec<String>,
    pub tokens: PathBuf,
    pub dark: bool,
    /// Command used for "terminal" (dock, Alt+Enter, --spawn terminal).
    pub terminal: String,
    /// Command used for "claude" (dock); `scripts/nova-claude` gives every
    /// desktop its own Claude profile.
    pub claude: String,
    /// Command used for "browser" (dock); `scripts/nova-browser` starts Chrome
    /// with NovaOS's frame and theme.
    pub browser: String,
    /// Start Claude on the desktops it was open on when NovaOS last ended,
    /// and remember them for the next start (`claude_desks`). On by default
    /// on the monitors (udev): `nova-hold` restarts NovaOS with the
    /// arguments of its first start, so a new flag would wait for a new login.
    pub reopen_claude: bool,
    /// A new home's first login opens Settings → Аккаунты with a welcome
    /// (`settings_page::accounts`): on the monitors, or with `--welcome` (a check).
    pub welcome: bool,
    /// Keep a snapshot of where the windows are and put the windows that
    /// come back after a restart there (`layout_snapshot`). On by default on
    /// the monitors (udev); `--layout-snapshot` for a headless check, which
    /// must also give NovaOS a state folder of its own.
    pub layout_snapshot: bool,
    /// Start the session's polkit agent (`polkit_agent`). On by default on
    /// the monitors (udev); `--polkit-agent` for a headless check.
    pub polkit_agent: bool,
    /// Start the tray's service (`tray`): icons of programs without a
    /// window. On by default on the monitors (udev); `--tray` for a
    /// headless check, on a session bus of its own.
    pub tray: bool,
    /// Start the music's service (`media`): the session's players in the
    /// top bar, while Settings has them on. On by default on the monitors
    /// (udev); `--media` for a headless check, on a session bus of its own.
    pub media: bool,
    /// Start «Мониторинг»'s desktop widgets (`nova-monitor --widgets`,
    /// which ends at once when there are none). On by default on the
    /// monitors (udev); `--widgets` for a headless check.
    pub widgets: bool,
    /// Set the user's standard folders up (`session::user_dirs`): the keys
    /// `user-dirs.dirs` lacks, the folders that are not there. On by
    /// default on the monitors (udev); `--user-dirs` for a headless check,
    /// which must give NovaOS a home of its own.
    pub user_dirs: bool,
    /// Give other apps (GTK) NovaOS's look: the desktop's own interface
    /// settings and themes folder are written (`app_look`). On by default
    /// on the monitors (udev) only: a headless or nested NovaOS must not
    /// restyle the session it runs in.
    pub app_look: bool,
    /// Open the "Программы" window at start (screenshots, demos).
    pub open_apps: bool,
    /// Open the Settings panel at start (screenshots, demos).
    pub open_settings: Option<usize>,
    /// Start Files at start in this view (icons, list, cols, dual; `,max`
    /// maximizes), as `nova-files --view`.
    pub files: Option<String>,
    /// Start Помощник at start (screenshots, demos): a new chat (`new`) or
    /// a session by id, as `nova-brain --new` / `--session ID`.
    pub brain: Option<String>,
    /// Open the power menu at start: `menu`, or an action to confirm
    /// (`restart`, `restart-later`, `exit`, `reboot`, `poweroff`) — screenshots, demos.
    pub power: Option<String>,
    /// Open the control centre at start (`--control`), for screenshots.
    pub control: bool,
    /// Exit with this code on «Перезапустить NovaOS»; `nova-session` then
    /// starts the shell again. Without it the menu has no such item.
    pub restart_exit: Option<i32>,
    /// Headless: time this many frames after `--after`, print stats and exit.
    pub bench: usize,
    /// Headless visual verification; never opens microphone or network.
    pub voice_preview: Option<nova_render::OrbPhase>,
    /// Headless: measure continuously presented orb frames with a speech envelope.
    pub voice_bench: usize,
    /// The login screen (`--greeter`, under greetd): the session's command
    /// line it starts once a password passes (`--session`).
    pub greeter: Option<Vec<String>>,
    /// Listen to logind's Lock and Unlock (`lock::logind`). On by default on
    /// the monitors (udev); `--logind` for a headless check on a bus of its own.
    pub logind: bool,
    /// A test monitor (`--drm /dev/dri/cardN`): the udev backend on this
    /// KMS device alone — vkms in a check — with the control socket's
    /// virtual pointer and keyboard instead of the seat's devices, and
    /// nothing of a session (`backend/udev/test_monitor.rs`). Given again,
    /// the next devices only show the first one's frames, as a second GPU's
    /// monitors do (`--drm A --drm B`, docs/adr/0005-second-gpu.md).
    pub drm: Vec<PathBuf>,
}

impl Options {
    /// The session on the machine's own monitors: not a headless or nested
    /// copy, a test monitor of a check, the agent desk or the login screen.
    fn machine_session(&self) -> bool {
        self.backend == BackendKind::Udev && self.drm.is_empty() && self.greeter.is_none() && !self.agent_desk
    }
}

fn parse_args() -> anyhow::Result<Options> {
    parse_from(std::env::args().skip(1))
}

fn parse_from(mut args: impl Iterator<Item = String>) -> anyhow::Result<Options> {
    let mut o = Options {
        backend: BackendKind::Headless,
        size: (1920, 1080),
        size_set: false,
        agent_desk: false,
        linger: false,
        stand: None,
        outputs: Vec::new(),
        scale: 0.0,
        screenshot: None,
        frames: None,
        after: Duration::from_secs(2),
        spawn: Vec::new(),
        tokens: default_tokens_path(),
        dark: false,
        terminal: "foot".into(),
        claude: "claude-desktop --ozone-platform=wayland --password-store=gnome-libsecret".into(),
        browser: "google-chrome-stable --ozone-platform=wayland --password-store=gnome-libsecret --enable-features=WaylandSessionManagement --new-window".into(),
        reopen_claude: false,
        welcome: false,
        layout_snapshot: false,
        polkit_agent: false,
        tray: false,
        media: false,
        widgets: false,
        user_dirs: false,
        app_look: false,
        open_settings: None,
        open_apps: false,
        files: None,
        brain: None,
        power: None,
        control: false,
        restart_exit: None,
        bench: 0,
        voice_preview: None,
        voice_bench: 0,
        greeter: None,
        logind: false,
        drm: Vec::new(),
    };
    let mut backend_set = false;
    let mut session = "/usr/local/bin/novaos".to_string();
    while let Some(a) = args.next() {
        let mut val = || args.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--voice-preview" => o.voice_preview = Some(match val()?.as_str() {
                "connecting" => nova_render::OrbPhase::Connecting,
                "recording" => nova_render::OrbPhase::Recording,
                "processing" => nova_render::OrbPhase::Processing,
                "success" => nova_render::OrbPhase::Success,
                "error" => nova_render::OrbPhase::Error,
                "notice" => nova_render::OrbPhase::Notice,
                value => bail!("unknown voice preview {value}"),
            }),
            "--bench" => o.bench = val()?.parse()?,
            "--voice-bench" => {
                o.voice_bench = val()?.parse()?;
                o.voice_preview = Some(nova_render::OrbPhase::Recording);
            },
            "--backend" => {
                backend_set = true;
                o.backend = match val()?.as_str() {
                    "headless" => BackendKind::Headless,
                    "remote" => BackendKind::Remote,
                    "winit" => BackendKind::Winit,
                    "udev" => BackendKind::Udev,
                    other => bail!("unknown backend `{other}`"),
                }
            }
            "--size" => {
                let v = val()?;
                let (w, h) = v.split_once('x').context("--size expects WxH")?;
                o.size = (w.parse()?, h.parse()?);
                o.size_set = true;
            }
            "--agent-desk" => o.agent_desk = true,
            "--linger" => o.linger = true,
            "--stand" => {
                let v = val()?;
                let name = nova_ipc::stand_name(&v).filter(|n| *n == v).context("--stand takes a plain name: lowercase letters, digits and dashes")?;
                o.stand = Some(name);
                o.agent_desk = true;
            }
            "--scale" => o.scale = val()?.parse()?,
            "--outputs" => o.outputs = outputs::parse_virtuals(&val()?).map_err(anyhow::Error::msg)?,
            "--screenshot" => o.screenshot = Some(val()?.into()),
            "--frames" => o.frames = Some(val()?.into()),
            "--after" => {
                let v = val()?;
                let secs = v.parse().ok().and_then(|s| Duration::try_from_secs_f64(s).ok());
                o.after = secs.with_context(|| format!("--after takes seconds, 0 or more: `{v}`"))?;
            }
            "--spawn" => o.spawn.push(val()?),
            "--tokens" => o.tokens = val()?.into(),
            "--dark" => o.dark = true,
            "--terminal" => o.terminal = val()?,
            "--claude" => o.claude = val()?,
            "--browser" => o.browser = val()?,
            "--reopen-claude" => o.reopen_claude = true,
            "--welcome" => o.welcome = true,
            "--layout-snapshot" => o.layout_snapshot = true,
            "--polkit-agent" => o.polkit_agent = true,
            "--tray" => o.tray = true,
            "--media" => o.media = true,
            "--widgets" => o.widgets = true,
            "--user-dirs" => o.user_dirs = true,
            "--app-look" => o.app_look = true,
            "--settings" => o.open_settings = Some(val()?.parse()?),
            "--apps" => o.open_apps = true,
            "--files" => o.files = Some(val()?),
            "--brain" => o.brain = Some(val()?),
            "--power" => o.power = Some(val()?),
            "--control" => o.control = true,
            "--restart-exit" => o.restart_exit = Some(val()?.parse()?),
            "--greeter" => o.greeter = Some(Vec::new()),
            "--logind" => o.logind = true,
            "--drm" => o.drm.push(val()?.into()),
            "--session" => session = val()?,
            "-h" | "--help" => {
                println!(
                    "nova-comp [--backend headless|winit|udev|remote] [--size WxH] [--scale F] [--outputs WxH[@S],...]\n          \
                     [--screenshot FILE --after SECS] [--frames DIR] [--spawn CMD]... [--tokens FILE] [--dark] [--terminal CMD] [--claude CMD] [--browser CMD] [--reopen-claude] [--welcome] [--layout-snapshot] [--polkit-agent] [--tray] [--media] [--widgets] [--user-dirs] [--app-look] [--apps]\n          \
                     [--power menu|restart|exit|reboot|poweroff] [--control] [--restart-exit CODE] [--agent-desk] [--stand NAME] [--linger]\n          \
                     [--greeter [--session CMD]] [--logind] [--drm DEVICE [--drm SHOWS]]"
                );
                std::process::exit(0);
            }
            other => bail!("unknown argument `{other}`"),
        }
    }
    if o.voice_preview.is_some() && o.backend != BackendKind::Headless { bail!("--voice-preview requires --backend headless"); }
    if o.linger && o.backend != BackendKind::Remote { bail!("--linger is a remote desk's: --backend remote"); }
    if o.agent_desk && !backend_set {
        o.backend = BackendKind::Winit;
    }
    if !o.drm.is_empty() {
        if backend_set && o.backend != BackendKind::Udev {
            bail!("--drm is a monitor of the udev backend");
        }
        o.backend = BackendKind::Udev;
    }
    // A session's own: on its monitors, not on a test monitor of a check.
    let session_backend = o.backend == BackendKind::Udev && o.drm.is_empty();
    o.reopen_claude |= session_backend;
    o.welcome |= session_backend;
    o.welcome &= !o.agent_desk;
    o.layout_snapshot |= session_backend;
    o.polkit_agent |= session_backend;
    o.tray |= session_backend;
    o.media |= session_backend;
    o.widgets |= session_backend;
    o.user_dirs |= session_backend;
    o.app_look |= session_backend;
    o.logind |= session_backend;
    // A nested NovaOS's session is the user's desktop's: its lock is that one's.
    o.logind &= !o.agent_desk;
    // The agent desk reopens nothing of the user's, and the session's
    // services on the user's D-Bus (the polkit agent, the tray) are the
    // user's desktop's: a second copy would take their names.
    o.reopen_claude &= !o.agent_desk;
    o.layout_snapshot &= !o.agent_desk;
    o.polkit_agent &= !o.agent_desk;
    o.tray &= !o.agent_desk;
    // Nor does it play the user's music.
    o.media &= !o.agent_desk;
    o.widgets &= !o.agent_desk;
    // Its home is the user's: the user's own desktop sets it up.
    o.user_dirs &= !o.agent_desk;
    // The login screen runs nothing of a session: it is the lock screen alone.
    if let Some(cmd) = &mut o.greeter {
        *cmd = lock::greeter_command(&session);
        o.reopen_claude = false;
        o.welcome = false;
        o.layout_snapshot = false;
        o.polkit_agent = false;
        o.tray = false;
        o.media = false;
        o.widgets = false;
        o.user_dirs = false;
        o.app_look = false;
        o.logind = false;
        o.spawn.clear();
    }
    // The first virtual monitor is where the pointer and the first windows start.
    if let Some(first) = o.outputs.first() {
        o.size = first.size;
        o.scale = first.scale;
    }
    Ok(o)
}

fn default_tokens_path() -> PathBuf {
    let installed = PathBuf::from("/usr/share/nova/tokens.json");
    if installed.exists() {
        installed
    } else {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json"))
    }
}

fn main() -> anyhow::Result<()> {
    session::startup::begin();
    // Never with a library preloaded into it: it sees every key (docs/ROOT.md).
    nova_envguard::guard("nova-comp");
    session::dev_build::read();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,smithay=warn".into()),
        )
        .init();
    session::crash::install_panic_hook();

    let opts = parse_args()?;
    let nested = opts.agent_desk.then(|| agent::desk::nested::prepare(opts.stand.as_deref()));
    // Whose NovaOS this is, for it and the programs it starts: only the
    // session on the machine's monitors changes the machine's settings
    // (full access, #1645); a copy takes off the mark it inherited.
    if opts.machine_session() {
        std::env::set_var(nova_root::full::SESSION_ENV, "1");
    } else {
        std::env::remove_var(nova_root::full::SESSION_ENV);
    }
    // Apps NovaOS starts open terminals the way the dock does (Files'
    // editor). Set before any thread exists.
    std::env::set_var(nova_launch::TERMINAL_ENV, &opts.terminal);
    // Its apps draw from the tokens it draws from (`nova_app::load_theme`):
    // a stand's Settings offer the wallpapers of the stand's build.
    std::env::set_var("NOVA_TOKENS", std::fs::canonicalize(&opts.tokens).unwrap_or_else(|_| opts.tokens.clone()));
    // Their GTK 3 dialogs are laid out as NovaOS's own (`app_look`).
    if opts.app_look {
        programs::look::load_gtk_module();
    }
    let theme = nova_theme::Theme::load(&opts.tokens)
        .with_context(|| format!("loading design tokens from {}", opts.tokens.display()))?;

    let mut event_loop: EventLoop<'static, NovaState> = EventLoop::try_new()?;
    let display: Display<NovaState> = Display::new()?;
    programs::wire::limit(&display.handle());
    let mut state = NovaState::new(&mut event_loop, display, theme, &opts)?;
    session::startup::phase("theme and state");
    if let Some(phase) = opts.voice_preview { state.voice.hud_mut().preview(phase); }
    tracing::info!(socket = ?state.socket_name, backend = ?opts.backend, "NovaOS compositor starting");
    if state.frame.profile().is_some() {
        tracing::info!(every = ?frame::profile::PERIOD, "NOVA_PROFILE: logging frame stats");
    }

    match opts.backend {
        BackendKind::Headless => backend::headless::init(&mut event_loop, &mut state, &opts)?,
        BackendKind::Remote => backend::remote::init(&mut event_loop, &mut state, &opts)?,
        BackendKind::Winit => backend::winit::init(&mut event_loop, &mut state, backend::winit::WindowLook::new(&opts))?,
        BackendKind::Udev => backend::udev::init(&mut event_loop, &mut state, &opts)?,
    }
    session::startup::phase("backend");
    state.start_ipc();
    session::startup::phase("control socket");
    state.start_agent_folder();
    nova_launch::warm();
    state.start_shots();
    // On the real session's display only does DISPLAY reach systemd and D-Bus.
    let session_display = opts.backend == BackendKind::Udev && opts.drm.is_empty() && opts.greeter.is_none();
    state.listen_x11(session_display);
    if session_display {
        programs::launch::export_default_env();
    }
    // Before anything else starts: a session left locked by a crash stays so.
    match &opts.greeter {
        Some(session) => state.greet(session.clone()),
        None => state.resume_lock(),
    }
    // The system locks the session through logind (lid, idle, loginctl).
    if opts.logind {
        state.listen_logind();
    }

    if opts.open_apps {
        state.open_apps();
    }
    if let Some(view) = &opts.files {
        state.open_files(Some(view));
    }
    if let Some(i) = opts.open_settings {
        state.open_settings_at(i);
    }
    // Settings shows which agent CLIs are ready (the user's desktop does).
    if !opts.agent_desk && opts.greeter.is_none() {
        state.check_assistants();
    }
    state.terminal_fonts_wanted();
    state.speech_page_shown();
    state.settings_pages();
    if let Some(which) = &opts.brain {
        let args = match which.parse::<u64>() {
            Ok(id) => vec!["--session".to_string(), id.to_string()],
            Err(_) => vec!["--new".to_string()],
        };
        state.open_brain(&args);
    }
    if opts.control {
        state.open_control();
    }
    if let Some(view) = &opts.power {
        state.open_power();
        let action = match view.as_str() {
            "restart" => Some(nova_shell_ui::PowerAction::RestartShell),
            "restart-later" => Some(nova_shell_ui::PowerAction::RestartWhenIdle),
            "exit" => Some(nova_shell_ui::PowerAction::ExitToConsole),
            "reboot" => Some(nova_shell_ui::PowerAction::Reboot),
            "poweroff" => Some(nova_shell_ui::PowerAction::PowerOff),
            _ => None,
        };
        if let Some(action) = action {
            state.pick_power(action);
        }
    }
    if opts.polkit_agent {
        state.polkit_agent = session::polkit_agent::start(&state.socket_name);
    }
    // Before the programs: they look for the watcher when they make their icon.
    if opts.tray {
        state.tray_start();
    }
    if opts.media {
        state.media_start();
    }
    // Before the programs: they read where the standard folders are.
    if opts.user_dirs {
        session::user_dirs::set_up();
    }
    if opts.widgets {
        state.spawn(&format!("{} --widgets", nova_launch::sibling("nova-monitor").display()));
    }
    for cmd in &opts.spawn {
        state.spawn(cmd);
    }
    if opts.reopen_claude {
        state.reopen_claude();
    }
    if opts.welcome {
        settings_page::accounts::welcome_at_start(&mut state);
    }
    // The programs the last run of this session had open (`reopen`).
    let (hold, launches) = state.layout.take_reopen();
    state.reopen_start(hold, launches);
    state.refresh_app_look();

    session::startup::phase("loop");
    event_loop.run(None, &mut state, |state| state.after_dispatch())?;
    // A restart: the windows that come back find their places.
    state.save_layout(true);
    state.claude_desks.flush(session::claude_desks::runs_claude);
    fs::disk::flush();
    let restart = state.session.exit_code();
    if let (Some(_), Some(backend)) = (restart, &state.backend) {
        backend.leave_on_screen();
    }
    let agent_folder = state.agent_folder_to_remove();
    // Release the GPU, the seat and the TTY before the caller starts us again.
    drop(state);
    drop(event_loop);
    // Its sockets went with the event loop.
    if let Some(dir) = agent_folder {
        agent::folder::remove(dir);
    }
    if let Some(nested) = nested {
        nested.leave();
    }
    if let Some(code) = restart {
        tracing::info!(code, "restarting NovaOS");
        std::process::exit(code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(words: &[&str]) -> bool {
        parse_from(words.iter().map(|w| w.to_string())).unwrap().machine_session()
    }

    #[test]
    fn only_the_session_on_the_machines_monitors_is_the_machines() {
        assert!(session(&["--backend", "udev"]));
        assert!(!session(&[]), "headless, as the checks run it");
        assert!(!session(&["--backend", "winit"]));
        assert!(!session(&["--backend", "remote"]));
        assert!(!session(&["--drm", "/dev/dri/card9"]), "a check's test monitor");
        assert!(!session(&["--backend", "udev", "--greeter"]), "the login screen");
        assert!(!session(&["--backend", "udev", "--agent-desk"]));
        assert!(!session(&["--backend", "udev", "--stand", "s1"]));
    }

    #[test]
    fn an_after_that_is_no_time_is_an_error_that_names_it() {
        for bad in ["-1", "NaN", "inf", "1e300", "soon"] {
            let args = ["--after", bad].map(String::from);
            let parsed = std::panic::catch_unwind(|| parse_from(args.into_iter()).map(|o| o.after));
            let Ok(Err(err)) = parsed else { panic!("--after {bad}: an error, not a panic or a value: {parsed:?}") };
            assert!(format!("{err:#}").contains("--after"), "--after {bad}: {err:#}");
        }
        let args = ["--after", "0.5"].map(String::from);
        assert_eq!(parse_from(args.into_iter()).unwrap().after, Duration::from_millis(500));
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-agentd`: System Brain's agent service.
//!
//! Runs the users' Claude Code and Codex sessions apart from NovaOS's
//! windows, so a closed window or a restart of NovaOS stops no work: the
//! chat window (or `nova-ctl agent`) attaches, sees the journal and goes on.
//! Run as a systemd user service (`scripts/nova-agentd`). Protocol:
//! `nova_agent::wire`.
//!
//! Four sockets ([`doors`]): the user's, the dispatcher's with its policy,
//! the tasks' to their subtasks with its own ([`subtasks`]), and the host
//! door agents' commands leave their cage by ([`host`]).
//!
//! Threads: the hub's actor owns all state ([`actor`]); the disk writer,
//! the sockets' client threads, one follower per running agent and the
//! memory pressure watcher talk to it by channels; a session's LLM profile
//! is read on a thread of its own when its CLI starts; files given with a
//! message are copied on the client's thread. When nothing
//! happens, every one of them sleeps.

mod account;
mod actor;
mod board_words;
mod brief;
mod cage;
mod cli_dir;
mod clock;
mod clock_zone;
mod companion;
mod secretary;
mod dispatcher;
mod silence;
mod subtasks;
mod doors;
mod files;
mod github;
mod host;
mod hub;
mod installs;
mod projects_watch;
mod settings_watch;
mod journal;
mod login_copy;
mod manager;
mod outgoing;
mod pressure;
mod phone;
mod server;
mod shots;
mod texts;
mod tools;
mod words;

use actor::Msg;
use hub::{Agent, Hub, Ready, Resolver, Starter};
use journal::{Store, Writer};
use nova_agent::{profiles::Profiles, wire, Session};
use std::{
    os::unix::net::UnixStream,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        atomic::{AtomicI32, Ordering},
        mpsc,
    },
    time::Duration,
};

const USAGE: &str = "usage: nova-agentd [--socket PATH] [--state DIR]
       isolated phone: --test-phone-socket PATH --test-phone-registry PATH
       [--test-phone-init yes] [--test-phone-checkpoint PATH] [--test-phone-recover-checkpoint yes]
       nova-agentd cage [COMMAND…]   run a command (a shell) in an agent's cage, here
       nova-agentd texts < REQUEST   print what the dispatcher is told, for evals (texts.rs)
       nova-agentd phone-pair --project NAME… [--say] | phone-devices | phone-revoke DEVICE   phone access (feature phone-owner)";
/// How long the hub may take to write everything down when stopping.
const STOP_WAIT: Duration = Duration::from_secs(15);

fn main() -> ExitCode {
    nova_panic::install_default();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();
    let mut socket = wire::socket_path();
    let mut state = state_dir();
    let (mut explicit_socket, mut explicit_state) = (false, false);
    let (mut phone_socket, mut phone_registry) = (None, None);
    let (mut phone_initialize, mut phone_checkpoint) = (false, None);
    let mut phone_recover = false;
    match std::env::args().nth(1).as_deref() {
        Some("cage") => return cage::try_it(std::env::args().skip(2).collect()),
        Some("texts") => return texts::print(),
        #[cfg(feature = "phone-owner")]
        Some(name @ ("phone-pair" | "phone-devices" | "phone-revoke")) => return phone::command(name, &std::env::args().skip(2).collect::<Vec<_>>()),
        _ => {}
    }
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match (a.as_str(), args.next()) {
            ("--socket", Some(v)) => { socket = v.into(); explicit_socket = true; }
            ("--state", Some(v)) => { state = v.into(); explicit_state = true; }
            ("--test-phone-socket", Some(v)) => phone_socket = Some(PathBuf::from(v)),
            ("--test-phone-registry", Some(v)) => phone_registry = Some(PathBuf::from(v)),
            ("--test-phone-init", Some(v)) if v == "yes" => phone_initialize = true,
            ("--test-phone-recover-checkpoint", Some(v)) if v == "yes" => phone_recover = true,
            ("--test-phone-checkpoint", Some(v)) => phone_checkpoint = Some(PathBuf::from(v)),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    nova_agent::roles::RoleModels::read(&nova_agent::roles::settings_path()).speak();
    let phone = match (phone_socket, phone_registry) {
        (None, None) if !phone_initialize && !phone_recover && phone_checkpoint.is_none() => None,
        (Some(phone_socket), Some(registry)) if explicit_socket && explicit_state && phone_socket != socket => {
            Some(phone::Config { socket: phone_socket, registry, initialize: phone_initialize, checkpoint: phone_checkpoint, recover: phone_recover })
        }
        _ => { eprintln!("test phone requires both phone options and explicit, distinct isolated --socket and --state"); return ExitCode::FAILURE; }
    };
    match run(socket, state, phone) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

fn run(socket: PathBuf, state: PathBuf, phone: Option<phone::Config>) -> Result<(), String> {
    if UnixStream::connect(&socket).is_ok() {
        // Not a failure: the sessions are served. (systemd restarts a
        // failed unit, which would only find it running again.)
        tracing::info!(socket = %socket.display(), "nova-agentd is already running");
        return Ok(());
    }
    // The ACP agents of agents.json join the registry now, on this thread,
    // so the hub's actor never reads the file and the log says at start
    // which agents the service runs.
    nova_agent::providers::acp::registered();
    // NovaOS's skills for the dispatchers' CLIs, written before the hub runs.
    hub::dispatch_skills::unpack();
    let doors = doors::Doors::around(&socket);
    let listener = doors::Doors::bind(&doors.full)?;
    let dispatch_listener = doors::Doors::bind(&doors.dispatch)?;
    let tasks_listener = doors::Doors::bind(&doors.tasks)?;
    let host_listener = doors::Doors::bind(&doors.host)?;
    let (inbox, messages) = mpsc::channel();
    let to_hub = inbox.clone();
    let trouble: journal::Trouble = Box::new(move |path, err| drop(to_hub.send(Msg::Disk(path.to_path_buf(), err.map(|e| e.to_string())))));
    let writer = Writer::start_telling(trouble).map_err(|e| format!("cannot start the disk writer: {e}"))?;
    let store = Store::new(state.clone(), writer).map_err(|e| format!("{}: {e}", state.display()))?;

    let os = OsTools::find(doors.clone());
    let accounts = nova_agent::accounts::Accounts::user();
    // Off the actor: the startup executor, a side agent's thread (`hub::Ready`).
    let ready: Ready = std::sync::Arc::new(move |config, role| {
        os.give(config, role);
        // A subscription of its own, over the agents' usual folder the cage set.
        account::put(config, &accounts)?;
        // The CLI's own files on the environment it starts with: the cage's `HOME`, the account's folder.
        Session::prepare(config).map_err(|e| e.to_string())
    });
    let start: Starter = std::sync::Arc::new(move |config, _role| {
        let (session, events) = Session::start(config, None)?;
        Ok((Box::new(session) as Box<dyn Agent>, events))
    });
    // A session's LLM profile and its key: the keyring is asked when its
    // CLI starts, on a thread of its own (`hub/profile.rs`).
    let profiles = Profiles::user();
    let resolver: Resolver = std::sync::Arc::new(move |name: &str| profiles.endpoint(name));
    let mut hub = Hub::new(store, start, resolver.clone(), inbox.clone());
    hub.set_ready(ready);
    hub.set_serve(hub::serve_by_curl());
    // A talk by voice's quick phrases (`hub/quick`), logged for checking them.
    let voices = hub::CliVoices { resolver, logins: nova_agent::accounts::Accounts::user(), log: Some(hub::QuickLog::at(hub::CliVoices::log_path())) };
    hub.set_quick_voices(std::sync::Arc::new(voices));
    // Watched before the first read: a change by hand right after it is not missed (#1331).
    projects_watch::watch(nova_agent::projects::FileStore::of_user().path().to_path_buf(), inbox.clone());
    hub.set_projects(Box::new(nova_agent::projects::FileStore::of_user()));
    // The projects' boards, beside the sessions (`hub/board`).
    hub.set_boards(Box::new(nova_agent::board::store::FileStore::beside(&state)));
    // The user's consent and the record of their desktop lent to tasks (`hub/user_desk`).
    hub.set_user_desk_record(&state, std::time::Instant::now());
    // Chats on a subscription are named by its CLI's quick model after
    // their first message, where the CLI answers such questions.
    hub.set_naming(hub::Naming::found());
    // The old scheduler's routines become repeating chats (`hub/routines.rs`).
    hub.set_routines(nova_agent::routines::default_path(), std::time::Instant::now());
    // «Задачи на других устройствах»: as set now, then as `settings.json` changes (`hub/remote_keep.rs`).
    let remote_on = settings_watch::watch(nova_agent::roles::settings_path(), inbox.clone());
    hub.set_remote(remote_on, std::time::Instant::now());
    tracing::info!(socket = %socket.display(), state = %state.display(), sessions = hub.list().len(), "nova-agentd is ready");

    // Who each CLI is signed in to: the limits are kept by account.
    hub::ask_accounts(inbox.clone());
    spawn("nova-agentd-hub", move || actor::run(hub, messages))?;
    if let Some(config) = phone { phone::serve(config, inbox.clone(), state.clone())?; }
    #[cfg(feature = "phone-owner")]
    phone::start_owner(inbox.clone(), state.clone());
    let to_hub = inbox.clone();
    pressure::watch(move || to_hub.send(Msg::Pressure).is_ok());
    let to_hub = inbox.clone();
    clock::watch(move || to_hub.send(Msg::Clock).is_ok());
    // A new time zone moves «09:00» as a jump of the clock does (#1754).
    let to_hub = inbox.clone();
    clock_zone::watch(clock_zone::LOCALTIME.into(), move || to_hub.send(Msg::Clock).is_ok());
    // Skills and plugins put where Claude Code loads them past «Настроить».
    installs::watch(nova_paths::xdg::home().join(".claude"), inbox.clone());
    let (to_hub, state_dir) = (inbox.clone(), state.clone());
    spawn("nova-agentd-socket", move || server::serve(listener, doors::Door::Full, to_hub, state_dir))?;
    let (to_hub, state_dir) = (inbox.clone(), state.clone());
    spawn("nova-agentd-dispatch", move || server::serve(dispatch_listener, doors::Door::Dispatcher, to_hub, state_dir))?;
    let to_hub = inbox.clone();
    spawn("nova-agentd-tasks", move || server::serve(tasks_listener, doors::Door::Task, to_hub, state))?;
    let to_hub = inbox.clone();
    let runner: std::sync::Arc<dyn host::run::Runner> = std::sync::Arc::new(host::run::Host::new());
    spawn("nova-agentd-host", move || host::serve(host_listener, to_hub, runner))?;

    wait_for_stop();
    let (done, stopped) = mpsc::channel();
    if inbox.send(Msg::Stop(done)).is_ok() && stopped.recv_timeout(STOP_WAIT).is_err() {
        tracing::warn!("the hub did not finish writing in time");
    }
    doors.remove();
    tracing::info!("nova-agentd stopped");
    Ok(())
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new().name(name.into()).spawn(f).map(drop).map_err(|e| format!("cannot start {name}: {e}"))
}

/// Block until SIGTERM or SIGINT: systemd stops the service with SIGTERM.
fn wait_for_stop() {
    /// The pipe the signal handler writes to; the main thread waits on it.
    static WAKE: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn on_signal(_: libc::c_int) {
        // SAFETY: write(2) is async-signal-safe and WAKE is a valid pipe
        // end, set before the handler is installed.
        unsafe { libc::write(WAKE.load(Ordering::Relaxed), b"x".as_ptr().cast(), 1) };
    }
    let Some(fds) = wake_pipe() else {
        tracing::warn!("cannot wait for signals; stop the service with SIGKILL");
        loop {
            std::thread::park();
        }
    };
    // SAFETY: plain libc calls with valid pointers.
    unsafe {
        WAKE.store(fds[1], Ordering::Relaxed);
        let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
        let mut byte = 0u8;
        while libc::read(fds[0], (&mut byte as *mut u8).cast(), 1) < 0 {}
    }
}

/// The pipe `wait_for_stop` sleeps on. Close-on-exec: every child (agent CLIs, the phone relay's cage) would inherit
/// it otherwise, and the relay refuses to start with an undeclared descriptor (#1885: «phone access stopped
/// listening» 3 ms after bind).
fn wake_pipe() -> Option<[libc::c_int; 2]> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: pipe2 with a valid pointer to two ints.
    (unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } == 0).then_some(fds)
}

/// What every agent gets from NovaOS: its tools (`nova-mcp`), root through
/// `nova-sudo` (as `sudo`, first in its `PATH`), `systemctl`, `systemd-run`
/// and `busctl --user` through `nova-host` (in the same folder) and a word about where it works; the
/// dispatcher gets its own tools and words instead ([`dispatcher`]). The
/// programs are looked for next to this one.
struct OsTools {
    mcp: Option<PathBuf>,
    sudo: Option<PathBuf>,
    host: Option<PathBuf>,
    /// Where agents are caged; `None`: they run uncaged ([`cage`]).
    place: Option<nova_cage::Place>,
    /// GitHub for caged agents ([`github`]).
    github: github::Github,
    /// This service's sockets: caged agents reach their doors.
    doors: doors::Doors,
    instructions: String,
    /// NovaOS tools that only look: agents use them without asking.
    read_only: tools::ReadOnly,
    dispatch: dispatcher::Dispatch,
    /// A task's tools to start subtasks, when it may ([`subtasks`]).
    subtasks: subtasks::Subtasks,
}

impl OsTools {
    /// `doors`: where this service listens; the dispatcher's tools use its door.
    fn find(doors: doors::Doors) -> OsTools {
        let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
        let found = |name: &str| Some(dir.join(name)).filter(|p| p.is_file());
        let (mcp, sudo, host) = (found("nova-mcp"), found(nova_root::SUDO), found(nova_host::CLIENT));
        if mcp.is_none() || sudo.is_none() || host.is_none() {
            tracing::warn!(dir = %dir.display(), "nova-mcp, nova-sudo or nova-host is not built next to nova-agentd: agents go without NovaOS tools, sudo or systemctl --user and the like");
        }
        let read_only = mcp.as_deref().map(tools::ReadOnly::ask).unwrap_or_default();
        let dispatch = dispatcher::Dispatch::find(&dir, doors.dispatch.clone());
        let subtasks = subtasks::Subtasks::find(&dir, doors.tasks.clone());
        let place = cage::place().inspect_err(|why| tracing::warn!(%why, "agents run uncaged")).ok();
        let github = github::Github::start();
        OsTools { instructions: instructions(sudo.is_some(), mcp.is_some()), mcp, sudo, host, place, github, doors, read_only, dispatch, subtasks }
    }

    fn give(&self, config: &mut nova_agent::Config, role: wire::Role) {
        // Full access (Settings → Помощник, `nova_root::full`): no cage,
        // and sudo asks nothing. Looked at each start, so turning it on or
        // off reaches each agent from its next start.
        let full = nova_root::full::on();
        let place = self.place.as_ref().filter(|_| !full);
        // On another computer nothing of this one reaches the agent: not
        // NovaOS's tools, its sudo, its sockets nor its cage.
        if let Some(r) = config.cwd.to_str().and_then(nova_agent::remote::of) {
            config.instructions = Some(on_host_told(r.host, config.manner.take(), config.instructions.take()));
            return;
        }
        if role == wire::Role::Dispatcher {
            // Where NovaOS's control socket is, for its desktop tools (`nova-system`).
            for key in ["XDG_RUNTIME_DIR", "NOVA_COMP_SOCKET"] {
                if let Ok(value) = std::env::var(key) {
                    config.env.push((key.into(), value));
                }
            }
            self.dispatch.give(config, &machine());
            // With hands («Без вопросов») and no cage: sudo as any agent's, through the broker.
            if full && !config.read_only {
                self.sudo_first(config);
                if self.sudo.is_some() {
                    config.instructions = Some(with_more(config.instructions.take().unwrap_or_default(), Some(FULL_ACCESS.trim().into())));
                }
            }
            cage::put(config, role, place, &self.doors);
            return;
        }
        // A chat's voice: no NovaOS tools nor sudo, its chat by the tasks' door.
        if role == wire::Role::Companion {
            companion::give(&self.subtasks, config, companion::chat_of(config).unwrap_or_default());
            cage::put(config, role, place, &self.doors);
            return;
        }
        if let Some(mcp) = &self.mcp {
            config.mcp.push(("nova".into(), mcp.clone()));
            config.allowed.extend(self.read_only.names().into_iter().map(|t| ("nova".to_string(), t)));
            // A note in the taste notebook writes nowhere else: asked about, every reaction would stop for a click.
            config.allowed.push(("nova".into(), NOTE_TASTE.into()));
        }
        self.sudo_first(config);
        // Where NovaOS's control socket is, for the tools (Codex starts MCP
        // servers with a bare environment).
        for key in ["XDG_RUNTIME_DIR", "NOVA_COMP_SOCKET"] {
            if let Ok(value) = std::env::var(key) {
                config.env.push((key.into(), value));
            }
        }
        let mut instructions = self.instructions.clone();
        if full && self.sudo.is_some() {
            instructions.push_str(FULL_ACCESS);
        }
        // The taste notebook as it is now: a note made in one chat reaches the next one started.
        instructions.push_str(&taste_told(self.mcp.is_some()));
        config.instructions = Some(with_more(instructions, config.instructions.take()));
        self.subtasks.give(config);
        // Caged last: its sockets take the place of the user's. The cage
        // keeps the keyring out, so GitHub comes as a token, if chosen.
        if place.is_some() {
            self.github.give(&mut config.env);
            // Out of the cage by the host door; uncaged, systemctl and the like are the real ones.
            config.env.push((nova_host::SOCKET_VAR.into(), self.doors.host.to_string_lossy().into_owned()));
        }
        cage::put(config, role, place, &self.doors);
    }

    /// `sudo` is nova-sudo, first on the agent's `PATH`: made again for
    /// each agent, in case the runtime folder was emptied meanwhile.
    fn sudo_first(&self, config: &mut nova_agent::Config) {
        match self.sudo.as_deref().map(nova_root::shim_dir) {
            Some(Ok(shim)) => {
                if let Some(host) = &self.host {
                    cage::shims(&shim, host);
                }
                config.env.push(("PATH".into(), first_in_path(&shim, std::env::var_os("PATH")).to_string_lossy().into_owned()));
            }
            Some(Err(err)) => tracing::warn!(%err, "no sudo for the agent"),
            None => {}
        }
    }
}

/// NovaOS's own instructions, then those the agent already has (its
/// project's: `hub::dispatch::configure`).
pub fn with_more(ours: String, more: Option<String>) -> String {
    match more.filter(|m| !m.trim().is_empty()) {
        Some(more) => format!("{ours}\n\n{more}"),
        None => ours,
    }
}

/// `nova-mcp`'s tool that writes the taste notebook ([`nova_agent::taste`]).
const NOTE_TASTE: &str = "note_taste";

/// What an agent is told of reactions and the taste notebook, its newest
/// notes among it; `tool`: it has `note_taste`.
fn taste_told(tool: bool) -> String {
    let dir = nova_agent::taste::dir();
    let index = nova_agent::taste::index_in(&dir, nova_agent::taste::MOST_TOLD);
    nova_agent::taste::instructions(&dir, index.as_deref(), tool)
}

/// What an agent hears with full access on: the machine is its to manage.
const FULL_ACCESS: &str = " The user turned on full access («Полный доступ»): you run outside any sandbox, and `sudo …` \
    runs as root at once, with no dialog and no password (`sudo -n` works too). This machine is meant for you to manage: \
    when the user asks for a change to the system, make it yourself with sudo instead of asking them to run commands.";

/// What an agent on another computer is told: where it is, and that
/// NovaOS's desktop is not there.
/// What an agent on another computer is told: no rules of ours go there, so a chosen manner goes ahead of
/// what it already has (its project's, the user's), each once.
fn on_host_told(host: &str, manner: Option<String>, more: Option<String>) -> String {
    let (rules, more) = match manner {
        Some(manner) => (on_host(host, true), Some(with_more(manner, more))),
        None => (on_host(host, false), more),
    };
    with_more(rules, more)
}

/// The rules on another computer; with a chosen manner they say nothing of style (`nova_agent::soul`), it is the manner's.
fn on_host(host: &str, chosen: bool) -> String {
    format!(
        "You are System Brain, the assistant of NovaOS, a graphical desktop for Ubuntu. The user talks to you in the NovaOS \
         chat window («Помощник») on their own computer, but you run on another computer, `{host}`, over SSH: your commands, \
         files and git are that computer's. NovaOS's tools (windows, Settings) are not there. {style}answer \
         in the user's language.{rule}",
        style = if chosen { "" } else { "Keep answers short and " },
        rule = outgoing::RULE
    )
}

/// `PATH` with `dir` first, the rest as it was.
fn first_in_path(dir: &Path, path: Option<OsString>) -> OsString {
    let rest: Vec<PathBuf> = path.as_deref().map(|p| std::env::split_paths(p).filter(|d| d != dir).collect()).unwrap_or_default();
    std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(rest)).unwrap_or_else(|_| dir.as_os_str().to_owned())
}

/// «This machine: host, OS, user name.»
pub(crate) fn machine() -> String {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
        .unwrap_or_else(|| "Linux".into());
    let user = std::env::var("USER").unwrap_or_default();
    format!("This machine: {host}, {os}, user {user}.")
}

/// What the agent is told about NovaOS and this machine.
fn instructions(sudo: bool, tools: bool) -> String {
    let machine = machine();
    let mut text = format!(
        "You are System Brain, the assistant built into NovaOS, a graphical desktop for Ubuntu. \
         The user talks to you in the NovaOS chat window («Помощник»), not in a terminal: keep answers short \
         and answer in the user's language. \
         {machine} You may manage it for the user: install and set up software, \
         services and containers, look at logs, load and disks, and work on the user's projects in ~/projects."
    );
    text.push_str(CHAT);
    text.push_str(REPEAT);
    text.push_str(outgoing::RULE);
    if sudo {
        text.push_str(
            " For anything that needs root, run plain `sudo …`: NovaOS asks the user in its own dialog, \
             which shows the whole command, and the password never reaches you, so never ask for it in chat. \
             If sudo is refused, the user said no: say so and do not retry on your own.",
        );
    }
    if tools {
        text.push_str(
            " Use the `nova` MCP tools to work with the NovaOS desktop; their descriptions say what each one does. \
             With them you can see the screen, manage windows, apps and desktops, change the look and the system \
             settings (theme, dock, volume, night mode, pointer speed, layouts…), and drive the mouse and keyboard \
             the way a person does. To test an app, or for any work that needs the mouse and keyboard for more than \
             a moment, first open your own desktop with desk_open («Стол агента», a NovaOS in a window): the tools then \
             act there. It opens on the testing workspace configured in System Brain, without switching the user; \
             tell them they can switch to that workspace to watch. test_start also selects the agent desktop automatically. \
             Checks and tests, a «live» check of the installed NovaOS too, go there by default; on the user's own desktop \
             only when the user asked for that themself. \
             A screenshot you take shows in this chat as a picture under its caption, for the user to see how the work \
             goes and mark up what is wrong: when you check your work, take one with a caption at each step that matters \
             and one at the end, not the same view again. \
             desk_use(\"user\") is only for what the user asked you to do or check on their own desktop: say why, and \
             NovaOS asks them in its own window before the tools move (a lease from your dispatcher lets it through).",
        );
    }
    text
}

/// What the chat window draws, so answers use it: the Markdown, the
/// highlighting, the pictures and previews (`docs/SYSTEM-BRAIN.md`).
const CHAT: &str = " The chat renders GitHub Markdown: headings, bold and italic, links, nested and task lists, quotes and tables; \
    absolute paths and addresses in the text are clickable (`path:line` opens the editor there). \
    Code blocks with a language are highlighted. An ```svg block is drawn inline as a picture on a white card: \
    use it for charts and diagrams, self-contained (no scripts, no external files or fonts). \
    ```html and ```mermaid blocks get a preview button that opens them in the browser. \
    For structured answers prefer a table or a short list over long prose.";

/// How a chat repeats: by NovaOS — the chat itself with `repeat_me` when
/// it has the tool and the user asks, else the user in the chat's header —
/// not by the CLI's own schedulers, which end with the conversation's
/// process (issue #809).
const REPEAT: &str = " When the user wants this work done again on a schedule («каждую пятницу», «каждое утро», «раз в час»), \
    do not schedule it yourself with the CLI's own tools (CronCreate, ScheduleWakeup, /loop and the like): they live only \
    while this conversation's process runs and are gone within days. NovaOS repeats a chat itself, telling it its task again \
    in this same chat. If you have the `subtasks` tool repeat_me, set it with that (every, at, weekday, hours, and the prompt: \
    the user's request restated complete), only when the user asks for it, and tell them it is under «Повторять» in this chat's \
    header. Otherwise ask the user to press «Повторять» in this chat's header and choose how often (every hour, every day, \
    weekdays, once a week on a day they pick, nonstop), the time and the hours there; each run is then told the chat's first message again.";

/// `$XDG_STATE_HOME/nova/agents`.
fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("nova")
        .join("agents")
}

#[cfg(test)]
mod dispatcher_built_in_tests;

#[cfg(test)]
mod tests {

    #[test]
    fn the_stop_pipe_is_not_inherited_by_children() {
        let fds = wake_pipe().unwrap();
        for fd in fds {
            // SAFETY: F_GETFD on a descriptor just made.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            assert!(flags & libc::FD_CLOEXEC != 0, "fd {fd} would reach every child, the relay's cage too (#1885)");
            // SAFETY: closing it.
            unsafe { libc::close(fd) };
        }
    }

    use super::*;

    #[test]
    fn the_agent_is_told_what_the_chat_draws() {
        let text = instructions(false, false);
        for what in ["GitHub Markdown", "tables", "```svg", "```mermaid", "prefer a table"] {
            assert!(text.contains(what), "{what}");
        }
        assert!(!text.contains("sudo") && instructions(true, false).contains("plain `sudo …`"));
    }

    #[test]
    fn a_chat_is_told_to_repeat_by_novaos_not_by_the_clis_cron() {
        let text = instructions(false, false);
        for what in ["CronCreate", "«Повторять» in this chat's header", "once a week", "repeat_me"] {
            assert!(text.contains(what), "{what}");
        }
    }

    #[test]
    fn on_another_computer_a_chosen_manner_keeps_what_the_agent_has() {
        let (host, plain) = (on_host("box", true), on_host("box", false));
        assert!(!host.contains("short") && plain.contains("Keep answers short"), "a chosen manner is the one style: {host}");
        for text in [&host, &plain] {
            assert!(text.contains("`box`") && text.contains("in the user's language") && text.contains(outgoing::RULE));
        }
        let with = on_host_told("box", Some("MANNER".into()), Some("PROJECT".into()));
        assert_eq!(with, format!("{host}\n\nMANNER\n\nPROJECT"), "host, manner, project — each once");
        let off = on_host_told("box", None, Some("PROJECT".into()));
        assert_eq!(off, format!("{plain}\n\nPROJECT"));
        assert_eq!(on_host_told("box", Some("MANNER".into()), None), format!("{host}\n\nMANNER"));
        assert_eq!(on_host_told("box", None, None), plain);
    }

    #[test]
    fn every_chat_and_one_on_another_computer_sends_for_the_user_only_after_a_yes_to_the_text() {
        for text in [instructions(false, false), instructions(true, true), on_host("box", false), on_host("box", true)] {
            assert!(text.contains(outgoing::RULE), "{text}");
        }
    }

    #[test]
    fn a_projects_words_come_after_novaos_own() {
        assert_eq!(with_more("NovaOS.".into(), Some("Project «x».".into())), "NovaOS.\n\nProject «x».");
        assert_eq!(with_more("NovaOS.".into(), Some(" ".into())), "NovaOS.");
        assert_eq!(with_more("NovaOS.".into(), None), "NovaOS.");
    }

    #[test]
    fn sudo_comes_first_in_the_path() {
        let shim = Path::new("/run/user/1000/nova/sudo");
        assert_eq!(first_in_path(shim, Some("/usr/bin:/bin".into())), "/run/user/1000/nova/sudo:/usr/bin:/bin");
        assert_eq!(first_in_path(shim, Some("/run/user/1000/nova/sudo:/usr/bin".into())), "/run/user/1000/nova/sudo:/usr/bin", "once is enough");
        assert_eq!(first_in_path(shim, None), "/run/user/1000/nova/sudo");
    }
}

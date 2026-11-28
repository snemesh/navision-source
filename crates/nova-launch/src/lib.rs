// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Launching apps so that they outlive whoever started them.
//!
//! A restart of NovaOS must not take running work with it (an agent in a
//! terminal, a build), and an app closing or crashing must not take what it
//! opened with it (an editor started from Files). Three things make that
//! possible:
//! - every app gets its own systemd scope and session, so neither a service
//!   stop, a hang-up on the TTY nor the end of its starter reaches it, and it
//!   has no controlling terminal: a background process group on the console
//!   NovaOS runs on would be stopped by the kernel (SIGTTOU) the moment the
//!   app touched the terminal, as Electron apps do on start;
//! - the Wayland socket keeps one name across restarts, so programs that were
//!   started earlier still find the desktop under the same `WAYLAND_DISPLAY`;
//! - terminals keep their programs in nova-keeper sessions (`scripts/nova-term`); the
//!   window only shows a session and can be reopened after a restart.
//!
//! The compositor starts apps from the dock and the shortcuts; NovaOS's own
//! apps (Files, Помощник) start the files they open the same way, through
//! `nova-open` ([`open`]), which opens text in NovaOS's editor and starts
//! terminal programs in a terminal.

pub mod assoc;
mod beside;
pub mod link;
pub mod open;
mod reap;
mod scope;
pub mod stages;
#[cfg(target_os = "linux")] // inotify: the launch card is NovaOS's, on Linux
pub mod tee;
mod toolkit;

pub use beside::beside;
pub use reap::pidfd;
pub use toolkit::{default_env, A11Y_ENV, NATIVE_ENV, SCALE_ENV, SESSION_TYPE};

use std::{
    ffi::{OsStr, OsString},
    io,
    os::{fd::OwnedFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

/// The terminal command line of the desktop, set by the compositor for every
/// app it starts (`--terminal`), so apps open terminals the way the dock does.
pub const TERMINAL_ENV: &str = "NOVA_TERMINAL";

/// The X display of the compositor's Xwayland (`:N`), once it listens, and
/// the Xauthority file with its cookie.
static X_DISPLAY: OnceLock<(String, PathBuf)> = OnceLock::new();

/// The compositor listens for X11 apps on `display`, which lets in only
/// clients with the cookie in `xauthority`: every app it starts gets them
/// as `DISPLAY` and `XAUTHORITY`.
pub fn set_x_display(display: String, xauthority: PathBuf) {
    let _ = X_DISPLAY.set((display, xauthority));
}

/// What an app is started with besides its command line.
#[derive(Debug, Clone, Copy, Default)]
pub struct Env<'a> {
    /// `WAYLAND_DISPLAY` for the app; `None` keeps the starter's own.
    /// `DISPLAY` follows it: the compositor's X display ([`set_x_display`])
    /// or none, as a `DISPLAY` the compositor inherited (nested in another
    /// desktop) belongs elsewhere; with `None`, a NovaOS app passes on the
    /// one the compositor gave it.
    pub socket: Option<&'a OsStr>,
    /// The desktop it was launched on (from 1), as `NOVA_WORKSPACE`; `None`
    /// keeps the starter's own.
    pub workspace: Option<usize>,
    /// An xdg-activation token that lets the app focus its window.
    pub activation: Option<&'a str>,
}

/// Start `cmd` (split into [`words`]) detached from the compositor's
/// lifetime; failures are logged. `workspace` (from 1) is the desktop it was
/// launched on.
pub fn spawn(cmd: &str, socket: &OsStr, workspace: usize, activation: Option<&str>) {
    spawn_argv(&words(cmd), socket, workspace, activation);
}

/// A command line split into its words as a shell splits it, without
/// running a shell: at spaces, but `'…'` and `"…"` keep a word together and
/// `\` takes the next character as it is (in `"…"` only `$`, `` ` ``, `"`, `\`
/// and a newline; before another, it stays). A program in a folder whose name
/// has spaces is written `'/home/me/my builds/nova-term' --restore`; a line
/// without quotes splits as it always did.
pub fn words(cmd: &str) -> Vec<String> {
    let (mut out, mut word, mut quote, mut started) = (Vec::new(), String::new(), None, false);
    let mut chars = cmd.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, '\'') | (None, '"') => (quote, started) = (Some(c), true),
            (Some(q), c) if c == q => quote = None,
            (None, '\\') => {
                word.extend(chars.next());
                started = true;
            }
            // In double quotes `\` escapes only `$`, `` ` ``, `"`, `\` and a newline.
            (Some('"'), '\\') => match chars.clone().next() {
                Some(n @ ('$' | '`' | '"' | '\\' | '\n')) => {
                    word.push(n);
                    chars.next();
                }
                _ => word.push('\\'),
            },
            (_, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// [`spawn`] for arguments that are already split (they may hold spaces).
pub fn spawn_argv<S: AsRef<OsStr>>(args: &[S], socket: &OsStr, workspace: usize, activation: Option<&str>) {
    let cmd = args.iter().map(|a| a.as_ref().to_string_lossy()).collect::<Vec<_>>().join(" ");
    match launch(args, &Env { socket: Some(socket), workspace: Some(workspace), activation }) {
        Ok(pid) => tracing::info!(pid, %cmd, "spawned client"),
        Err(err) => tracing::warn!(%err, %cmd, "cannot spawn client"),
    }
}

/// Start `args` in a scope and session of its own; returns its pid.
/// Without a program there is nothing to start: an error.
pub fn launch<S: AsRef<OsStr>>(args: &[S], env: &Env) -> io::Result<u32> {
    // systemd-run execs the app in place, so the child stays ours: reap it.
    spawn_reaped(&mut command(args, env, true)?)
}

/// When an app gets its systemd scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Before it starts: `systemd-run --scope` makes the scope, then execs
    /// it. Whatever it starts is in the scope too, at once (a browser's
    /// helpers); the app starts milliseconds later.
    Before,
    /// Right after it starts ([`scope`]): no wait before the app runs, but
    /// a process it started before the move stays outside. For NovaOS's
    /// own apps, which start nothing while they come up.
    After,
}

/// [`launch`] with its scope made `when` asked, and a descriptor that turns
/// readable when the app exits (its pidfd, opened before the reaper can take
/// the child, so the pid is still this app's); `None` without pidfds (a
/// kernel before 5.3).
pub fn launch_watched<S: AsRef<OsStr>>(args: &[S], env: &Env, when: Scope) -> io::Result<(u32, Option<OwnedFd>)> {
    let after = when == Scope::After && scope::available();
    let child = command(args, env, !after)?.spawn()?;
    let pid = child.id();
    let exit = reap::pidfd(pid).ok();
    reap::reap(child);
    if after {
        let prog = args.first().map(|p| Path::new(p.as_ref()).file_name().unwrap_or(p.as_ref()).to_string_lossy().into_owned()).unwrap_or_default();
        scope::adopt(pid, &prog);
    }
    Ok((pid, exit))
}

/// [`launch`] behind `tee` (`nova-launch-tee`, [`tee`]), which passes the
/// app's output on and logs it to `log`: the app's pid (the tee's: the app
/// is its child, in the same scope), a descriptor that turns readable when
/// it exits, and the read end of the pipe the tee tells the start's
/// [`stages::Progress`] and the app's exit on ([`stages::Event`]).
pub fn launch_teed<S: AsRef<OsStr>>(args: &[S], env: &Env, tee: &Path, log: &Path) -> io::Result<(u32, Option<OwnedFd>, OwnedFd)> {
    let name = args.first().map(|a| a.as_ref().to_owned()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty command"))?;
    let (events, to_us) = io::pipe()?;
    let mut wrapped: Vec<OsString> = vec![tee.into(), log.into(), "--".into()];
    wrapped.extend(args.iter().map(|a| a.as_ref().to_owned()));
    let mut command = command_as(&wrapped, env, true, &name)?;
    command.stdout(to_us);
    let child = command.spawn()?;
    // Our copy of the write end goes: the pipe ends when the tee does.
    drop(command);
    let pid = child.id();
    let exit = reap::pidfd(pid).ok();
    reap::reap(child);
    Ok((pid, exit, events.into()))
}

/// The command that starts `args` in a session of its own, and in a scope
/// of its own made first when `scoped` (and the user's systemd is there).
fn command<S: AsRef<OsStr>>(args: &[S], env: &Env, scoped: bool) -> io::Result<Command> {
    let name = args.first().map_or(OsStr::new(""), |a| a.as_ref());
    command_as(args, env, scoped, name)
}

/// [`command`] with its scope described as `name`'s.
fn command_as<S: AsRef<OsStr>>(args: &[S], env: &Env, scoped: bool, name: &OsStr) -> io::Result<Command> {
    let Some((prog, rest)) = args.split_first() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty command"));
    };
    let prog = prog.as_ref();
    let mut command = if scoped && user_systemd() {
        let mut c = Command::new("systemd-run");
        c.args(["--user", "--scope", "--collect", "--quiet"])
            .arg(format!("--description=NovaOS app: {}", name.to_string_lossy()))
            .arg("--")
            .arg(prog);
        c
    } else {
        Command::new(prog)
    };
    command.args(rest);
    // A connected Wayland fd is a one-use input to the current process,
    // never an inherited connection for the apps it starts. Remove it on
    // the child command, without mutating the multithreaded parent's env.
    command.env_remove("WAYLAND_SOCKET");
    detach(&mut command);
    if let Some(socket) = env.socket {
        command.env("WAYLAND_DISPLAY", socket);
    }
    set_x_env(&mut command, env);
    if let Some(workspace) = env.workspace {
        command.env("NOVA_WORKSPACE", workspace.to_string());
    }
    set_activation(&mut command, env.activation);
    toolkit::set_session_type(&mut command, env.socket.is_some());
    toolkit::set_default_env(&mut command);
    Ok(command)
}

/// The app reads nothing from its starter and starts a session of its own
/// (which is also a process group of its own), without a controlling terminal.
fn detach(command: &mut Command) {
    command.stdin(Stdio::null());
    // SAFETY: setsid is async-signal-safe and touches no memory of the parent.
    unsafe {
        command.pre_exec(|| if libc::setsid() < 0 { Err(io::Error::last_os_error()) } else { Ok(()) });
    }
}

/// `DISPLAY` and `XAUTHORITY` for the app (see [`Env::socket`]).
fn set_x_env(command: &mut Command, env: &Env) {
    match (X_DISPLAY.get(), env.socket) {
        (Some((display, xauthority)), _) => {
            command.env("DISPLAY", display).env("XAUTHORITY", xauthority);
        }
        (None, Some(_)) => {
            command.env_remove("DISPLAY").env_remove("XAUTHORITY");
        }
        (None, None) => {}
    }
}

/// Hand the app its activation token under both names apps read (GTK, Qt
/// and Chrome take `XDG_ACTIVATION_TOKEN`, older toolkits `DESKTOP_STARTUP_ID`).
/// Without one, a token the starter itself may have inherited is not passed on.
fn set_activation(command: &mut Command, token: Option<&str>) {
    for var in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        match token {
            Some(token) => command.env(var, token),
            None => command.env_remove(var),
        };
    }
}

/// Start `command` and have it reaped once it exits ([`reap`]), so it
/// never lingers as a zombie. Returns its pid.
pub fn spawn_reaped(command: &mut Command) -> io::Result<u32> {
    let child = command.spawn()?;
    let pid = child.id();
    reap::reap(child);
    Ok(pid)
}

/// The user's systemd instance is running and can host app scopes.
/// Looked at once: every launch asked the disk again, on the caller's
/// thread (the compositor's main one). [`warm`] answers it off that thread.
fn user_systemd() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let bus = std::env::var_os("XDG_RUNTIME_DIR").map(|d| Path::new(&d).join("systemd/private"));
        bus.is_some_and(|p| p.exists()) && in_path("systemd-run")
    })
}

/// Look up now, on a thread of its own, what each launch needs to know
/// about the system, so the first launch does not wait on the disk.
pub fn warm() {
    if let Err(err) = std::thread::Builder::new().name("nova-launch-warm".into()).spawn(|| {
        scope::available();
    }) {
        tracing::debug!(%err, "launch facts are looked up on first use");
    }
}

/// Whether the program a `.desktop` file's `TryExec=` names is installed:
/// an executable file at that path, or of that name in a folder of `PATH`.
/// The Desktop Entry spec ignores an entry whose `TryExec=` is not (an
/// app removed, its `.desktop` file left behind). Blocks: it looks.
pub(crate) fn try_exec_found(prog: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let runs = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if prog.contains('/') {
        return runs(Path::new(prog));
    }
    !prog.is_empty() && std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| runs(&d.join(prog))))
}

/// Whether a program of this name is in a folder of `PATH`.
pub fn in_path(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(prog).is_file()))
}

/// A NovaOS program installed next to the running one (a build's
/// `target/release`, the installed release's `current`: [`fn@beside`]), else
/// its bare name for a `PATH` lookup.
pub fn sibling(name: &str) -> PathBuf {
    beside(name).unwrap_or_else(|| PathBuf::from(name))
}

// Paths go to helpers as they are, byte for byte: a file name need not be
// UTF-8, and a lossy copy names a file that does not exist.

/// Open `path` with the default application: through `nova-open` beside
/// this program ([`open`]: terminal programs in the terminal), else
/// `xdg-open`.
pub fn open_argv(path: &Path) -> Vec<OsString> {
    let helper = sibling("nova-open");
    let opener: OsString = if helper.is_absolute() { helper.into() } else { "xdg-open".into() };
    vec![opener, undashed(path)]
}

/// Open `path` at `line` in an editor that only shows it (a script too):
/// through `nova-open --line` beside this program (NovaOS's editor, or the
/// terminal editor the user chose), else the terminal's editor
/// ([`edit_at_argv`]), else the default program.
pub fn open_at_argv(path: &Path, line: u32, terminal: &str) -> Vec<OsString> {
    let helper = sibling("nova-open");
    if helper.is_absolute() {
        return vec![helper.into(), "--line".into(), line.to_string().into(), "--".into(), path.into()];
    }
    edit_at_argv(terminal, path, line).unwrap_or_else(|| open_argv(path))
}

/// The desktop's terminal command line ([`TERMINAL_ENV`]), else `foot`, the
/// compositor's own default.
pub fn terminal() -> String {
    std::env::var(TERMINAL_ENV).ok().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "foot".into())
}

/// The terminal command ([`words`]), then an editor on `path` (no word
/// splitting of the path: names may have spaces; a relative name that starts
/// with `-` goes as `./-name`, never as an option of the editor). None when
/// the terminal command is empty.
pub fn edit_argv(terminal: &str, path: &Path) -> Option<Vec<OsString>> {
    let mut args: Vec<OsString> = words(terminal).into_iter().map(OsString::from).collect();
    if args.is_empty() {
        return None;
    }
    args.extend(["sh", "-c", "exec ${EDITOR:-nano} \"$0\""].map(OsString::from));
    args.push(undashed(path));
    Some(args)
}

/// [`edit_argv`] at `line` (`$EDITOR +N`, which nano, vim and emacs take).
pub fn edit_at_argv(terminal: &str, path: &Path, line: u32) -> Option<Vec<OsString>> {
    let mut args: Vec<OsString> = words(terminal).into_iter().map(OsString::from).collect();
    if args.is_empty() {
        return None;
    }
    args.extend(["sh", "-c", "exec ${EDITOR:-nano} +\"$1\" \"$0\""].map(OsString::from));
    args.push(undashed(path));
    args.push(line.to_string().into());
    Some(args)
}

/// `path` as an argument that never reads as an option: `-x` goes as `./-x`.
pub fn undashed(path: &Path) -> OsString {
    let dashed = path.as_os_str().as_encoded_bytes().first() == Some(&b'-');
    if dashed { Path::new(".").join(path).into() } else { path.into() }
}

/// The terminal command ([`words`]), then the user's shell in `dir`: the
/// folder goes as an argument of its own, byte for byte (no word splitting,
/// and `cd --` never takes a name that starts with `-` for an option).
/// NovaOS's `nova-term` gets the folder (`--cwd`) and no command, so the
/// shell is its own, with the prompt, history and title of a Dock terminal
/// (#762); another terminal runs `sh` that goes there and starts `$SHELL`.
/// None when the terminal command is empty.
pub fn shell_argv(terminal: &str, dir: &Path) -> Option<Vec<OsString>> {
    let mut args: Vec<OsString> = words(terminal).into_iter().map(OsString::from).collect();
    let ours = Path::new(args.first()?).file_name().is_some_and(|n| n == "nova-term");
    if ours {
        args.extend(["--cwd".into(), dir.into()]);
        return Some(args);
    }
    args.extend(["sh", "-c", "cd -- \"$0\" && exec \"${SHELL:-sh}\""].map(OsString::from));
    args.push(dir.into());
    Some(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::ffi::OsStrExt};

    #[test]
    fn command_lines_split_as_a_shell_splits_them() {
        assert_eq!(words("foot  --server"), ["foot", "--server"], "no quotes: as before");
        assert_eq!(words("'/home/me/my builds/nova-term' --restore"), ["/home/me/my builds/nova-term", "--restore"]);
        assert_eq!(words(r#"sh -c "echo a b" x\ y ''"#), ["sh", "-c", "echo a b", "x y", ""]);
        assert!(words("   ").is_empty());
        // As scripts/nova-session quotes a path (`q`), a quote in it included.
        assert_eq!(words(r"'/home/me/my builds/it'\''s' --restore"), ["/home/me/my builds/it's", "--restore"]);
    }

    /// In double quotes `\` stays before an ordinary character, as in a shell.
    #[test]
    fn a_backslash_in_double_quotes_escapes_only_what_a_shell_escapes() {
        assert_eq!(words(r#"wine "C:\Games\x.exe""#), ["wine", r"C:\Games\x.exe"]);
        assert_eq!(words(r#""a\"b\\c\$d""#), [r#"a"b\c$d"#]);
    }

    #[test]
    fn an_editor_never_takes_a_file_for_an_option() {
        let argv = edit_argv("'/opt/my term/foot'", Path::new("-rf")).unwrap();
        assert_eq!(argv.first().map(|a| a.to_str().unwrap()), Some("/opt/my term/foot"));
        assert_eq!(argv.last().map(|a| a.to_str().unwrap()), Some("./-rf"));
        assert_eq!(edit_argv("foot", Path::new("/tmp/-x")).unwrap().last().unwrap(), "/tmp/-x");
        let at: Vec<String> = edit_at_argv("foot -e", Path::new("-rf"), 42).unwrap().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(at, ["foot", "-e", "sh", "-c", "exec ${EDITOR:-nano} +\"$1\" \"$0\"", "./-rf", "42"]);
        assert!(edit_at_argv(" ", Path::new("/a"), 1).is_none());
        // No nova-open beside the test: the terminal's editor, else the default program.
        assert_eq!(open_at_argv(Path::new("/p/a.rs"), 3, "foot")[0], "foot");
        assert_eq!(open_at_argv(Path::new("/p/a.rs"), 3, " "), [OsStr::new("xdg-open"), OsStr::new("/p/a.rs")]);
    }

    #[test]
    fn a_shell_opens_in_the_very_folder() {
        let argv = shell_argv("'/opt/my term/foot' --server", Path::new("-rf dir")).unwrap();
        let argv: Vec<&str> = argv.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(argv, ["/opt/my term/foot", "--server", "sh", "-c", "cd -- \"$0\" && exec \"${SHELL:-sh}\"", "-rf dir"]);
        assert!(shell_argv("  ", Path::new("/tmp")).is_none());
        let ours: Vec<String> = shell_argv("'/usr/lib/novaos/current/scripts/nova-term'", Path::new("-rf dir")).unwrap().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(ours, ["/usr/lib/novaos/current/scripts/nova-term", "--cwd", "-rf dir"], "NovaOS's terminal: its own shell, no command (#762)");
        // The "terminal" is `env`, the "shell" `pwd`: it prints where the
        // shell would start, a folder whose name is not UTF-8.
        let d = std::env::temp_dir().join(OsStr::from_bytes(format!("nova-shell-{} -x \u{0439}", std::process::id()).as_bytes())).join(OsStr::from_bytes(b"caf\xe9 $HOME"));
        fs::create_dir_all(&d).unwrap();
        let argv = shell_argv("env", &d).unwrap();
        let out = Command::new(&argv[0]).args(&argv[1..]).env("SHELL", "pwd").output().unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout.strip_suffix(b"\n").unwrap(), d.canonicalize().unwrap().as_os_str().as_bytes());
        fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }

    #[test]
    fn helpers_are_reaped() {
        let pid = spawn_reaped(&mut Command::new("true")).unwrap();
        // A zombie keeps its /proc entry until its parent waits for it.
        let proc = Path::new("/proc").join(pid.to_string());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while proc.exists() {
            assert!(std::time::Instant::now() < until, "pid {pid} was never reaped");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn launched_apps_get_their_activation_token() {
        let envs = |token| {
            let mut c = Command::new("true");
            set_activation(&mut c, token);
            c.get_envs().map(|(k, v)| (k.to_owned(), v.map(OsStr::to_owned))).collect::<Vec<_>>()
        };
        let set = envs(Some("tok"));
        for var in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
            assert!(set.contains(&(var.into(), Some("tok".into()))), "{var} is set");
            assert!(envs(None).contains(&(var.into(), None)), "{var} is removed without a token");
        }
    }

    #[test]
    fn display_follows_the_wayland_socket_until_novas_x_display_is_known() {
        let var = |env: &Env, var: &str| {
            let mut c = Command::new("true");
            set_x_env(&mut c, env);
            c.get_envs().find(|(k, _)| *k == var).map(|(_, v)| v.map(OsStr::to_owned))
        };
        let display = |env: &Env| var(env, "DISPLAY");
        let compositor = Env { socket: Some(OsStr::new("wayland-nova")), ..Env::default() };
        assert_eq!(display(&compositor), Some(None), "another desktop's DISPLAY is not passed on");
        assert_eq!(var(&compositor, "XAUTHORITY"), Some(None), "nor its cookie");
        assert_eq!(display(&Env::default()), None, "an app passes on its own");
        set_x_display(":7".into(), "/run/user/1000/nova/xauth/X7".into());
        assert_eq!(display(&compositor), Some(Some(":7".into())));
        assert_eq!(display(&Env::default()), Some(Some(":7".into())));
        assert_eq!(var(&compositor, "XAUTHORITY"), Some(Some("/run/user/1000/nova/xauth/X7".into())), "the cookie lets it in");
    }

    #[test]
    fn apps_get_a_session_and_no_terminal_of_their_own() {
        let mut c = Command::new("cat");
        c.arg("/proc/self/stat").stdout(Stdio::piped());
        detach(&mut c);
        let child = c.spawn().unwrap();
        let pid = child.id().to_string();
        let out = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
        // Fields after the command name: state, ppid, pgrp, session, tty_nr.
        let f: Vec<&str> = out.rsplit_once(')').unwrap().1.split_whitespace().collect();
        assert_eq!((f[2], f[3]), (pid.as_str(), pid.as_str()), "own process group and session");
        assert_eq!(f[4], "0", "no controlling terminal");
    }

    #[test]
    fn nothing_to_launch_is_an_error() {
        assert!(launch::<&str>(&[], &Env::default()).is_err());
    }

    #[test]
    fn names_that_are_not_utf8_reach_the_helpers_byte_for_byte() {
        let d = std::env::temp_dir().join(format!("nova-launch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let file = d.join(OsStr::from_bytes(b"caf\xe9 \xff.txt"));
        fs::write(&file, "x").unwrap();
        assert_eq!(open_argv(&file), [OsStr::new("xdg-open"), file.as_os_str()]);
        // The "editor" is `test -e`: it succeeds only if the exact name arrived.
        let argv = edit_argv("env", &file).unwrap();
        let status = Command::new(&argv[0]).args(&argv[1..]).env("EDITOR", "test -e").status().unwrap();
        assert!(status.success(), "the editor got a name that does not exist");
        assert!(edit_argv("  ", &file).is_none());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_missing_sibling_is_looked_up_in_path() {
        assert_eq!(sibling("nova-surely-not-installed"), PathBuf::from("nova-surely-not-installed"));
    }
}

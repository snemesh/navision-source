// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Starting a test browser: which program, its throwaway profile under
//! `/tmp/nova-test-browser-<uid>/<id>`, the command line, where its
//! DevTools listen (`DevToolsActivePort`), whether it still runs, and
//! clearing profiles of browsers that are gone. How the command line is started is a
//! [`Launcher`]: on this desktop the compositor starts it as the dock does
//! ([`Nova`]), so the window lands on the user's desktop.

use super::watch;
use crate::host::{connect, nova};
use nova_ipc::Request;
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    time::Duration,
};

/// Starts a browser's command line.
pub trait Launcher: Send + Sync {
    fn launch(&self, argv: &[String]) -> Result<(), String>;
}

/// The compositor of this desktop starts it (`Request::Spawn`), on the
/// shown desktop, like a dock launch.
pub struct Nova;

impl Launcher for Nova {
    fn launch(&self, argv: &[String]) -> Result<(), String> {
        connect()?.act(&Request::Spawn { command: command_line(argv) }).map_err(nova)
    }
}

/// `argv` as one command line both of the compositor's doors read back
/// word for word: its own splits it as a shell does (`nova_launch::words`),
/// the agents' runs it with `/bin/sh -c`. Every word is shell-quoted, so
/// `<`, `>`, `&`, `;` and spaces in an address stay in the address.
fn command_line(argv: &[String]) -> String {
    argv.iter().map(|a| nova_root::quote(a)).collect::<Vec<_>>().join(" ")
}

/// The browsers `browser_open` knows, and where each is installed.
pub fn program(browser: &str) -> Result<PathBuf, String> {
    let chrome = ["/usr/bin/google-chrome", "/usr/bin/google-chrome-stable", "/opt/google/chrome/chrome"];
    let chromium = ["/usr/bin/chromium", "/usr/bin/chromium-browser", "/snap/bin/chromium"];
    let first = |paths: &[&str]| paths.iter().map(PathBuf::from).find(|p| p.is_file());
    match browser {
        // Chrome, else Chromium when that is what is installed.
        "chrome" => first(&chrome).or_else(|| first(&chromium)).ok_or_else(|| "neither Google Chrome nor Chromium is installed".into()),
        "chromium" => first(&chromium).ok_or_else(|| "Chromium is not installed (browser \"chrome\" starts Google Chrome)".into()),
        other => Err(format!("browser is chrome or chromium, not {other}")),
    }
}

/// The address to open: a bare host gets `https://`; nothing that could
/// pass for a command-line switch; spaces become `%20`.
pub fn address(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("url is empty".into());
    }
    if url.starts_with('-') {
        return Err(format!("{url} is not an address"));
    }
    let known = ["http://", "https://", "file://", "about:", "chrome://", "data:"];
    let url = if known.iter().any(|k| url.starts_with(k)) {
        url.to_string()
    } else if url.contains("://") {
        return Err(format!("{url}: only http, https, file, about, chrome and data addresses open here"));
    } else if url.starts_with('/') {
        format!("file://{url}")
    } else {
        format!("https://{url}")
    };
    Ok(url.split_whitespace().collect::<Vec<_>>().join("%20"))
}

/// Where test browsers keep their profiles: a folder of this user's own in
/// `/tmp`. A caged agent's `nova-mcp` makes the profile, and the browser
/// runs in a cage of its own the compositor puts it in; `/tmp` is the one
/// folder both cages share as it is (`nova_cage::Place::temp`). A folder
/// made in the home's cache from a cage may be the cage's alone (a sandbox
/// copy's home without `.cache`): the browser never saw its profile (#808).
pub fn root() -> PathBuf {
    // SAFETY: getuid(2) cannot fail.
    PathBuf::from(format!("/tmp/nova-test-browser-{}", unsafe { libc::getuid() }))
}

/// A fresh profile folder in `root`, named by `id`, set up to give the
/// browser NovaOS's own window frame (as `scripts/nova-browser` does for
/// the user's profile).
pub fn profile(root: &Path, id: &str) -> Result<PathBuf, String> {
    private(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let dir = root.join(id);
    let fail = |e: io::Error| format!("{}: {e}", dir.display());
    nova_devtools::own_frame(&dir).map_err(fail)?;
    Ok(dir)
}

/// `dir` as a folder only this user enters (0700), made so when missing.
/// One in `/tmp` someone else made, or a link there, is refused: another
/// user would read the pages, or put the profile where they like.
fn private(dir: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let meta = fs::symlink_metadata(dir)?;
    // SAFETY: getuid(2) cannot fail.
    let me = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "not a folder of this user's alone"));
    }
    Ok(())
}

/// The browser's command line: its own profile, DevTools on a free port
/// (written to `DevToolsActivePort`), the accessibility tree on for the
/// hint tools (Chrome joins the AT-SPI bus only with
/// `ACCESSIBILITY_ENABLED=1`; the flag alone is not enough), no first-run
/// questions, no keyring prompt. `caged`: it will run in a cage
/// ([`nova_cage::inside`] of the agent asking), which is its sandbox; its
/// own cannot be set up there (no user namespace of its own, and the SUID
/// helper aborts the browser: "setuid_sandbox_host.cc … not configured
/// correctly", #808), so it is off. `user`: a copy of the user's sign-ins
/// ([`super::signin`]) to open (an empty profile keeps `basic`: no keyring
/// prompt).
pub fn command(program: &Path, profile: &Path, url: &str, caged: bool, user: Option<&Signed>) -> Vec<String> {
    let mut argv: Vec<String> = vec!["env".into(), "ACCESSIBILITY_ENABLED=1".into()];
    if let Some(bus) = user.and_then(|u| u.bus.as_deref()) {
        argv.push(format!("DBUS_SESSION_BUS_ADDRESS={bus}"));
    }
    argv.extend([
        program.to_string_lossy().into_owned(),
        "--ozone-platform=wayland".into(),
        format!("--user-data-dir={}", profile.display()),
        "--remote-debugging-port=0".into(),
        "--force-renderer-accessibility".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        format!("--password-store={}", if user.is_some() { "gnome-libsecret" } else { "basic" }),
        "--new-window".into(),
    ]);
    if let Some(u) = user {
        // Not through the desktop's Secret portal: see `signin::without_portal`.
        argv.extend([format!("--profile-directory={}", u.profile), "--disable-features=DbusSecretPortal".into()]);
        // The copy's last exit reads «Crashed» on purpose (`signin::own_frame`).
        argv.push("--hide-crash-restore-bubble".into());
    }
    if caged {
        argv.push("--no-sandbox".into());
    }
    argv.push(url.into());
    argv
}

/// A copy of the user's sign-ins for [`command`]: its profile folder's
/// name, and the session bus whose keyring holds the user's key. The
/// browser reads its cookies with that key, as the user's own Chrome does
/// (`gnome-libsecret`). The bus is this process's, the user's: «Стол
/// агента» may give its programs a bus of its own, where a keyring started
/// on demand is locked — the copy then waited on a password prompt with its
/// page on «Loading…» (seen live 16.11).
pub struct Signed {
    pub profile: String,
    pub bus: Option<String>,
}

impl Signed {
    pub fn new(profile: &str) -> Self {
        Self { profile: profile.into(), bus: std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|b| !b.is_empty()) }
    }
}

/// Whether the browser the compositor starts for this call lands in the
/// agent's cage, as `NovaState::spawn_for_agent` decides it: a `Spawn`
/// through the agent door — this process is caged, or the call acts on
/// «Стол агента» or a «Стенд» (their sockets are agent doors) — is caged
/// unless full access is on (`nova_root::full`, always off in a sandbox).
/// Asking only whether this process is caged missed an uncaged `nova-mcp`
/// (Claude Code in a terminal, `nova-eval --desk`, any sandbox) on the
/// agent desk: Chrome kept its own sandbox in the cage and aborted.
pub fn caged() -> bool {
    lands_caged(nova_cage::inside(), &crate::host::target(), nova_root::full::on())
}

fn lands_caged(inside: bool, target: &crate::host::Target, full: bool) -> bool {
    use crate::host::Target;
    let agent_door = inside || matches!(target, Target::Agent(_) | Target::Stand { .. });
    agent_door && !full
}

/// The browser that holds `profile`, while it runs, by its pid out here.
/// Its `SingletonLock` link (`host-pid`) names the pid it has where it runs:
/// a browser an agent starts runs in its cage's pid namespace (`nova_cage`),
/// where that pid is not its pid out here (the desktop's pid 3 is a kernel
/// thread, a container's someone else). The process it is out here is
/// what this process watches and ends, and what the compositor knows its
/// window by.
pub fn holder(profile: &Path) -> Option<u32> {
    let target = fs::read_link(profile.join("SingletonLock")).ok()?;
    let pid: u32 = target.to_str()?.rsplit('-').next()?.parse().ok()?;
    crate::process::known_inside_as(pid, &profile.to_string_lossy())
}

/// Whether the browser of `profile` still runs: its process is seen here
/// ([`holder`]), or else its profile's socket answers. A browser a caged
/// agent starts runs in another cage, whose processes this one's `/proc`
/// does not show; taken for gone, its profile was removed under it while it
/// started, and it crashed (the "Trace/breakpoint trap" of #808).
pub fn alive(profile: &Path) -> bool {
    holder(profile).is_some() || nova_devtools::running(profile)
}

/// Remove the profile of a browser that is closing, once it is done with
/// it: when its process `pid` has exited (Chrome lets go of the lock early
/// and writes into the profile until it ends), else when the lock is gone;
/// at most `limit` → the profile is no more.
pub fn clear(profile: &Path, pid: Option<u32>, limit: Duration) -> bool {
    if profile.exists() {
        let done = match pid {
            Some(pid) => watch::exited(pid, limit),
            None => nova_watch::folder::Folder::watch(profile).until(limit, || (!locked(profile)).then_some(())).is_some(),
        };
        if done {
            let _ = fs::remove_dir_all(profile);
        }
    }
    !profile.exists()
}

/// Whether the browser still marks `profile` as in use.
pub fn locked(profile: &Path) -> bool {
    fs::symlink_metadata(profile.join("SingletonLock")).is_ok()
}

/// Remove profiles in `root` no living browser holds (of browsers closed
/// with their window, or of a `nova-mcp` that ended first) → how many.
/// Profiles changed within `min_age` stay: another `nova-mcp` may be
/// starting a browser in one that has no lock yet.
pub fn sweep(root: &Path, min_age: Duration) -> usize {
    let Ok(dirs) = fs::read_dir(root) else { return 0 };
    let old = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= min_age);
    dirs.flatten().map(|d| d.path()).filter(|p| p.is_dir() && old(p) && !alive(p)).filter(|p| fs::remove_dir_all(p).is_ok()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both doors of the compositor get the browser's words back: its own
    /// (`nova_launch::words`) and the agents' (`/bin/sh -c`, whose `<` and
    /// `&` once broke every page with a tag or a query in its address).
    #[test]
    fn the_command_line_reads_back_word_for_word_at_both_doors() {
        let argv: Vec<String> = ["/usr/bin/google-chrome", "--user-data-dir=/home/u/my cache/p", "data:text/html,<title>A%20b</title><h1>it's</h1>", "http://x/?a=1&b=2;c=$HOME`id`"].map(String::from).into();
        let line = command_line(&argv);
        assert_eq!(nova_launch::words(&line), argv);
        let out = std::process::Command::new("/bin/sh").args(["-c", &format!("printf '%s\\0' {line}")]).output().unwrap();
        let said: Vec<String> = String::from_utf8(out.stdout).unwrap().split_terminator('\0').map(String::from).collect();
        assert_eq!(said, argv);
    }

    #[test]
    fn addresses_are_made_safe_to_pass() {
        assert_eq!(address("example.com").unwrap(), "https://example.com");
        assert_eq!(address(" http://localhost:8000/a b ").unwrap(), "http://localhost:8000/a%20b");
        assert_eq!(address("/tmp/page.html").unwrap(), "file:///tmp/page.html");
        assert_eq!(address("about:blank").unwrap(), "about:blank");
        for bad in ["", "  ", "--utility-cmd-prefix=sh", "ftp://x", "javascript://alert(1)"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn unknown_browsers_are_refused() {
        assert!(program("firefox").unwrap_err().contains("chrome or chromium"));
    }

    #[test]
    fn the_command_line_has_the_profile_and_devtools() {
        let argv = command(Path::new("/usr/bin/google-chrome"), Path::new("/c/nova/test-browser/1"), "http://localhost/", false, None);
        assert_eq!(argv[..3], ["env", "ACCESSIBILITY_ENABLED=1", "/usr/bin/google-chrome"], "Chrome joins the accessibility bus");
        for flag in ["--user-data-dir=/c/nova/test-browser/1", "--remote-debugging-port=0", "--force-renderer-accessibility", "--no-first-run"] {
            assert!(argv.iter().any(|a| a == flag), "{flag}");
        }
        assert_eq!(argv.last().unwrap(), "http://localhost/", "the address comes last");
        assert!(!argv.iter().any(|a| a.contains("headless")));
        assert!(!argv.iter().any(|a| a == "--no-sandbox"), "uncaged, Chrome keeps its own sandbox");
        assert!(argv.iter().any(|a| a == "--password-store=basic"), "an empty profile never asks the keyring");
        assert!(!argv.iter().any(|a| a.starts_with("--profile-directory")));
    }

    /// A copy of the user's sign-ins opens its profile and reads its
    /// cookies with the user's key, as their own Chrome does.
    #[test]
    fn a_copy_of_the_users_sign_ins_reads_them_with_the_users_key() {
        let user = Signed { profile: "Profile 1".into(), bus: Some("unix:path=/run/user/1000/bus".into()) };
        let argv = command(Path::new("/usr/bin/google-chrome"), Path::new("/tmp/p"), "https://mail.example/", false, Some(&user));
        assert_eq!(argv[..3], ["env", "ACCESSIBILITY_ENABLED=1", "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus"], "the user's keyring");
        assert!(argv.iter().any(|a| a == "--password-store=gnome-libsecret"));
        assert!(argv.iter().any(|a| a == "--disable-features=DbusSecretPortal"));
        assert!(argv.iter().any(|a| a == "--profile-directory=Profile 1"));
        assert_eq!(argv.last().unwrap(), "https://mail.example/", "the address comes last");
    }

    /// In a cage Chrome's own sandbox aborts it (#808): the cage is its sandbox.
    #[test]
    fn a_caged_browser_runs_without_its_own_sandbox() {
        let argv = command(Path::new("/usr/bin/google-chrome"), Path::new("/tmp/p"), "http://localhost/", true, None);
        assert!(argv.iter().any(|a| a == "--no-sandbox"));
        assert_eq!(argv.last().unwrap(), "http://localhost/", "the address comes last");
    }

    /// The browser lands in a cage exactly when the compositor cages it:
    /// through the agent door, full access off. An uncaged nova-mcp on the
    /// agent desk of a sandbox started Chrome with its own sandbox there,
    /// and it aborted (seen by `nova-eval --desk`, 2026-11-13).
    #[test]
    fn the_browser_is_caged_where_the_compositor_cages_it() {
        use crate::host::Target;
        let desk = Target::Agent("/run/user/1000/nova/agent-wayland-nova-agent/comp.sock".into());
        let stand = Target::Stand { name: "s".into(), socket: "/tmp/s.sock".into() };
        assert!(lands_caged(false, &desk, false), "an uncaged nova-mcp on the agent desk");
        assert!(lands_caged(false, &stand, false), "on a stand");
        assert!(lands_caged(true, &Target::Automatic, false), "a caged nova-mcp");
        assert!(!lands_caged(false, &Target::User, false), "the user's desktop through its own door");
        assert!(!lands_caged(true, &desk, true) && !lands_caged(false, &desk, true), "full access: no cage");
    }

    #[test]
    fn profiles_live_in_a_folder_of_this_users_alone() {
        let root = std::env::temp_dir().join(format!("nova-mcp-private-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        profile(&root, "a").unwrap();
        assert_eq!(fs::metadata(&root).unwrap().mode() & 0o777, 0o700);
        fs::set_permissions(&root, std::os::unix::fs::PermissionsExt::from_mode(0o777)).unwrap();
        assert!(profile(&root, "b").is_err(), "a folder others may enter");
        fs::remove_dir_all(&root).unwrap();
        let link = std::env::temp_dir().join(format!("nova-mcp-private-link-{}", std::process::id()));
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(std::env::temp_dir(), &link).unwrap();
        assert!(profile(&link, "c").is_err(), "a link put in its place");
        fs::remove_file(&link).unwrap();
        assert!(super::root().starts_with("/tmp"), "the folder a caged agent and its browser share");
    }

    #[test]
    fn profiles_of_gone_browsers_are_swept() {
        let root = std::env::temp_dir().join(format!("nova-mcp-profiles-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let gone = profile(&root, "gone").unwrap();
        assert!(fs::read_to_string(gone.join("Default/Preferences")).unwrap().contains("custom_chrome_frame"));
        std::os::unix::fs::symlink("host-4294967", gone.join("SingletonLock")).unwrap();
        assert!(locked(&gone) && holder(&gone).is_none(), "a lock of a dead process");
        let alive = profile(&root, "alive").unwrap();
        // A stand-in browser with this profile; `; :` keeps the shell, and its command line.
        let flag = format!("--user-data-dir={}", alive.display());
        let mut browser = std::process::Command::new("/bin/sh").args(["-c", "sleep 30; :", "browser", &flag]).spawn().unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !crate::process::runs_with(browser.id(), &[&flag]) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::os::unix::fs::symlink(format!("my-host-{}", browser.id()), alive.join("SingletonLock")).unwrap();
        assert_eq!(holder(&alive), Some(browser.id()));
        let other = profile(&root, "other").unwrap();
        std::os::unix::fs::symlink(format!("my-host-{}", std::process::id()), other.join("SingletonLock")).unwrap();
        assert_eq!(holder(&other), None, "a lock naming a pid that is someone else out here");
        fs::remove_dir_all(&other).unwrap();
        let unlocked = profile(&root, "unlocked").unwrap();
        assert_eq!(sweep(&root, Duration::from_secs(60)), 0, "fresh ones may be starting");
        assert_eq!(sweep(&root, Duration::ZERO), 2);
        assert!(alive.is_dir() && !gone.exists() && !unlocked.exists());
        browser.kill().unwrap();
        browser.wait().unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(sweep(&root, Duration::ZERO), 0);
    }

    /// A listener that refuses whoever connects from now on, whatever
    /// copies of its fd are open (in Linux a unix socket shut for reading
    /// refuses a connection: `ECONNREFUSED`).
    fn stop_listening(listener: &std::os::unix::net::UnixListener) {
        use std::os::fd::AsRawFd;
        // SAFETY: the fd is the listener's own, open while it is borrowed.
        let done = unsafe { libc::shutdown(listener.as_raw_fd(), libc::SHUT_RDWR) };
        assert_eq!(done, 0, "shutdown: {}", std::io::Error::last_os_error());
    }

    /// A browser in another cage: its lock names a pid this process does not
    /// see, but its socket answers. It runs: its profile is kept (#808).
    #[test]
    fn a_browser_in_another_cage_is_alive_by_its_socket() {
        let root = std::env::temp_dir().join(format!("nova-mcp-caged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let caged = profile(&root, "caged").unwrap();
        std::os::unix::fs::symlink("host-4294967", caged.join("SingletonLock")).unwrap();
        let socket = root.join("socket");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::os::unix::fs::symlink(&socket, caged.join("SingletonSocket")).unwrap();
        assert!(holder(&caged).is_none() && alive(&caged));
        assert_eq!(sweep(&root, Duration::ZERO), 0, "kept while it runs");
        // The browser is gone: its socket answers no more. Shut down, not
        // only dropped: a child another test forks has a copy of every fd
        // of this process until it execs, and a listener a copy of which
        // is open still answers (#1152); a shut one refuses at once. The
        // copy here is that child's.
        let forked = listener.try_clone().unwrap();
        stop_listening(&listener);
        drop(listener);
        assert!(!alive(&caged));
        assert_eq!(sweep(&root, Duration::ZERO), 1);
        drop(forked);
        fs::remove_dir_all(&root).unwrap();
    }
}

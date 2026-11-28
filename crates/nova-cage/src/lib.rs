// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The cage an agent's CLI runs in (`docs/ROOT.md`, stage 2): the same
//! user, inside bubblewrap. It sees the whole system read-only, its home
//! folder writable but for [`rules::HIDDEN`] (secrets, as empty places) and
//! [`rules::FROZEN`] (what later runs as the user outside the cage), its
//! own processes only, and of the user's runtime folder (`/run/user/UID`:
//! NovaOS's control and agent sockets, the terminals' keeper sockets, the
//! session bus, systemd of the user) nothing but what [`Cage::reach`]
//! names — the compositor's agent folder, `sudo`, the accessibility bus.
//! So it cannot answer its own approvals, drive the desktop past the
//! compositor's agent policy, take over a terminal, read a key or start
//! something outside the cage.
//!
//! [`Cage::prefix`] is the command line put before the agent's own:
//! `bwrap … --`. Pure but for looking at which paths exist.

mod place;
pub mod rules;

pub use place::Place;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Where Ubuntu installs bubblewrap.
pub const BWRAP: &str = "/usr/bin/bwrap";

/// NovaOS's own bubblewrap where Ubuntu's is too old for the cage (22.04,
/// 24.04: scripts/install-bwrap). Root's place: an agent must never be
/// able to put another program there.
pub const OWN_BWRAP: &str = "/usr/local/libexec/nova-bwrap";

/// The bubblewrap the cage runs: NovaOS's own when it is installed, else
/// the system's.
pub fn bwrap() -> &'static str {
    if Path::new(OWN_BWRAP).exists() {
        OWN_BWRAP
    } else {
        BWRAP
    }
}

/// Set to `1` in every cage of this desktop ([`Place::env`]): a program
/// in one knows it is caged, and so is what it starts through the
/// compositor. `nova-mcp` then starts its test browser with Chrome's own
/// sandbox off: the cage is the sandbox, and Chrome's cannot be set up
/// inside it (its SUID helper aborts the browser, #808).
pub const CAGED: &str = "NOVA_CAGED";

/// Whether this process runs in a cage ([`CAGED`]).
pub fn inside() -> bool {
    std::env::var_os(CAGED).is_some_and(|v| v == "1")
}

/// What a cage lets through.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cage {
    /// The user's home folder: writable, but for the rules.
    pub home: PathBuf,
    /// The user's runtime folder: hidden, a private one in its place.
    pub runtime: PathBuf,
    /// Other runtime folders hidden the same way: the user's own session's
    /// (`/run/user/UID`) when the agents run on a sandbox copy with a
    /// runtime folder of its own, so its sockets (PipeWire, the session
    /// bus, the desktop's) are out of reach (#750).
    pub hidden: Vec<PathBuf>,
    /// Other home folders, seen read-only with their secrets hidden as the
    /// home folder's are and their logins ([`rules::SHARED`]) writable: the
    /// user's own when the agents run on a sandbox copy with a home of its
    /// own, which they get as theirs (#704).
    pub seen: Vec<PathBuf>,
    /// Folders seen and never changed besides the rules' ([`rules::FROZEN`]),
    /// wherever they lie: what nova-agentd keeps of its chats when its
    /// state folder is not the usual one in the home folder (a sandbox
    /// copy's, a check's in `/tmp`). Over the writable folders; a missing
    /// one cannot be made where the home folder's overlay lets an empty
    /// one take its place, and is left out elsewhere.
    pub frozen: Vec<PathBuf>,
    /// Writable besides the home folder (`/tmp`, the agent's project when it
    /// lies elsewhere); missing ones are left out.
    pub writable: Vec<PathBuf>,
    /// Explicitly shared writable subfolders of this cage's runtime (test
    /// control sockets only). Unlike a project's cwd, these survive its tmpfs.
    pub runtime_writable: Vec<PathBuf>,
    /// Reached inside the runtime folder, read-only (a socket is still
    /// connected to); missing ones are left out.
    pub reach: Vec<PathBuf>,
    /// Set inside.
    pub env: Vec<(String, String)>,
    /// Unset inside.
    pub unset: Vec<String>,
}

/// What a path is on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Missing,
}

impl Kind {
    pub fn of(path: &Path) -> Kind {
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => Kind::Dir,
            Ok(_) => Kind::File,
            Err(_) => Kind::Missing,
        }
    }
}

impl Cage {
    /// `bwrap …options… --`: run the agent's program after it.
    pub fn prefix(&self) -> Vec<OsString> {
        std::iter::once(OsString::from(bwrap())).chain(self.args(Kind::of, folders_in)).chain(std::iter::once("--".into())).collect()
    }

    /// bubblewrap's options, with `kind` telling what each path is. Later
    /// mounts cover earlier ones, so the order is: the system read-only,
    /// the home folder writable, the runtime folder replaced, what is
    /// reached in it, then the rules over the home folder.
    /// `folders` names the folders right in a folder: those of the home
    /// folder and of the sealed ones ([`rules::sealed`]) are bound writable
    /// over their overlays.
    pub fn args(&self, kind: impl Fn(&Path) -> Kind, folders: impl Fn(&Path) -> Vec<String>) -> Vec<OsString> {
        let mut a = Args::default();
        // No session of its own: the CLI stays in the process group its
        // starter stops as one (the kernel's TIOCSTI is off, so a terminal
        // it inherits cannot be typed into).
        a.flag(&["--die-with-parent", "--unshare-pid", "--unshare-ipc", "--unshare-cgroup-try"]);
        a.two("--ro-bind", "/", "/");
        // A minimal /dev, and the GPU's render nodes for headless checks:
        // no input devices, no uinput.
        a.one("--dev", "/dev");
        a.two("--dev-bind-try", "/dev/dri", "/dev/dri");
        a.one("--proc", "/proc");
        // The home folder's own files are an overlay, made read-only once
        // the mounts in it are placed (below). A file is frozen however it
        // is replaced outside: Claude Code and editors replace
        // `.claude.json` or `.bashrc` by renaming a new file over it, which
        // would undo a read-only mount of the file itself. Its folders are
        // bound back writable. A file or folder made right in the home
        // folder is refused, not kept in the cage to vanish with it (#845).
        a.overlay(&self.home, &folders(&self.home));
        // So are the folders with a frozen or hidden file of their own
        // (`.claude`), for the same reason; the logins in them stay shared.
        let sealed: Vec<PathBuf> = rules::sealed().into_iter().map(|dir| self.home.join(dir)).filter(|dir| kind(dir) == Kind::Dir).collect();
        for dir in &sealed {
            a.overlay(dir, &folders(dir));
        }
        for file in rules::SHARED {
            let p = self.home.join(file);
            if kind(&p) == Kind::File {
                a.two("--bind", &p, &p);
            }
        }
        // Never one with a home in it (a project at `/` or `/home`): its
        // bind would open the whole home, its startup files and keys too.
        // Judged and bound as resolved ([`lexical`]): `/tmp/../home` is `/home`.
        let homes: Vec<&Path> = std::iter::once(self.home.as_path()).chain(self.seen.iter().map(PathBuf::as_path)).collect();
        let writable: Vec<PathBuf> = self.writable.iter().map(|p| lexical(p)).collect();
        for p in writable.iter().filter(|p| kind(p) == Kind::Dir && !homes.iter().any(|h| h.starts_with(p))) {
            a.two("--bind", p, p);
        }
        for p in std::iter::once(&self.runtime).chain(self.hidden.iter().filter(|p| kind(p) == Kind::Dir)) {
            a.one("--tmpfs", p);
            a.one("--chmod", "0700").arg(p);
        }
        for p in self.reach.iter().filter(|p| kind(p) != Kind::Missing) {
            a.two("--ro-bind", p, p);
        }
        // Explicitly writable subfolders (a stand's private control sockets)
        // must be bound after the runtime tmpfs, otherwise they vanish in it.
        // Never expose the whole runtime, which holds the user's session bus.
        let runtime_writable: Vec<PathBuf> = self.runtime_writable.iter().map(|p| lexical(p)).collect();
        for p in runtime_writable.iter().filter(|p| p.starts_with(&self.runtime) && **p != self.runtime && kind(p) == Kind::Dir) {
            a.two("--bind", p, p);
        }
        for rule in rules::HIDDEN {
            let (path, folder) = self.at(rule);
            match kind(&path) {
                // Empty and read-only: a key written there is refused, not
                // kept in the cage to vanish with it (#851).
                Kind::Dir => a.empty(&path),
                Kind::File => a.two("--ro-bind", "/dev/null", &path),
                // A missing folder may not be made either: an empty one,
                // read-only, takes its place.
                Kind::Missing if folder => a.empty(&path),
                Kind::Missing => {}
            }
        }
        for home in &self.seen {
            for file in rules::SHARED {
                let p = home.join(file);
                if kind(&p) == Kind::File {
                    a.two("--bind", &p, &p);
                }
            }
            // Read-only already: a missing place cannot be made, nor needs to be.
            for rule in rules::HIDDEN {
                let path = home.join(rule.trim_end_matches('/'));
                match kind(&path) {
                    // A tmpfs is writable over the read-only `/`.
                    Kind::Dir => a.empty(&path),
                    Kind::File => a.two("--ro-bind", "/dev/null", &path),
                    Kind::Missing => {}
                }
            }
        }
        for rule in rules::FROZEN {
            let (path, folder) = self.at(rule);
            // A file lies right in the home folder or in a sealed one: the
            // overlay keeps it already. A missing file is left too: an empty
            // one in its place would change what the shell reads
            // (`.bash_profile` over `.profile`).
            if !folder {
                continue;
            }
            match kind(&path) {
                Kind::Dir | Kind::File => a.two("--ro-bind", &path, &path),
                Kind::Missing => a.empty(&path),
            }
        }
        let by_rule: Vec<PathBuf> = rules::FROZEN.iter().map(|rule| self.at(rule).0).collect();
        for path in self.frozen.iter().filter(|p| !by_rule.contains(p)) {
            match kind(path) {
                Kind::Dir | Kind::File => a.two("--ro-bind", path, path),
                Kind::Missing if path.starts_with(&self.home) => a.empty(path),
                // Under the read-only `/` there is nowhere to put an empty one.
                Kind::Missing => {}
            }
        }
        // Last of the home folder and its sealed folders: bubblewrap made the
        // places of the mounts above in the overlays' upper layers, which
        // must be writable until then. Only these mounts: their folders and
        // the logins bound over them stay writable. A file made right in a
        // sealed folder (`~/.claude/CLAUDE.md`, `~/.docker/x`) is refused as
        // one right in the home is, not kept in the cage to vanish (#851).
        for dir in &sealed {
            a.one("--remount-ro", dir);
        }
        a.one("--remount-ro", &self.home);
        for (k, v) in &self.env {
            a.two("--setenv", k, v);
        }
        for k in &self.unset {
            a.one("--unsetenv", k);
        }
        a.0
    }

    /// A rule's path, and whether it names a folder.
    fn at(&self, rule: &str) -> (PathBuf, bool) {
        (self.home.join(rule.trim_end_matches('/')), rule.ends_with('/'))
    }
}

/// The rule `path` falls under, when it is a secret or something that runs
/// as the user ([`rules`]): a program outside the cage (the compositor,
/// writing a screenshot where an agent asked) must not reach there for it
/// either. `path` is taken as written, `..` resolved without the disk.
pub fn guarded(home: &Path, path: &Path) -> Option<&'static str> {
    let clean = lexical(path);
    let rel = clean.strip_prefix(home).ok()?;
    rules::HIDDEN.iter().chain(rules::FROZEN).copied().find(|rule| {
        let r = Path::new(rule.trim_end_matches('/'));
        rel == r || (rule.ends_with('/') && rel.starts_with(r))
    })
}

/// `path` with `.` and `..` resolved by its spelling alone, without the
/// disk. The cage judges a path by its parts (`Path::starts_with`), and
/// `..` is a part of its own: `/tmp/../home` does not start with `/home`
/// yet is `/home`. So what the cage judges and binds is this form, and the
/// two are the same path.
pub(crate) fn lexical(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::CurDir => {}
            other => clean.push(other),
        }
    }
    clean
}

/// The folders right in `dir` (no links), by name.
pub fn folders_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).collect();
    names.sort();
    names
}

#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn arg(&mut self, x: impl AsRef<std::ffi::OsStr>) -> &mut Self {
        self.0.push(x.as_ref().to_owned());
        self
    }

    fn flag(&mut self, flags: &[&str]) {
        for f in flags {
            self.arg(f);
        }
    }

    fn one(&mut self, opt: &str, x: impl AsRef<std::ffi::OsStr>) -> &mut Self {
        self.arg(opt).arg(x)
    }

    fn two(&mut self, opt: &str, x: impl AsRef<std::ffi::OsStr>, y: impl AsRef<std::ffi::OsStr>) {
        self.arg(opt).arg(x).arg(y);
    }

    /// `dir` as an overlay whose changes stay in the cage, its folders
    /// (`names`) bound back writable over it.
    fn overlay(&mut self, dir: &Path, names: &[String]) {
        self.one("--overlay-src", dir);
        self.one("--tmp-overlay", dir);
        for name in names {
            let p = dir.join(name);
            self.two("--bind", &p, &p);
        }
    }

    /// An empty read-only folder at `path`.
    fn empty(&mut self, path: &Path) {
        self.one("--tmpfs", path);
        self.one("--remount-ro", path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cage() -> Cage {
        Cage {
            home: "/home/u".into(),
            runtime: "/run/user/1000".into(),
            hidden: vec![],
            seen: vec![],
            frozen: vec![],
            writable: vec!["/tmp".into(), "/nowhere".into()],
            runtime_writable: vec![],
            reach: vec!["/run/user/1000/nova/agent".into(), "/run/user/1000/at-spi".into()],
            env: vec![("NOVA_COMP_SOCKET".into(), "/run/user/1000/nova/agent/comp.sock".into())],
            unset: vec!["DBUS_SESSION_BUS_ADDRESS".into()],
        }
    }

    /// `.ssh`, `.bashrc` and `.claude` with its settings, login and hooks
    /// exist, `.config/autostart`, `.codex` and `.docker` do not; so do
    /// the reached and writable paths but `/nowhere` and at-spi.
    fn kind(p: &Path) -> Kind {
        let s = p.to_string_lossy();
        match s.as_ref() {
            "/run/user/1000/nova/agent-wayland-nova-stand-fix" => Kind::Dir,
            "/home/u/.ssh" | "/home/u/.claude" | "/home/u/.claude/hooks" | "/tmp" | "/run/user/1000" | "/run/user/1000/nova/agent" => Kind::Dir,
            "/home/u/.bashrc" | "/home/u/.netrc" | "/home/u/.claude/settings.json" | "/home/u/.claude/.credentials.json" => Kind::File,
            _ => Kind::Missing,
        }
    }

    fn line(c: &Cage) -> String {
        let folders = |dir: &Path| -> Vec<String> {
            let names: &[&str] = match dir.to_string_lossy().as_ref() {
                "/home/u" => &["projects", ".config", ".ssh", ".claude"],
                "/home/u/.claude" => &["projects", "hooks"],
                _ => &[],
            };
            names.iter().map(|n| n.to_string()).collect()
        };
        c.args(kind, folders).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    fn at(line: &str, what: &str) -> usize {
        line.find(what).unwrap_or_else(|| panic!("{what} in {line}"))
    }

    #[test]
    fn a_home_only_seen_keeps_its_secrets_hidden_and_its_login_shared() {
        // #704: a sandbox copy's agent lives in the copy's home; the user's
        // own is read-only under `/`, its keys hidden as ever.
        let c = Cage { home: "/home/u/.local/state/nova-sandbox/t/home".into(), seen: vec!["/home/u".into()], ..cage() };
        let l = line(&c);
        assert!(l.contains("--overlay-src /home/u/.local/state/nova-sandbox/t/home"), "the copy's home is the agent's");
        assert!(l.contains("--tmpfs /home/u/.ssh --remount-ro /home/u/.ssh") && l.contains("--ro-bind /dev/null /home/u/.netrc"), "{l}");
        assert!(l.contains("--bind /home/u/.claude/.credentials.json /home/u/.claude/.credentials.json"), "a refreshed login is the user's too");
        assert!(!l.contains("--overlay-src /home/u ") && !l.contains("--bind /home/u/projects"), "nothing of the user's home is writable");
        assert!(!l.contains("/home/u/.config/autostart"), "nothing made in a read-only home");
    }

    #[test]
    fn the_home_is_an_overlay_its_folders_writable_secrets_gone() {
        let l = line(&cage());
        assert!(l.contains("--overlay-src /home/u --tmp-overlay /home/u"), "the home folder's own files change only inside");
        assert!(l.contains("--bind /home/u/projects /home/u/projects") && l.contains("--bind /home/u/.config /home/u/.config"), "its folders are writable");
        // #851: and read-only, so a key written there is refused, not lost.
        assert!(l.contains("--tmpfs /home/u/.ssh --remount-ro /home/u/.ssh"), "a secret folder is empty and read-only, bound or not: {l}");
        assert!(at(&l, "--bind /home/u/.ssh") < at(&l, "--tmpfs /home/u/.ssh"), "the secret comes over the bind");
        assert!(l.contains("--ro-bind /dev/null /home/u/.netrc"), "a secret file too");
        assert!(!l.contains("--ro-bind /home/u/.bashrc"), "a startup file right in the home is the overlay's");
        assert!(l.contains("--tmpfs /home/u/.config/autostart --remount-ro /home/u/.config/autostart"), "a missing autostart folder cannot be made");
        assert!(at(&l, "--tmp-overlay /home/u") < at(&l, "--bind /home/u/projects"), "the folders come over the overlay");
        // #845: a file made right in the home is refused, not kept in the
        // cage to vanish; the mounts in it are placed first.
        assert!(l.contains("--remount-ro /home/u --setenv"), "{l}");
        for m in ["--ro-bind /dev/null /home/u/.netrc", "--tmpfs /home/u/.ssh", "--bind /home/u/projects /home/u/projects", "--overlay-src /home/u/.claude"] {
            assert!(at(&l, m) < at(&l, "--remount-ro /home/u --setenv"), "{m} before the home is read-only");
        }
    }

    #[test]
    fn a_writable_folder_never_opens_a_home() {
        // A project at `/` or `/home` would bind the whole home writable.
        let kind = |p: &Path| if ["/", "/home", "/srv/w"].contains(&p.to_str().unwrap()) { Kind::Dir } else { super::tests::kind(p) };
        let c = Cage { writable: vec!["/".into(), "/home".into(), "/srv/w".into()], ..cage() };
        let l = c.args(kind, |_| Vec::new()).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        assert!(!l.contains("--bind / /") && !l.contains("--bind /home /home"), "{l}");
        assert!(l.contains("--bind /srv/w /srv/w"), "{l}");
        let c = Cage { home: "/home/u/.local/state/nova-sandbox/t/home".into(), seen: vec!["/home/u".into()], writable: vec!["/home".into()], ..cage() };
        let l = c.args(kind, |_| Vec::new()).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        assert!(!l.contains("--bind /home /home"), "nor the user's home seen by a sandbox copy's agent: {l}");
    }

    #[test]
    fn a_writable_folder_spelled_with_dots_never_opens_a_home() {
        // `/tmp/../home` is `/home` to the kernel but does not start with it
        // part by part: the guard must judge the path bubblewrap binds.
        let kind = |p: &Path| if ["/", "/home", "/home/u", "/srv/w"].contains(&p.to_str().unwrap()) { Kind::Dir } else { super::tests::kind(p) };
        let c = Cage { writable: vec!["/tmp/../home".into(), "/tmp/./../home/u".into(), "/srv/x/../w".into()], ..cage() };
        let l = c.args(kind, |_| Vec::new()).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        assert!(!l.contains("--bind /tmp/../home") && !l.contains("--bind /home /home") && !l.contains("--bind /home/u /home/u"), "{l}");
        assert!(l.contains("--bind /srv/w /srv/w"), "a project spelled with `..` is still writable, where it is: {l}");
    }

    #[test]
    fn a_runtime_subfolder_spelled_with_dots_never_opens_the_runtime() {
        // On disk both are the runtime folder itself.
        let kind = |p: &Path| if p.to_str().unwrap().starts_with("/run/user/1000/") { Kind::Dir } else { super::tests::kind(p) };
        let c = Cage { runtime_writable: vec!["/run/user/1000/../1000".into(), "/run/user/1000/nova/../.".into()], ..cage() };
        let l = c.args(kind, |_| Vec::new()).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        let after = &l[at(&l, "--tmpfs /run/user/1000")..];
        assert!(!after.contains("--bind /run/user/1000"), "the user's runtime stays private: {l}");
    }

    #[test]
    fn a_folder_with_a_frozen_file_is_sealed_its_login_shared() {
        let l = line(&cage());
        assert!(l.contains("--overlay-src /home/u/.claude --tmp-overlay /home/u/.claude"), "settings.json changes only inside, however it is replaced outside");
        assert!(at(&l, "--bind /home/u/.claude /home/u/.claude") < at(&l, "--overlay-src /home/u/.claude"), "over the home folder's bind");
        assert!(l.contains("--bind /home/u/.claude/projects /home/u/.claude/projects"), "its folders stay writable");
        assert!(l.contains("--bind /home/u/.claude/.credentials.json /home/u/.claude/.credentials.json"), "the login is the user's");
        assert!(at(&l, "--bind /home/u/.claude/hooks") < at(&l, "--ro-bind /home/u/.claude/hooks /home/u/.claude/hooks"), "a frozen folder in it comes over");
        assert!(!l.contains("--ro-bind /home/u/.claude/settings.json"), "no mount of the file itself to undo");
        assert!(!l.contains(".codex") && !l.contains(".docker"), "missing ones are left out");
        // #851: read-only once its mounts are placed, so a file made right
        // in it is refused, not kept in the cage to vanish.
        let ro = at(&l, "--remount-ro /home/u/.claude ");
        for m in ["--bind /home/u/.claude/projects", "--bind /home/u/.claude/.credentials.json", "--ro-bind /home/u/.claude/hooks"] {
            assert!(at(&l, m) < ro, "{m} before the folder is read-only");
        }
    }

    #[test]
    fn what_the_agents_service_keeps_is_seen_never_changed() {
        // The description of a chat says how much its agent may do unasked:
        // an agent that could write it would allow itself everything.
        let kind = |p: &Path| if ["/home/u/.local/state/nova/agents", "/tmp/check/state/nova/agents"].contains(&p.to_str().unwrap()) { Kind::Dir } else { super::tests::kind(p) };
        let line = |c: &Cage| c.args(kind, |_| vec![".local".to_string()]).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        let usual = "--ro-bind /home/u/.local/state/nova/agents /home/u/.local/state/nova/agents";
        let l = line(&cage());
        assert!(at(&l, "--bind /home/u/.local /home/u/.local") < at(&l, usual), "over the writable folder it lies in: {l}");
        assert!(at(&l, usual) < at(&l, "--remount-ro /home/u --setenv"), "placed before the home is read-only");
        let l = line(&Cage { frozen: vec!["/home/u/.local/state/nova/agents".into()], ..cage() });
        assert_eq!(l.matches(usual).count(), 1, "named twice, placed once: {l}");
        // A check's service keeps its state in /tmp, which is writable.
        let c = Cage { frozen: vec!["/tmp/check/state/nova/agents".into(), "/srv/none".into(), "/home/u/none".into()], ..cage() };
        let l = line(&c);
        let own = "--ro-bind /tmp/check/state/nova/agents /tmp/check/state/nova/agents";
        assert!(at(&l, "--bind /tmp /tmp") < at(&l, own), "over the writable /tmp: {l}");
        assert!(!l.contains("/srv/none"), "a missing one under the read-only / is left out");
        assert!(l.contains("--tmpfs /home/u/none --remount-ro /home/u/none"), "in the home folder a missing one cannot be made");
        // Not yet there (the service never ran): an empty one, so none is planted.
        let l = super::tests::line(&cage());
        assert!(l.contains("--tmpfs /home/u/.local/state/nova/agents --remount-ro /home/u/.local/state/nova/agents"), "{l}");
    }

    #[test]
    fn of_the_runtime_folder_only_what_is_reached() {
        let l = line(&cage());
        assert!(l.contains("--tmpfs /run/user/1000 --chmod 0700 /run/user/1000"));
        assert!(l.contains("--ro-bind /run/user/1000/nova/agent /run/user/1000/nova/agent"));
        assert!(!l.contains("at-spi"), "what is missing is left out");
        assert!(at(&l, "--tmpfs /run/user/1000") < at(&l, "--ro-bind /run/user/1000/nova/agent"), "reached after the folder is replaced");
    }

    #[test]
    fn a_tests_writable_runtime_subfolder_survives_the_private_runtime() {
        let stand = "/run/user/1000/nova/agent-wayland-nova-stand-fix";
        let c = Cage { runtime_writable: vec![stand.into(), "/run/user/1000".into()], ..cage() };
        let l = line(&c);
        let runtime = at(&l, "--tmpfs /run/user/1000");
        let share = format!("--bind {stand} {stand}");
        assert!(l[runtime..].contains(&share), "the stand control folder is shared after tmpfs: {l}");
        assert!(!l[runtime..].contains("--bind /run/user/1000 /run/user/1000"), "the user's runtime stays private: {l}");
        let l = line(&Cage { writable: vec![stand.into()], ..cage() });
        assert!(!l[at(&l, "--tmpfs /run/user/1000")..].contains(&share), "a cwd cannot grant access to session sockets: {l}");
    }

    #[test]
    fn a_sandbox_copy_hides_the_users_own_runtime_folder_too() {
        let c = Cage { runtime: "/tmp/ns.x".into(), hidden: vec!["/run/user/1000".into(), "/run/user/1001".into()], reach: vec![], ..cage() };
        let l = line(&c);
        assert!(l.contains("--tmpfs /tmp/ns.x --chmod 0700 /tmp/ns.x"), "{l}");
        assert!(l.contains("--tmpfs /run/user/1000 --chmod 0700 /run/user/1000"), "the session's sockets are out of reach: {l}");
        assert!(!l.contains("/run/user/1001"), "a missing one is left out");
    }

    #[test]
    fn its_own_processes_devices_and_environment() {
        let l = line(&cage());
        for f in ["--unshare-pid", "--die-with-parent", "--dev /dev", "--dev-bind-try /dev/dri /dev/dri", "--proc /proc"] {
            assert!(l.contains(f), "{f}");
        }
        assert!(l.contains("--bind /tmp /tmp") && !l.contains("/nowhere"));
        assert!(l.contains("--setenv NOVA_COMP_SOCKET /run/user/1000/nova/agent/comp.sock"));
        assert!(l.contains("--unsetenv DBUS_SESSION_BUS_ADDRESS"));
    }

    #[test]
    fn secrets_and_startup_files_are_guarded_however_written() {
        let home = Path::new("/home/u");
        assert_eq!(guarded(home, Path::new("/home/u/.ssh/authorized_keys")), Some(".ssh/"));
        assert_eq!(guarded(home, Path::new("/home/u/Pictures/../.bashrc")), Some(".bashrc"));
        assert_eq!(guarded(home, Path::new("/home/u/.config/autostart/x.desktop")), Some(".config/autostart/"));
        assert_eq!(guarded(home, Path::new("/home/u/.local/state/nova/agents/7.json")), Some(".local/state/nova/agents/"), "nor a chat's description");
        assert_eq!(guarded(home, Path::new("/home/u/.bashrc.png")), None, "a file beside one is not it");
        assert_eq!(guarded(home, Path::new("/home/u/Pictures/shot.png")), None);
        assert_eq!(guarded(home, Path::new("/tmp/a.png")), None);
    }

    #[test]
    fn the_prefix_ends_where_the_command_begins() {
        let p = cage().prefix();
        assert_eq!(p.first().unwrap(), bwrap());
        assert_eq!(p.last().unwrap(), "--");
    }
}

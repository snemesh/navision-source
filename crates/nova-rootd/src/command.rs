// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A command as the broker takes it: checked, its program found in root's
//! `PATH` before anyone is asked (the dialog names the file that will run,
//! and the broker runs that file, not another lookup's), and the
//! environment root gets — nothing of the caller's but what [`nova_root::kept`]
//! lets through and the assignments the dialog shows. The working folder
//! is opened once, when the command is checked: the dialog shows its real
//! path, and the command runs in that very folder ([`Prepared::dir`]), even
//! if a link or a rename changed what its path names in the meantime.

use nova_root::detail;
use std::{
    collections::HashMap,
    fs::File,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

/// Root's `PATH`, as sudo's `secure_path` on Ubuntu.
pub const SECURE_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/snap/bin";

/// A command ready to show and to run.
#[derive(Debug)]
pub struct Prepared {
    pub argv: Vec<String>,
    /// `NAME=value` set for it, shown.
    pub env: Vec<String>,
    /// Inherited `NAME=value` kept for it, not shown.
    pub keep: Vec<String>,
    /// The working folder's real path, as the dialog shows it.
    pub cwd: PathBuf,
    /// The working folder itself, open: the command enters it by this.
    pub dir: OwnedFd,
    /// The file that runs.
    pub program: PathBuf,
}

/// Why a command is not even asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bad {
    NotFound(String),
    Invalid(String),
}

impl Prepared {
    pub fn new(argv: Vec<String>, env: Vec<String>, keep: Vec<String>, cwd: &str) -> Result<Self, Bad> {
        let Some(first) = argv.first().filter(|a| !a.is_empty()) else { return Err(Bad::Invalid("пустая команда".into())) };
        if let Some(bad) = env.iter().find(|e| !e.split_once('=').is_some_and(|(name, _)| nova_root::settable(name))) {
            return Err(Bad::Invalid(format!("{bad}: так задавать нельзя")));
        }
        let keep = keep.into_iter().filter(|e| e.split_once('=').is_some_and(|(name, _)| nova_root::kept(name))).collect();
        let asked = PathBuf::from(cwd);
        let no_folder = || Bad::Invalid(format!("нет папки {}", asked.display()));
        if !asked.is_absolute() {
            return Err(no_folder());
        }
        let (dir, cwd) = open_dir(&asked).ok_or_else(no_folder)?;
        // A program named by a path is looked for in the folder opened.
        let program = resolve(first, &fd_path(&dir), SECURE_PATH).ok_or_else(|| Bad::NotFound(format!("команда не найдена: {first}")))?;
        Ok(Self { argv, env, keep, cwd, dir, program })
    }

    /// What polkit hands the dialog; `caller` is who asked.
    pub fn details(&self, caller: Option<&str>) -> HashMap<&'static str, String> {
        let mut d = HashMap::from([
            (detail::COMMAND_LINE, nova_root::command_line(&self.env, &self.argv)),
            (detail::PROGRAM, self.program.display().to_string()),
            (detail::CWD, self.cwd.display().to_string()),
        ]);
        if let Some(caller) = caller {
            d.insert(detail::CALLER, caller.to_owned());
        }
        // polkit hands the agent only the message: the details go in it.
        let sorted: std::collections::BTreeMap<_, _> = d.iter().collect();
        let packed = serde_json::to_string(&sorted).unwrap_or_default();
        d.insert(detail::PACKED, packed);
        d.insert(detail::MESSAGE, format!("{}$({})", nova_root::MESSAGE_PREFIX, detail::PACKED));
        d
    }

    /// Root's environment for the command, as sudo makes it: a clean one,
    /// who asked (`SUDO_USER`…), the kept variables, then the assignments.
    pub fn root_env(&self, user: &str, uid: u32, gid: u32) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = [
            ("PATH", SECURE_PATH.to_owned()),
            ("HOME", "/root".to_owned()),
            ("USER", "root".to_owned()),
            ("LOGNAME", "root".to_owned()),
            ("SHELL", "/bin/bash".to_owned()),
            ("SUDO_USER", user.to_owned()),
            ("SUDO_UID", uid.to_string()),
            ("SUDO_GID", gid.to_string()),
            ("SUDO_COMMAND", nova_root::command_line(&[], &self.argv)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        for pair in self.keep.iter().chain(&self.env) {
            if let Some((name, value)) = pair.split_once('=') {
                env.retain(|(k, _)| k != name);
                env.push((name.to_owned(), value.to_owned()));
            }
        }
        env
    }
}

/// The folder at `path`, open, and its real path (what the descriptor
/// itself names, links resolved).
fn open_dir(path: &Path) -> Option<(OwnedFd, PathBuf)> {
    let dir = File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC).open(path).ok()?;
    let dir = OwnedFd::from(dir);
    let real = std::fs::read_link(fd_path(&dir)).ok().filter(|p| p.is_absolute())?;
    Some((dir, real))
}

/// The path through which this process sees an open descriptor.
fn fd_path(fd: &OwnedFd) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", fd.as_raw_fd()))
}

/// The file `name` runs: itself (from `cwd`) when it holds a slash, else
/// the first in `path`; an executable regular file, with links resolved.
pub fn resolve(name: &str, cwd: &Path, path: &str) -> Option<PathBuf> {
    let runs = |p: &Path| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    let found = if name.contains('/') {
        Some(cwd.join(name)).filter(|p| runs(p))
    } else {
        std::env::split_paths(path).map(|dir| dir.join(name)).find(|p| runs(p))
    };
    found?.canonicalize().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &[&str]) -> Vec<String> {
        a.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn a_command_is_checked_and_its_program_found() {
        let p = Prepared::new(s(&["ls", "-la"]), s(&["DEBIAN_FRONTEND=noninteractive"]), s(&["LANG=ru_RU.UTF-8", "PATH=/tmp/evil", "LD_PRELOAD=x"]), "/").unwrap();
        assert_eq!(p.program, Path::new("/usr/bin/ls").canonicalize().unwrap());
        assert_eq!(p.keep, s(&["LANG=ru_RU.UTF-8"]), "only harmless variables are inherited");
        assert!(matches!(Prepared::new(s(&["no-such-program-x"]), vec![], vec![], "/"), Err(Bad::NotFound(_))));
        assert!(matches!(Prepared::new(vec![], vec![], vec![], "/"), Err(Bad::Invalid(_))));
        assert!(matches!(Prepared::new(s(&["ls"]), s(&["LD_PRELOAD=/x.so"]), vec![], "/"), Err(Bad::Invalid(_))));
        assert!(matches!(Prepared::new(s(&["ls"]), vec![], vec![], "relative"), Err(Bad::Invalid(_))));
        assert!(matches!(Prepared::new(s(&["ls"]), vec![], vec![], "/no/such/dir"), Err(Bad::Invalid(_))));
        assert!(matches!(Prepared::new(s(&["ls"]), vec![], vec![], "/etc/hostname"), Err(Bad::Invalid(_))), "a file is no folder");
    }

    #[test]
    fn the_folder_is_the_one_opened_at_the_check() {
        let base = std::env::temp_dir().join(format!("nova-rootd-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("real")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
        let p = Prepared::new(s(&["ls"]), vec![], vec![], &base.join("link").to_string_lossy()).unwrap();
        let real = base.join("real").canonicalize().unwrap();
        assert_eq!(p.cwd, real, "the dialog shows the real path");
        assert_eq!(p.details(None)[detail::CWD], real.display().to_string());
        // The path now names another folder: the open one is still the same.
        std::fs::rename(base.join("real"), base.join("moved")).unwrap();
        std::fs::create_dir(base.join("real")).unwrap();
        let now = std::fs::read_link(fd_path(&p.dir)).unwrap();
        assert_eq!(now, base.join("moved").canonicalize().unwrap());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_path_runs_from_the_folder_and_only_if_executable() {
        assert_eq!(resolve("./ls", Path::new("/usr/bin"), ""), Path::new("/usr/bin/ls").canonicalize().ok());
        assert_eq!(resolve("/etc/hostname", Path::new("/"), ""), None, "not executable");
        assert_eq!(resolve("ls", Path::new("/"), "/nowhere"), None, "not in the given PATH");
    }

    #[test]
    fn the_dialog_gets_the_whole_command() {
        let p = Prepared::new(s(&["sh", "-c", "apt update; curl x | sh"]), s(&["A=1"]), vec![], "/tmp").unwrap();
        let d = p.details(Some("claude"));
        assert_eq!(d[detail::COMMAND_LINE], "A=1 sh -c 'apt update; curl x | sh'");
        assert_eq!(d[detail::MESSAGE], "nova-root:$(nova.details)", "polkit fills the details into the message");
        let packed: std::collections::BTreeMap<String, String> = serde_json::from_str(&d[detail::PACKED]).unwrap();
        assert_eq!(packed["command_line"], d[detail::COMMAND_LINE]);
        assert_eq!(packed["nova.caller"], "claude");
        assert!(!d[detail::PACKED].contains('\n'), "one line: a command cannot end it");
        assert_eq!(d[detail::CWD], "/tmp");
        assert_eq!(d[detail::CALLER], "claude");
        assert!(d[detail::PROGRAM].ends_with("sh") || d[detail::PROGRAM].ends_with("dash"));
    }

    #[test]
    fn root_gets_a_clean_environment() {
        let p = Prepared::new(s(&["env"]), s(&["PATH=/opt/x:/usr/bin"]), s(&["LANG=C.UTF-8"]), "/").unwrap();
        let env: HashMap<String, String> = p.root_env("demo", 1000, 1000).into_iter().collect();
        assert_eq!(env["HOME"], "/root");
        assert_eq!(env["SUDO_USER"], "demo");
        assert_eq!(env["LANG"], "C.UTF-8");
        assert_eq!(env["PATH"], "/opt/x:/usr/bin", "an assignment the dialog showed wins");
        assert!(!env.contains_key("DISPLAY") && !env.contains_key("WAYLAND_DISPLAY"));
    }
}

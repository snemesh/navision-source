// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which `nova-comp` starts the desk: this compositor's own program, or —
//! when the release it runs from was removed under it — the installed
//! `current` one, else a reason the agent and the user can act on.
//!
//! `scripts/install-base` keeps a release while anything runs from it, so
//! the own program is normally there; this covers a release removed by
//! hand or by an older installer.
//!
//! Why a newer `nova-comp` may nest in an older one: the nested desk is a
//! plain Wayland client of this compositor (winit: `xdg-shell` and the
//! core protocols, nothing of NovaOS's own), and its control socket is
//! spoken by `nova-mcp`, whose protocol (`nova-ipc`) keeps old and new
//! sides apart by `#[serde(default)]` and ignored unknown fields.

use std::path::{Path, PathBuf};

/// The suffix Linux gives `/proc/self/exe` once the file was removed.
const DELETED: &str = " (deleted)";
/// A program's place inside a release (`releases/<sha>/target/release/`).
const IN_RELEASE: &str = "target/release";

/// The program that starts the desk, and the release folders whose paths in
/// its arguments (tokens, the dock's scripts) move with it: `(from, to)`.
#[derive(Debug, PartialEq)]
pub struct DeskExe {
    pub exe: PathBuf,
    pub moved: Option<(PathBuf, PathBuf)>,
}

impl DeskExe {
    /// `arg` with the removed release's folder replaced by the new one.
    pub fn arg(&self, arg: &std::ffi::OsStr) -> std::ffi::OsString {
        match (&self.moved, arg.to_str()) {
            (Some((from, to)), Some(s)) => s.replace(&*from.to_string_lossy(), &to.to_string_lossy()).into(),
            _ => arg.into(),
        }
    }
}

/// Choose for `exe`, this process's `/proc/self/exe`.
pub fn choose(exe: &Path) -> Result<DeskExe, String> {
    let s = exe.to_string_lossy();
    let deleted = s.ends_with(DELETED);
    if !deleted && exe.is_file() {
        return Ok(DeskExe { exe: exe.into(), moved: None });
    }
    let path = PathBuf::from(s.strip_suffix(DELETED).unwrap_or(&s));
    // `<base>/releases/<sha>/target/release/nova-comp` → `<base>/current`.
    let old = path.parent().filter(|d| d.ends_with(IN_RELEASE)).and_then(|d| d.parent()?.parent());
    let current = old.and_then(|old| {
        let base = old.parent().filter(|r| r.file_name().is_some_and(|n| n == "releases"))?.parent()?;
        let new = base.join("current").canonicalize().ok()?;
        let prog = new.join(IN_RELEASE).join(path.file_name()?);
        (new != old && prog.is_file()).then(|| DeskExe { exe: prog, moved: Some((old.into(), new)) })
    });
    current.ok_or_else(|| {
        format!(
            "the NovaOS this desktop runs was removed ({}): restart NovaOS («Перезапустить NovaOS») to open the agent desk",
            path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn tree(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-desk-exe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sha in ["aaaa", "bbbb"] {
            std::fs::create_dir_all(dir.join("releases").join(sha).join(IN_RELEASE)).unwrap();
        }
        std::fs::write(dir.join("releases/bbbb/target/release/nova-comp"), "").unwrap();
        std::os::unix::fs::symlink("releases/bbbb", dir.join("current")).unwrap();
        dir
    }

    #[test]
    fn its_own_program_while_it_is_there() {
        let dir = tree("own");
        let own = dir.join("releases/bbbb/target/release/nova-comp");
        assert_eq!(choose(&own), Ok(DeskExe { exe: own.clone(), moved: None }));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_removed_release_falls_back_to_current_and_moves_its_paths() {
        let dir = tree("current");
        let gone = format!("{}{DELETED}", dir.join("releases/aaaa/target/release/nova-comp").display());
        let got = choose(Path::new(&gone)).unwrap();
        let new = dir.join("releases/bbbb").canonicalize().unwrap();
        assert_eq!(got.exe, new.join("target/release/nova-comp"));
        let tokens = dir.join("releases/aaaa/design/tokens.json");
        assert_eq!(got.arg(tokens.as_os_str()), new.join("design/tokens.json").into_os_string());
        assert_eq!(got.arg(OsStr::new("nova-browser --new-window")), "nova-browser --new-window", "other arguments stay");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_to_fall_back_to_says_restart() {
        let dir = tree("none");
        // current is the removed one itself: nothing newer to run.
        let gone = format!("{}{DELETED}", dir.join("releases/bbbb/target/release/nova-comp").display());
        std::fs::remove_file(dir.join("releases/bbbb/target/release/nova-comp")).unwrap();
        let err = choose(Path::new(&gone)).unwrap_err();
        assert!(err.contains("restart NovaOS") && err.contains("releases/bbbb"), "{err}");
        // A dev build removed from a checkout: no `current` there.
        let err = choose(Path::new("/nowhere/target/release/nova-comp (deleted)")).unwrap_err();
        assert!(err.contains("restart NovaOS"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

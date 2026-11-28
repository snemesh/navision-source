// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A nested desk's own copy of what the user's NovaOS keeps on disk (#1181,
//! #1635): the settings file and NovaOS's small state files, copied at its
//! start into a runtime folder of its own, `desk-agent.<pid>` or
//! `desk-stand-NAME.<pid>` beside the terminals' folder. The desk and its
//! apps read and write the copy (`NOVA_TEST_SETTINGS`, `XDG_STATE_HOME`):
//! a theme switched on a stand reaches its windows, and a group archived in
//! a stand's Помощник leaves the user's `brain-sidebar.json` as it was. The
//! compositor writes nothing outside it ([`crate::fs::disk::confine`]).
//! The folder goes when the desk ends; one a killed desk left is removed by
//! the next desk that starts beside it.

use std::{
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// The settings file's name in the copy.
const SETTINGS: &str = "settings.json";
/// The state folder (`XDG_STATE_HOME`) in the copy.
const STATE: &str = "state";
/// State files larger than this are not copied: what a desk's windows read
/// back (groups, folds, drafts' lists) is a few KB, while logs and journals
/// of the user's session run to megabytes the desk has no use for, and the
/// copy lives in the runtime folder's memory.
const COPY_MAX: u64 = 1 << 20;

/// A nested desk's folder of copies, made by [`Home::set_up`].
#[derive(Debug)]
pub struct Home {
    root: PathBuf,
}

impl Home {
    /// The folder of desk `stand` (the agent desk without one) of process
    /// `pid`, in `runtime` (the folder the terminals' folder is in).
    pub fn folder(runtime: &Path, stand: Option<&str>, pid: u32) -> PathBuf {
        runtime.join(format!("{}.{pid}", prefix(stand)))
    }

    /// Make the folder, closed to everyone else, with a copy of `settings`
    /// and the small files of `state`'s `nova/` folder; folders of desks of
    /// the same name whose process is gone are removed first.
    pub fn set_up(root: PathBuf, settings: &Path, state: &Path) -> io::Result<Self> {
        if let (Some(runtime), Some(name)) = (root.parent(), root.file_name().and_then(|n| n.to_str())) {
            let prefix = name.rsplit_once('.').map_or(name, |(p, _)| p);
            remove_left(runtime, prefix);
        }
        let _ = std::fs::remove_dir_all(&root);
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(root.join(STATE).join("nova"))?;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
        if settings.is_file() {
            std::fs::copy(settings, root.join(SETTINGS))?;
        }
        copy_small(&state.join("nova"), &root.join(STATE).join("nova"));
        Ok(Self { root })
    }

    /// The folder: the only one the desk writes in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// What the desk and its apps read and write instead of the user's.
    pub fn environment(&self) -> Vec<(&'static str, String)> {
        vec![
            ("NOVA_TEST_SETTINGS", self.root.join(SETTINGS).to_string_lossy().into_owned()),
            ("XDG_STATE_HOME", self.root.join(STATE).to_string_lossy().into_owned()),
        ]
    }

    /// The desk is done: its copies go.
    pub fn remove(self) {
        if let Err(err) = std::fs::remove_dir_all(&self.root) {
            tracing::warn!(%err, folder = %self.root.display(), "nested desk: its copies were not removed");
        }
    }
}

/// `desk-agent`, or `desk-stand-NAME`.
fn prefix(stand: Option<&str>) -> String {
    match stand {
        Some(name) => format!("desk-stand-{name}"),
        None => "desk-agent".into(),
    }
}

/// Remove the folders `<prefix>.<pid>` in `runtime` whose process is gone.
fn remove_left(runtime: &Path, prefix: &str) {
    for entry in std::fs::read_dir(runtime).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix(prefix)).and_then(|r| r.strip_prefix('.')).and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        if !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Copy the regular files of `from` up to [`COPY_MAX`] into `to`; folders
/// and anything unreadable are left out.
fn copy_small(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() && meta.len() <= COPY_MAX {
            if let Err(err) = std::fs::copy(entry.path(), to.join(entry.file_name())) {
                tracing::debug!(%err, file = %entry.path().display(), "nested desk: state file not copied");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-desk-home-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_desk_reads_and_writes_copies_of_the_users_files() {
        let top = temp("copies");
        let (settings, state, runtime) = (top.join("config/settings.json"), top.join("state"), top.join("run"));
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::create_dir_all(state.join("nova/agents")).unwrap();
        std::fs::write(&settings, r#"{"theme":"light"}"#).unwrap();
        std::fs::write(state.join("nova/brain-sidebar.json"), "[1]").unwrap();
        std::fs::write(state.join("nova/big.log"), vec![b'x'; COPY_MAX as usize + 1]).unwrap();
        let home = Home::set_up(Home::folder(&runtime, Some("fix"), 7), &settings, &state).unwrap();
        assert_eq!(home.root(), runtime.join("desk-stand-fix.7"));
        let env = home.environment();
        let copy = PathBuf::from(&env.iter().find(|(k, _)| *k == "NOVA_TEST_SETTINGS").unwrap().1);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), r#"{"theme":"light"}"#, "#1635: its apps read the desk's settings");
        let own_state = PathBuf::from(&env.iter().find(|(k, _)| *k == "XDG_STATE_HOME").unwrap().1);
        assert!(own_state.starts_with(home.root()), "#1181: its apps keep state in the copy");
        assert_eq!(std::fs::read_to_string(own_state.join("nova/brain-sidebar.json")).unwrap(), "[1]");
        assert!(!own_state.join("nova/big.log").exists() && !own_state.join("nova/agents").exists(), "only small files");
        let mode = std::fs::metadata(home.root()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        std::fs::write(&copy, r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), r#"{"theme":"light"}"#, "the user's file stays theirs");
        let root = home.root().to_owned();
        home.remove();
        assert!(!root.exists());
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_folder_a_killed_desk_left_goes_and_a_living_ones_stays() {
        let top = temp("left");
        let gone = top.join("desk-agent.4000000000");
        let living = top.join(format!("desk-agent.{}", std::process::id()));
        let stand = top.join("desk-stand-fix.4000000000");
        for d in [&gone, &living, &stand] {
            std::fs::create_dir_all(d).unwrap();
        }
        let home = Home::set_up(Home::folder(&top, None, 1), Path::new("/nonexistent"), &top.join("no-state")).unwrap();
        assert!(!gone.exists(), "its process is gone");
        assert!(living.exists(), "a desk that runs keeps its copies");
        assert!(stand.exists(), "another desk's are not this one's");
        assert!(!home.root().join(SETTINGS).exists(), "no settings of the user's: the defaults");
        home.remove();
        std::fs::remove_dir_all(&top).unwrap();
    }
}

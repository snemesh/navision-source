// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One keyring that the login password opens, as macOS has one login
//! keychain: `nova-keyring adopt` folds the stray keyrings that hold the
//! user's secrets into `login`, the one `pam_gnome_keyring` unlocks at login
//! (and changes with `passwd`), and makes it the `default` alias, where
//! programs store new secrets.
//!
//! Strays are the `default` keyring when it is not `login`, and any other
//! keyring labelled «Login»: libsecret creates one (`Login.keyring`) when a
//! program stores a secret before a login keyring exists, as happened on
//! the first NovaOS machine. Keyrings the user made and named stay.
//!
//! The run is careful: every keyring involved must be unlocked; the keyring
//! folder is copied aside first; of two items with the same attributes the
//! newer stays; a stray is deleted only after each of its items is found in
//! `login`.

use crate::secrets::{Collection, Secrets, Unreachable};
use std::path::{Path, PathBuf};

/// The login keyring's object path: gnome-keyring names collections by file.
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";
/// The in-memory keyring of the session: never folded.
const SESSION: &str = "/org/freedesktop/secrets/collection/session";

/// What to fold into what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub target: Collection,
    pub strays: Vec<Collection>,
    /// `default` points elsewhere now and must be moved to `login`.
    pub move_default: bool,
}

/// Why folding cannot start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No login keyring yet: `pam_gnome_keyring` makes it at a console login.
    NoLogin,
    /// Locked keyrings, by label: unlock them first.
    Locked(Vec<String>),
    Unreachable(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoLogin => write!(f, "Связки «login» ещё нет: она появится при входе в консоли после sudo scripts/install-keyring."),
            Refusal::Locked(l) => write!(f, "Сначала отоприте связки: {}", l.join(", ")),
            Refusal::Unreachable(e) => write!(f, "Связка ключей не ответила: {e}"),
        }
    }
}

impl From<Unreachable> for Refusal {
    fn from(e: Unreachable) -> Self {
        Refusal::Unreachable(e.0)
    }
}

fn is_stray(c: &Collection, default: Option<&str>) -> bool {
    let path = c.path.as_str();
    path != LOGIN && path != SESSION && (Some(path) == default || c.label.eq_ignore_ascii_case("login"))
}

/// What `adopt` would do with these keyrings and this `default` alias.
pub fn plan(collections: &[Collection], default: Option<&str>) -> Result<Plan, Refusal> {
    let target = collections.iter().find(|c| c.path.as_str() == LOGIN).cloned().ok_or(Refusal::NoLogin)?;
    let strays: Vec<Collection> = collections.iter().filter(|c| is_stray(c, default)).cloned().collect();
    let locked: Vec<String> = std::iter::once(&target).chain(&strays).filter(|c| c.locked).map(|c| format!("«{}» ({})", c.label, c.path.as_str())).collect();
    if !locked.is_empty() {
        return Err(Refusal::Locked(locked));
    }
    Ok(Plan { target, strays, move_default: default != Some(LOGIN) })
}

/// What a run did.
#[derive(Debug, Default)]
pub struct Report {
    pub copied: usize,
    /// Items `login` already had in a newer version.
    pub kept: usize,
    pub deleted: Vec<String>,
    pub backup: Option<PathBuf>,
}

/// Carries out `plan`; `keyrings` is the folder of keyring files, copied
/// to `backup` first.
pub fn run(s: &Secrets, plan: &Plan, keyrings: &Path, backup: &Path) -> Result<Report, Refusal> {
    let mut report = Report::default();
    copy_dir(keyrings, backup).map_err(|e| Refusal::Unreachable(format!("копия {} не удалась: {e}", keyrings.display())))?;
    report.backup = Some(backup.to_owned());
    let target = plan.target.path.as_ref();
    for stray in &plan.strays {
        let entries = s.entries(&stray.path.as_ref())?;
        for e in &entries {
            match s.modified_in(&target, &e.attributes)? {
                Some(theirs) if theirs >= e.modified => report.kept += 1,
                _ => {
                    s.store(&target, e)?;
                    report.copied += 1;
                }
            }
        }
        // Deleted only once every item of it is in login.
        for e in &entries {
            if s.modified_in(&target, &e.attributes)?.is_none() {
                return Err(Refusal::Unreachable(format!("«{}» не перенеслось в login; «{}» не удалена", e.label, stray.label)));
            }
        }
        if plan.move_default {
            s.set_alias("default", &target)?;
        }
        s.delete(&stray.path.as_ref())?;
        report.deleted.push(format!("«{}» ({})", stray.label, stray.path.as_str()));
    }
    if plan.move_default {
        s.set_alias("default", &target)?;
    }
    Ok(report)
}

/// A plain copy of the keyring folder (files only, kept private).
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().mode(0o700).create(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            let dest = to.join(entry.file_name());
            std::fs::copy(entry.path(), &dest)?;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::OwnedObjectPath;

    fn c(name: &str, label: &str, locked: bool) -> Collection {
        Collection { path: OwnedObjectPath::try_from(format!("/org/freedesktop/secrets/collection/{name}")).unwrap(), label: label.into(), locked }
    }

    #[test]
    fn the_stray_login_and_the_default_fold_into_login() {
        let all = [c("login", "Login", false), c("Login", "Login", false), c("session", "", false), c("work", "Work", false)];
        let p = plan(&all, Some("/org/freedesktop/secrets/collection/Login")).unwrap();
        assert_eq!(p.target, all[0]);
        assert_eq!(p.strays, vec![all[1].clone()], "session and a named keyring stay");
        assert!(p.move_default);
        let p = plan(&all, Some("/org/freedesktop/secrets/collection/work")).unwrap();
        assert_eq!(p.strays, vec![all[1].clone(), all[3].clone()], "the default keyring folds too");
    }

    #[test]
    fn nothing_to_do_when_login_is_the_default_alone() {
        let all = [c("login", "Login", false), c("session", "", false)];
        let p = plan(&all, Some(LOGIN)).unwrap();
        assert!(p.strays.is_empty() && !p.move_default);
    }

    #[test]
    fn locked_keyrings_and_a_missing_login_stop_it() {
        assert_eq!(plan(&[c("Login", "Login", false)], None), Err(Refusal::NoLogin));
        let all = [c("login", "Login", true), c("Login", "Login", true)];
        assert!(matches!(plan(&all, None), Err(Refusal::Locked(l)) if l.len() == 2));
    }

    #[test]
    fn the_backup_is_a_private_copy() {
        let dir = std::env::temp_dir().join(format!("nova-adopt-{}", std::process::id()));
        let (from, to) = (dir.join("keyrings"), dir.join("backup"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("login.keyring"), b"x").unwrap();
        copy_dir(&from, &to).unwrap();
        assert_eq!(std::fs::read(to.join("login.keyring")).unwrap(), b"x");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&to).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(copy_dir(&from, &to).is_err(), "an existing backup is never overwritten");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

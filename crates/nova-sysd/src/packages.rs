// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Removing installed programs: the package source of the service. Each
//! package manager is an adapter of [`nova_packages`]; a removal checks
//! first (apt must take nothing else along), then runs the manager's command
//! — through `nova-sudo` where it needs root, so NovaOS's polkit agent asks
//! for the password and the broker runs it (`docs/ROOT.md`) — and tells its
//! progress as it goes.

use crate::{
    program,
    source::{Poke, Source, Tell, Update},
};
use nova_packages::PackageSource;
use nova_system::{Change, Domain, Package, Packages, Part, Removal};
use std::path::{Path, PathBuf};

pub struct Removals {
    sources: Vec<Box<dyn PackageSource>>,
    tell: Option<Tell>,
    /// `nova-sudo`: the one built next to the service, else the one in `PATH`.
    sudo: Option<PathBuf>,
}

impl Removals {
    pub fn new() -> Self {
        let beside = std::env::current_exe().ok().map(|exe| exe.with_file_name(nova_root::SUDO));
        let sudo = beside.filter(|p| p.is_file()).or_else(|| on_path(nova_root::SUDO, std::env::var_os("PATH")));
        Self { sources: nova_packages::sources(), tell: None, sudo }
    }

    fn report(&self, removal: Option<Removal>) {
        if let Some(tell) = &self.tell {
            tell.tell(Update::Packages(Part::Ready(Packages { removal })));
        }
    }
}

impl Source for Removals {
    fn domain(&self) -> Domain {
        Domain::Packages
    }

    /// Nothing is under way between changes: they are made on this thread.
    fn read(&mut self) -> Update {
        Update::Packages(Part::Ready(Packages::default()))
    }

    fn watch(&mut self, _poke: Poke) {}

    fn tell(&mut self, tell: Tell) {
        self.tell = Some(tell);
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        let Change::Remove(package) = change else { return Err("not a removal".into()) };
        let source = self.sources.iter().find(|s| s.origin() == package.origin).ok_or_else(|| format!("{} не поддерживается", package.origin.name()))?;
        let at = |percent| Some(Removal { package: package.clone(), percent });
        self.report(at(None));
        remove(source.as_ref(), &package, self.sudo.as_deref(), |p| self.report(at(Some(p))))?;
        Ok(Some(Update::Packages(Part::Ready(Packages::default()))))
    }
}

/// The first file `name` in `path` that runs.
fn on_path(name: &str, path: Option<std::ffi::OsString>) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(&path?).map(|dir| dir.join(name)).find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// Removes `package` with `source`, `progress` hearing each percent; `sudo`
/// runs a removal that needs root.
fn remove(source: &dyn PackageSource, package: &Package, sudo: Option<&Path>, mut progress: impl FnMut(u8)) -> Result<(), String> {
    package.named_plainly()?;
    source.check(package)?;
    let mut argv = source.removal(package);
    if argv.first().is_some_and(|p| p == nova_packages::SUDO) {
        let sudo = sudo.ok_or("нет nova-sudo, чтобы получить права root: пересоберите NovaOS")?;
        argv[0] = sudo.to_string_lossy().into_owned();
    }
    tracing::info!(%package, "removing");
    program::stream(&argv, |line| {
        if let Some(p) = source.progress(line) {
            progress(p);
        }
    })
    .map_err(|err| plain(&err))
}

/// nova-sudo's refusals in the user's words; the rest as the manager said it.
fn plain(err: &str) -> String {
    match err.strip_prefix("nova-sudo:").map(str::trim) {
        Some(e) if e.starts_with("отказано") => "отказано: пароль не введён".into(),
        Some(e) if e.contains("nova-rootd") => "нужно установить nova-rootd: sudo scripts/install-root".into(),
        _ => err.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_packages::Origin;
    use std::path::Path;

    /// A manager whose "removal" is a shell script.
    struct Scripted(&'static str, Result<(), &'static str>);

    impl PackageSource for Scripted {
        fn origin(&self) -> Origin {
            Origin::Apt
        }
        fn owners(&self, _files: &[&Path]) -> Vec<(PathBuf, Package)> {
            Vec::new()
        }
        fn check(&self, _package: &Package) -> Result<(), String> {
            self.1.map_err(str::to_owned)
        }
        fn removal(&self, _package: &Package) -> Vec<String> {
            vec!["sh".into(), "-c".into(), self.0.into()]
        }
        fn progress(&self, line: &str) -> Option<u8> {
            nova_packages::Apt.progress(line)
        }
    }

    fn xterm() -> Package {
        Package::new(Origin::Apt, "xterm")
    }

    #[test]
    fn progress_is_heard_as_the_manager_prints_it() {
        let mut heard = Vec::new();
        let script = "echo Reading; echo pmstatus:xterm:0:Removing; echo pmstatus:xterm:66.6:Removing; echo pmstatus:xterm:100:Removed";
        assert_eq!(remove(&Scripted(script, Ok(())), &xterm(), None, |p| heard.push(p)), Ok(()));
        assert_eq!(heard, [0, 66, 100]);
    }

    #[test]
    fn a_refused_check_runs_nothing() {
        let err = remove(&Scripted("echo pmstatus:xterm:50:x", Err("вместе с xterm apt удалит ещё: a")), &xterm(), None, |_| panic!("ran"));
        assert_eq!(err, Err("вместе с xterm apt удалит ещё: a".into()));
    }

    #[test]
    fn a_name_that_is_no_name_runs_nothing() {
        let err = remove(&Scripted("echo pmstatus:x:50:x", Ok(())), &Package::new(Origin::Apt, "-o"), None, |_| panic!("ran"));
        assert!(err.is_err_and(|e| e.contains("не похоже на имя пакета")));
    }

    #[test]
    fn root_without_nova_sudo_is_not_tried() {
        let err = remove(&nova_packages::Snap, &Package::new(Origin::Snap, "code"), None, |_| {});
        assert!(err.unwrap_err().contains("нет nova-sudo"));
        assert_eq!(nova_packages::SUDO, nova_root::SUDO);
    }

    /// A removal that needs root: `nova-sudo sh -c script`.
    struct AsRoot(&'static str);

    impl PackageSource for AsRoot {
        fn origin(&self) -> Origin {
            Origin::Snap
        }
        fn owners(&self, _files: &[&Path]) -> Vec<(PathBuf, Package)> {
            Vec::new()
        }
        fn removal(&self, _package: &Package) -> Vec<String> {
            [nova_packages::SUDO, "sh", "-c", self.0].map(String::from).to_vec()
        }
    }

    #[test]
    fn root_goes_through_the_nova_sudo_found() {
        // env runs what follows it, as nova-sudo would as root.
        let env = Some(Path::new("/usr/bin/env"));
        let snap = Package::new(Origin::Snap, "code");
        assert_eq!(remove(&AsRoot("exit 0"), &snap, env, |_| {}), Ok(()));
        assert_eq!(remove(&AsRoot("echo 'nova-sudo: отказано' >&2; exit 1"), &snap, env, |_| {}), Err("отказано: пароль не введён".into()));
    }

    #[test]
    fn refusals_are_said_plainly() {
        assert_eq!(plain("nova-sudo: отказано"), "отказано: пароль не введён");
        assert_eq!(plain("nova-sudo: nova-rootd не установлен — выполните sudo scripts/install-root"), "нужно установить nova-rootd: sudo scripts/install-root");
        assert_eq!(plain("E: Unable to locate package x"), "E: Unable to locate package x");
    }

    #[test]
    fn a_program_is_found_in_path() {
        let path = Some("/nonexistent:/bin:/usr/bin".into());
        assert!(on_path("sh", path.clone()).is_some_and(|p| p.ends_with("sh")));
        assert_eq!(on_path("no-such-program-here", path), None);
        assert_eq!(on_path("sh", None), None);
    }

    #[test]
    fn the_progress_is_told_and_the_end_reported() {
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut source = Removals { sources: vec![Box::new(Scripted("echo pmstatus:xterm:50:x", Ok(())))], tell: None, sudo: None };
        let t = told.clone();
        source.tell(Tell::new(move |u| {
            t.lock().unwrap().push(u);
            true
        }));
        let end = source.apply(Change::Remove(xterm())).unwrap();
        assert_eq!(end, Some(Update::Packages(Part::Ready(Packages::default()))));
        let at = |percent| Update::Packages(Part::Ready(Packages { removal: Some(Removal { package: xterm(), percent }) }));
        assert_eq!(*told.lock().unwrap(), [at(None), at(Some(50))]);
        assert!(source.apply(Change::Remove(Package::new(Origin::Flatpak, "x"))).is_err(), "no flatpak here");
    }
}

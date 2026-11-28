// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a NovaOS program finds the programs that ship with it: in the
//! folder it was started from, not the one the kernel resolved.
//!
//! The installed release runs as `/usr/lib/novaos/current/target/release/…`
//! (docs/ROOT.md, stage 3), and `current` is a link that a new install
//! moves. `current_exe` names the release the process came from, so a
//! compositor started before an install would go on starting the old Files,
//! `nova-voxd` and the rest until it restarts. The path it was started by
//! (`argv[0]`) still goes through the link: the programs it starts after an
//! install are the new ones (scripts/apply-release counts on it), and a
//! spare build started as `previous/…` keeps to its own.

use std::path::{Path, PathBuf};

/// `name` next to the running program: in the folder of the path it was
/// started by when that is absolute and names it, else in the folder of
/// the executable. None when neither has it.
pub fn beside(name: &str) -> Option<PathBuf> {
    let argv0 = std::env::args_os().next().map(PathBuf::from);
    let exe = std::env::current_exe().ok();
    pick(argv0.as_deref(), exe.as_deref(), name, Path::is_file)
}

/// What `/proc/self/exe` adds to the path of a file since deleted.
const DELETED: &str = " (deleted)";

/// [`beside`] with what it looks at handed in.
fn pick(argv0: Option<&Path>, exe: Option<&Path>, name: &str, is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    // `argv[0]` is whatever the starter wrote: only an absolute path whose
    // last part is the program itself (not a bare name looked up on PATH,
    // not a relative path from a folder since left, not `exec -a` words).
    // Linux names an executable whose file is gone (a release a reinstall
    // replaced) «… (deleted)»: the program is still the one started.
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().trim_end_matches(DELETED).to_string());
    let started = argv0.filter(|a| a.is_absolute() && exe.is_some_and(|e| name_of(a) == name_of(e)));
    [started, exe]
        .into_iter()
        .flatten()
        .filter_map(|p| Some(p.parent()?.join(name)))
        .find(|p| is_file(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/usr/lib/novaos/releases/aaaa/target/release/nova-comp";
    const STARTED: &str = "/usr/lib/novaos/current/target/release/nova-comp";

    fn exists(files: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p| files.iter().any(|f| Path::new(f) == p)
    }

    #[test]
    fn an_installed_program_follows_the_current_link() {
        let files = exists(&["/usr/lib/novaos/current/target/release/nova-voxd", "/usr/lib/novaos/releases/aaaa/target/release/nova-voxd"]);
        let found = pick(Some(Path::new(STARTED)), Some(Path::new(EXE)), "nova-voxd", files);
        assert_eq!(found.as_deref(), Some(Path::new("/usr/lib/novaos/current/target/release/nova-voxd")));
    }

    #[test]
    fn without_it_there_the_executables_folder_has_it() {
        let files = exists(&["/usr/lib/novaos/releases/aaaa/target/release/nova-voxd"]);
        let found = pick(Some(Path::new(STARTED)), Some(Path::new(EXE)), "nova-voxd", files);
        assert_eq!(found.as_deref(), Some(Path::new("/usr/lib/novaos/releases/aaaa/target/release/nova-voxd")));
    }

    #[test]
    fn a_bare_relative_or_foreign_argv0_is_not_taken() {
        let files = exists(&["/x/nova-voxd", "nova-voxd", "target/release/nova-voxd", "/usr/lib/novaos/releases/aaaa/target/release/nova-voxd"]);
        for argv0 in ["nova-comp", "target/release/nova-comp", "/x/something-else"] {
            let found = pick(Some(Path::new(argv0)), Some(Path::new(EXE)), "nova-voxd", &files);
            assert_eq!(found.as_deref(), Some(Path::new("/usr/lib/novaos/releases/aaaa/target/release/nova-voxd")), "{argv0}");
        }
    }

    #[test]
    fn a_release_deleted_under_the_running_program_still_follows_the_link() {
        // A reinstall moved the release away and removed it: the kernel
        // names the executable «… (deleted)», and its folder is gone.
        let gone = "/usr/lib/novaos/releases/.old.747570/target/release/nova-comp (deleted)";
        let files = exists(&["/usr/lib/novaos/current/target/release/nova-brain"]);
        let found = pick(Some(Path::new(STARTED)), Some(Path::new(gone)), "nova-brain", files);
        assert_eq!(found.as_deref(), Some(Path::new("/usr/lib/novaos/current/target/release/nova-brain")));
    }

    #[test]
    fn nothing_beside_is_none() {
        assert_eq!(pick(Some(Path::new(STARTED)), Some(Path::new(EXE)), "nova-voxd", |_| false), None);
        assert_eq!(pick(None, None, "nova-voxd", |_| true), None);
    }
}

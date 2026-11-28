// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The folder Files opens at start or when started again: `--folder PATH`,
//! or a path or `file://` address as file managers are started for other
//! programs (`nova-files %U`: a browser's «Show in folder», `xdg-open`). A
//! file is kept: Files shows it selected in its folder.

use std::{
    ffi::OsString,
    path::{Component, Path, PathBuf},
};

/// The command line as Files takes it, for this window and for a running
/// one: as text (`uri::text_args`), a relative path (`nova-files .`,
/// `--folder Documents`) made whole from `cwd`, the launch's own folder.
/// A second launch's arguments go to the running window, whose folder is
/// another. Flags, `--view`'s value and addresses stay as they are.
pub fn args(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Vec<String> {
    let mut view_value = false;
    nova_paths::uri::text_args(args, cwd)
        .into_iter()
        .map(|a| {
            if std::mem::take(&mut view_value) || (a.starts_with('-') && a != "-") {
                view_value = a == "--view";
                return a;
            }
            match nova_paths::uri::path_or_uri(&a) {
                Some(path) if path.is_relative() => whole(&path, cwd),
                _ => a,
            }
        })
        .collect()
}

/// `path` (relative) under `cwd`, without its «.» parts; its address when
/// it is not UTF-8 (`cwd` need not be), which [`folder`] reads back.
fn whole(path: &Path, cwd: &Path) -> String {
    let path: PathBuf = cwd.components().chain(path.components().filter(|c| *c != Component::CurDir)).collect();
    path.to_str().map_or_else(|| nova_paths::uri::file_uri(&path), str::to_owned)
}

/// The folder `args` name, if any.
pub fn folder(args: &[String]) -> Option<PathBuf> {
    if let Some(i) = args.iter().position(|a| a == "--folder") {
        // An address only for a name that is not text (`uri::text_args`).
        return args.get(i + 1).map(|a| nova_paths::uri::file_path(a).unwrap_or_else(|| PathBuf::from(a)));
    }
    // The first argument that is neither a flag nor a flag's value.
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--view" {
            it.next();
        } else if !a.starts_with('-') {
            return nova_paths::uri::path_or_uri(a);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_folder_whose_name_is_not_utf8_comes_byte_for_byte() {
        use std::os::unix::ffi::OsStringExt;
        let name = std::ffi::OsString::from_vec(b"/mnt/old/d\xe9".to_vec());
        let cwd = std::path::Path::new("/");
        let text = |list: Vec<std::ffi::OsString>| nova_paths::uri::text_args(list, cwd);
        assert_eq!(folder(&text(vec![name.clone()])), Some(PathBuf::from(&name)));
        assert_eq!(folder(&text(vec!["--folder".into(), name.clone()])), Some(PathBuf::from(&name)));
    }

    #[test]
    fn a_folder_comes_by_flag_path_or_address() {
        assert_eq!(folder(&args(&["--folder", "/tmp"])), Some(PathBuf::from("/tmp")));
        assert_eq!(folder(&args(&["/srv/data"])), Some(PathBuf::from("/srv/data")));
        assert_eq!(folder(&args(&["--view", "list", "file:///home/u/%D0%97%D0%B0%D0%B3%D1%80%D1%83%D0%B7%D0%BA%D0%B8"])), Some(PathBuf::from("/home/u/Загрузки")));
        assert_eq!(folder(&args(&["file://localhost/home/u/My%20Docs"])), Some(PathBuf::from("/home/u/My Docs")));
        assert_eq!(folder(&args(&["--view", "list"])), None, "a flag's value is no folder");
        assert_eq!(folder(&args(&["file://server/share"])), None, "another host's files are not ours");
    }

    /// `nova-files .` or `nova-files Documents` from a terminal: the folder
    /// is the launch's own folder's, also for a running window, whose
    /// folder is another. Flags, their values and addresses stay.
    #[test]
    fn a_relative_folder_is_made_whole_from_the_launchs_folder() {
        let launch = |list: &[&str], cwd: &str| super::args(list.iter().map(OsString::from), Path::new(cwd));
        assert_eq!(folder(&launch(&["Documents"], "/home/u")), Some(PathBuf::from("/home/u/Documents")));
        assert_eq!(folder(&launch(&["."], "/home/u/projects")), Some(PathBuf::from("/home/u/projects")));
        assert_eq!(folder(&launch(&["./a/../b"], "/home/u")), Some(PathBuf::from("/home/u/a/../b")));
        assert_eq!(folder(&launch(&["--folder", "Загрузки"], "/home/u")), Some(PathBuf::from("/home/u/Загрузки")));
        assert_eq!(launch(&["--view", "list", "src"], "/w"), ["--view", "list", "/w/src"], "a flag's value stays");
        assert_eq!(launch(&["--view", "dual,max", "/srv", "file:///home/u/a%20b"], "/w"), ["--view", "dual,max", "/srv", "file:///home/u/a%20b"]);
        assert_eq!(launch(&["--folder", "file:///tmp"], "/w"), ["--folder", "file:///tmp"]);
        assert_eq!(launch(&["https://example.com/x"], "/w"), ["https://example.com/x"], "not a path: as it is");
        // A launch folder whose name is not UTF-8 comes as its address.
        use std::os::unix::ffi::OsStringExt;
        let odd = OsString::from_vec(b"/mnt/d\xe9".to_vec());
        let made = super::args([OsString::from("sub")], Path::new(&odd));
        assert_eq!(folder(&made), Some(Path::new(&odd).join("sub")));
    }

    #[test]
    fn a_file_is_kept_to_be_shown_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("nova-files-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("report.pdf");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(folder(&args(&[file.to_str().unwrap()])), Some(file.clone()));
        let _ = std::fs::remove_dir_all(dir);
    }
}

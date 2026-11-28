// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The standard user folders (xdg-user-dirs) as NovaOS keeps them, the way
//! macOS does: English names on disk (`~/Documents`) wherever
//! `user-dirs.dirs` says nothing else, Russian names in NovaOS's windows
//! («Документы»), and setting them up at login, so that no program has to
//! guess a folder and make a twin of it (`~/Изображения` beside `~/Pictures`).

use crate::xdg;
use std::{
    collections::HashMap,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// A standard folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standard {
    /// Its key in `user-dirs.dirs`: `PICTURES`.
    pub key: &'static str,
    /// Its name on disk in the home folder: `Pictures`.
    pub disk: &'static str,
    /// What NovaOS's windows call it: «Изображения».
    pub label: &'static str,
}

const fn standard(key: &'static str, disk: &'static str, label: &'static str) -> Standard {
    Standard { key, disk, label }
}

/// The standard folders, in the order xdg-user-dirs writes them.
pub const STANDARD: [Standard; 8] = [
    standard("DESKTOP", "Desktop", "Рабочий стол"),
    standard("DOWNLOAD", "Downloads", "Загрузки"),
    standard("TEMPLATES", "Templates", "Шаблоны"),
    standard("PUBLICSHARE", "Public", "Общедоступные"),
    standard("DOCUMENTS", "Documents", "Документы"),
    standard("MUSIC", "Music", "Музыка"),
    standard("PICTURES", "Pictures", "Изображения"),
    standard("VIDEOS", "Videos", "Видео"),
];

/// The standard folder by its key (`PICTURES`).
pub fn by_key(key: &str) -> Option<&'static Standard> {
    STANDARD.iter().find(|s| s.key == key)
}

/// The standard folder `key` by `dirs` (a read of `user-dirs.dirs`,
/// [`xdg::user_dirs`]), else by its name on disk in `home`. An unknown key
/// is the home folder itself.
pub fn folder_in(dirs: &HashMap<String, PathBuf>, home: &Path, key: &str) -> PathBuf {
    dirs.get(key).cloned().unwrap_or_else(|| by_key(key).map_or_else(|| home.to_owned(), |s| home.join(s.disk)))
}

/// What NovaOS's windows call `path`: «Документы» for the standard folder
/// it is by `dirs` (else by its name on disk in `home`), None for any other.
pub fn label_in(dirs: &HashMap<String, PathBuf>, home: &Path, path: &Path) -> Option<&'static str> {
    STANDARD.iter().find(|s| folder_in(dirs, home, s.key) == path).map(|s| s.label)
}

/// [`folder_in`] for this user. Reads `user-dirs.dirs`.
pub fn folder(key: &str) -> PathBuf {
    let home = xdg::home();
    folder_in(&xdg::user_dirs_of(&home), &home, key)
}

/// What [`set_up`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SetUp {
    /// `user-dirs.dirs` got the keys it lacked.
    pub written: bool,
    /// The folders made.
    pub made: Vec<PathBuf>,
    /// The folders that could not be made, and why.
    pub failed: Vec<(PathBuf, String)>,
}

/// Sets the standard folders up for this user ([`set_up_in`]). Blocks:
/// call it off the main thread.
pub fn set_up() -> io::Result<SetUp> {
    set_up_in(&xdg::user_dirs_file(), &xdg::home())
}

/// Sets the standard folders up: the keys `file` lacks are added with
/// their names on disk (the user's own lines stay as they are, a folder set
/// to the home folder, a desktop's way of saying "none", too), and a
/// folder the file names in `home` that is not there is made. Never moves,
/// renames or removes anything. An error is about the file; a folder that
/// cannot be made is in [`SetUp::failed`].
pub fn set_up_in(file: &Path, home: &Path) -> io::Result<SetUp> {
    let mut out = SetUp::default();
    // No home folder: nothing of a user's to set up.
    if home == Path::new("/") {
        return Ok(out);
    }
    let mut text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    let named = keys_in(&text);
    let lacking: String = STANDARD
        .iter()
        .filter(|s| !named.iter().any(|k| k == s.key))
        .map(|s| format!("XDG_{}_DIR=\"$HOME/{}\"\n", s.key, s.disk))
        .collect();
    if !lacking.is_empty() {
        if text.is_empty() {
            text.push_str("# The standard folders (xdg-user-dirs), written by NovaOS.\n");
        } else if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&lacking);
        crate::file::write_atomic(file, text.as_bytes())?;
        out.written = true;
    }
    let dirs = xdg::parse_user_dirs(&text, home);
    for s in STANDARD {
        let Some(dir) = dirs.get(s.key).filter(|d| d.starts_with(home)) else { continue };
        // Anything there, a dangling link too, is the user's: left alone.
        if dir.symlink_metadata().is_ok() {
            continue;
        }
        match std::fs::create_dir_all(dir) {
            Ok(()) => out.made.push(dir.clone()),
            Err(err) => out.failed.push((dir.clone(), err.to_string())),
        }
    }
    Ok(out)
}

/// The keys `user-dirs.dirs` text names (`PICTURES`), whatever their value.
fn keys_in(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('=')?.0.trim().strip_prefix("XDG_")?.strip_suffix("_DIR").map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-user-dirs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_folder_comes_from_the_file_else_by_its_name_on_disk() {
        let home = Path::new("/home/u");
        let dirs = HashMap::from([("PICTURES".to_owned(), PathBuf::from("/home/u/Фото"))]);
        assert_eq!(folder_in(&dirs, home, "PICTURES"), home.join("Фото"));
        assert_eq!(folder_in(&dirs, home, "VIDEOS"), home.join("Videos"));
        assert_eq!(folder_in(&dirs, home, "NOPE"), home);
        assert_eq!(by_key("DOWNLOAD").map(|s| s.label), Some("Загрузки"));
    }

    #[test]
    fn a_standard_folder_wears_its_russian_label() {
        let home = Path::new("/home/u");
        let dirs = HashMap::from([("PICTURES".to_owned(), PathBuf::from("/home/u/Фото"))]);
        assert_eq!(label_in(&dirs, home, &home.join("Фото")), Some("Изображения"));
        assert_eq!(label_in(&dirs, home, &home.join("Documents")), Some("Документы"));
        assert_eq!(label_in(&dirs, home, &home.join("Pictures")), None, "the pictures folder is Фото here");
        assert_eq!(label_in(&dirs, home, &home.join("projects")), None);
    }

    #[test]
    fn a_new_home_gets_the_file_and_every_folder() {
        let d = temp("new");
        let (home, file) = (d.join("home"), d.join("config/user-dirs.dirs"));
        std::fs::create_dir_all(&home).unwrap();
        let done = set_up_in(&file, &home).unwrap();
        assert!(done.written && done.failed.is_empty());
        assert_eq!(done.made.len(), STANDARD.len());
        assert!(home.join("Pictures").is_dir() && home.join("Desktop").is_dir());
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("XDG_PICTURES_DIR=\"$HOME/Pictures\"\n"), "{text}");
        assert_eq!(xdg::parse_user_dirs(&text, &home).len(), STANDARD.len());
        assert_eq!(set_up_in(&file, &home).unwrap(), SetUp::default(), "a second login changes nothing");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_users_own_lines_stay_and_only_lacking_keys_are_added() {
        let d = temp("own");
        let (home, file) = (d.join("home"), d.join("user-dirs.dirs"));
        std::fs::create_dir_all(home.join("Рабочий стол")).unwrap();
        let own = "# mine\nXDG_DESKTOP_DIR=\"$HOME/Рабочий стол\"\nXDG_TEMPLATES_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/srv/nova-user-dirs-music\"";
        std::fs::write(&file, own).unwrap();
        let done = set_up_in(&file, &home).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(&format!("{own}\n")), "kept as it was: {text}");
        assert!(!text.contains("Templates") && !text.contains("Music"), "a key set to home or elsewhere stays: {text}");
        assert!(text.contains("XDG_DOCUMENTS_DIR=\"$HOME/Documents\""));
        assert!(!home.join("Desktop").exists(), "the user's «Рабочий стол» is the desktop");
        assert!(!done.made.iter().any(|p| !p.starts_with(&home)), "nothing made outside home: {:?}", done.made);
        assert!(!Path::new("/srv/nova-user-dirs-music").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A name with `"` in it, escaped by xdg-user-dirs: the folder made is
    /// the one the line names, not a twin with backslashes in its name.
    #[test]
    fn an_escaped_quote_is_part_of_the_folders_name() {
        let d = temp("quote");
        let (home, file) = (d.join("home"), d.join("user-dirs.dirs"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(&file, "XDG_PICTURES_DIR=\"$HOME/Мои \\\"фото\\\"\"\n").unwrap();
        let done = set_up_in(&file, &home).unwrap();
        assert!(done.made.contains(&home.join("Мои \"фото\"")), "{:?}", done.made);
        assert!(!done.made.iter().any(|p| p.to_string_lossy().contains('\\')), "{:?}", done.made);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_is_in_the_way_is_left_alone() {
        let d = temp("way");
        let (home, file) = (d.join("home"), d.join("user-dirs.dirs"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("Videos"), "a file").unwrap();
        std::os::unix::fs::symlink(d.join("gone"), home.join("Music")).unwrap();
        let done = set_up_in(&file, &home).unwrap();
        assert!(home.join("Videos").is_file(), "a file is not replaced");
        assert!(!d.join("gone").exists(), "a dangling link is not followed");
        assert!(!done.made.contains(&home.join("Videos")) && !done.made.contains(&home.join("Music")));
        let _ = std::fs::remove_dir_all(&d);
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's folders by the XDG Base Directory spec: a variable that is
//! unset, empty or relative counts as unset, and its default under `$HOME`
//! is taken. NovaOS's own files live in `nova/` of the config folder.
//! Reads the environment (and `user-dirs.dirs` in [`user_dirs`]), nothing else.

use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// `$HOME`, or `/` without one.
pub fn home() -> PathBuf {
    absolute_var("HOME").unwrap_or_else(|| PathBuf::from("/"))
}

/// The variable a sandbox copy (`scripts/nova-sandbox`) names its own home
/// folder in: its agents live there, not in the user's (#704).
pub const SANDBOX_HOME: &str = "NOVA_SANDBOX_HOME";

/// A sandbox copy's own home folder, when this runs in one and it is there.
pub fn sandbox_home() -> Option<PathBuf> {
    absolute_var(SANDBOX_HOME).filter(|p| p.is_dir())
}

/// Where agents work: a sandbox copy's own home ([`sandbox_home`]), else [`home`].
pub fn agents_home() -> PathBuf {
    sandbox_home().unwrap_or_else(home)
}

/// `$XDG_CONFIG_HOME`, by default `~/.config`.
pub fn config_home() -> PathBuf {
    base("XDG_CONFIG_HOME", ".config")
}

/// `$XDG_DATA_HOME`, by default `~/.local/share`.
pub fn data_home() -> PathBuf {
    base("XDG_DATA_HOME", ".local/share")
}

/// `$XDG_STATE_HOME`, by default `~/.local/state`.
pub fn state_home() -> PathBuf {
    base("XDG_STATE_HOME", ".local/state")
}

/// `$XDG_CACHE_HOME`, by default `~/.cache`.
pub fn cache_home() -> PathBuf {
    base("XDG_CACHE_HOME", ".cache")
}

/// `$XDG_DATA_DIRS`, by default `/usr/local/share` and `/usr/share`.
pub fn data_dirs() -> Vec<PathBuf> {
    data_dirs_of(std::env::var_os("XDG_DATA_DIRS").as_deref())
}

/// The user's data folder, then the system's: where `.desktop` files,
/// icons and MIME data are looked for under `sub`, the user's first.
pub fn data_paths(sub: &str) -> Vec<PathBuf> {
    std::iter::once(data_home()).chain(data_dirs()).map(|d| d.join(sub)).collect()
}

/// NovaOS's file `name` in the config folder: `~/.config/nova/<name>`.
pub fn nova_config(name: &str) -> PathBuf {
    config_home().join("nova").join(name)
}

/// The compositor's settings, which apps read too: `~/.config/nova/settings.json`.
pub fn settings() -> PathBuf {
    // A nested desktop under another Linux account borrows only NovaOS's
    // appearance; that account keeps its own application configuration.
    absolute_var("NOVA_TEST_SETTINGS").unwrap_or_else(|| nova_config("settings.json"))
}

/// The standard folders of `user-dirs.dirs` (xdg-user-dirs) by key:
/// `DESKTOP`, `DOWNLOAD`, `PICTURES`… A folder set to the home folder
/// itself (a desktop's way of saying "none") is left out. Reads the file.
pub fn user_dirs() -> HashMap<String, PathBuf> {
    user_dirs_of(&home())
}

/// [`user_dirs`] with `$HOME` in the file meaning `home`.
pub fn user_dirs_of(home: &Path) -> HashMap<String, PathBuf> {
    let text = std::fs::read_to_string(user_dirs_file()).unwrap_or_default();
    parse_user_dirs(&text, home)
}

/// Where xdg-user-dirs keeps the standard folders: `~/.config/user-dirs.dirs`.
pub fn user_dirs_file() -> PathBuf {
    config_home().join("user-dirs.dirs")
}

/// The folder `key` (`PICTURES`) of `user-dirs.dirs` ([`user_dirs`]).
pub fn user_dir(key: &str) -> Option<PathBuf> {
    user_dirs().remove(key)
}

/// `path` with the home folder as `~`: `~/Документы/a.txt`.
pub fn tilde(path: impl AsRef<Path>) -> String {
    tilde_in(path.as_ref(), &home())
}

/// [`tilde`] with `home` as the home folder.
pub fn tilde_in(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if home != Path::new("/") && rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) if home != Path::new("/") => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// `~` and `~/…` in the home folder; any other path as it is.
pub fn expand_tilde(path: &str) -> PathBuf {
    expand_tilde_in(path, &home())
}

/// [`expand_tilde`] with `home` as the home folder.
pub fn expand_tilde_in(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(path),
    }
}

fn absolute_var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

fn base(var: &str, under_home: &str) -> PathBuf {
    absolute_var(var).unwrap_or_else(|| home().join(under_home))
}

fn data_dirs_of(var: Option<&OsStr>) -> Vec<PathBuf> {
    let dirs: Vec<PathBuf> = var.map(|v| std::env::split_paths(v).filter(|p| p.is_absolute()).collect()).unwrap_or_default();
    if dirs.is_empty() { vec![PathBuf::from("/usr/local/share"), PathBuf::from("/usr/share")] } else { dirs }
}

pub(crate) fn parse_user_dirs(text: &str, home: &Path) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let Some((key, value)) = line.split_once('=') else { continue };
        let Some(key) = key.trim().strip_prefix("XDG_").and_then(|k| k.strip_suffix("_DIR")) else { continue };
        let value = value.trim();
        // `$HOME` counts only as written, never escaped (`\$HOME`).
        let (at_home, rest) = match value.strip_prefix('"') {
            Some(quoted) => quoted.strip_prefix("$HOME").map_or((false, unescaped(quoted)), |rest| (true, unescaped(rest))),
            None => {
                let value = value.trim_matches('"');
                value.strip_prefix("$HOME").map_or((false, value.to_owned()), |rest| (true, rest.to_owned()))
            }
        };
        let path = match at_home {
            true => home.join(rest.trim_start_matches('/')),
            false if rest.starts_with('/') => PathBuf::from(rest),
            false => continue,
        };
        if path != home {
            out.insert(key.to_owned(), path);
        }
    }
    out
}

/// A quoted value of `user-dirs.dirs`, after its opening quote, as
/// xdg-user-dirs reads it (`xdg-user-dir-lookup.c`): a `\` takes the next
/// character as it is (`xdg-user-dirs-update` writes `\"`, `\\`, `\$`),
/// and the first bare `"` ends it.
fn unescaped(quoted: &str) -> String {
    let mut out = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => out.push(chars.next().unwrap_or('\\')),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dirs_default_and_skip_relative_ones() {
        let usr = vec![PathBuf::from("/usr/local/share"), PathBuf::from("/usr/share")];
        assert_eq!(data_dirs_of(None), usr);
        assert_eq!(data_dirs_of(Some(OsStr::new(""))), usr);
        assert_eq!(data_dirs_of(Some(OsStr::new("rel:also/rel"))), usr);
        assert_eq!(data_dirs_of(Some(OsStr::new("/opt/share::rel:/usr/share"))), [PathBuf::from("/opt/share"), PathBuf::from("/usr/share")]);
    }

    #[test]
    fn user_dirs_are_read_like_xdg_user_dirs_writes_them() {
        let text = "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Рабочий стол\"\nXDG_PICTURES_DIR=\"$HOME/Изображения\"\nXDG_TEMPLATES_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/srv/music\"\nXDG_VIDEOS_DIR=\"videos\"\n";
        let dirs = parse_user_dirs(text, Path::new("/home/u"));
        assert_eq!(dirs.get("PICTURES"), Some(&PathBuf::from("/home/u/Изображения")));
        assert_eq!(dirs.get("DESKTOP"), Some(&PathBuf::from("/home/u/Рабочий стол")));
        assert_eq!(dirs.get("MUSIC"), Some(&PathBuf::from("/srv/music")));
        assert_eq!(dirs.get("TEMPLATES"), None, "the home folder itself means none");
        assert_eq!(dirs.get("VIDEOS"), None, "a relative path is not a folder");
    }

    /// xdg-user-dirs-update writes `"`, `\` and `$` of a name escaped, as a
    /// shell reads them: the folder is the one the line names, not a twin
    /// with the backslashes in its name.
    #[test]
    fn escaped_characters_are_part_of_the_name() {
        let text = concat!(
            "XDG_PICTURES_DIR=\"$HOME/Мои \\\"фото\\\"\"\n",
            "XDG_MUSIC_DIR=\"$HOME/a\\\\b \\$x\"\n",
            "XDG_VIDEOS_DIR=\"/srv/\\\"v\\\"\"  # a comment after the quote\n",
            "XDG_DESKTOP_DIR=\"\\$HOME/x\"\n",
        );
        let dirs = parse_user_dirs(text, Path::new("/home/u"));
        assert_eq!(dirs.get("PICTURES"), Some(&PathBuf::from("/home/u/Мои \"фото\"")));
        assert_eq!(dirs.get("MUSIC"), Some(&PathBuf::from("/home/u/a\\b $x")));
        assert_eq!(dirs.get("VIDEOS"), Some(&PathBuf::from("/srv/\"v\"")), "the first bare quote ends the value");
        assert_eq!(dirs.get("DESKTOP"), None, "an escaped $HOME is no home folder, and a relative path no folder");
    }

    #[test]
    fn the_home_folder_is_a_tilde() {
        let home = Path::new("/home/u");
        assert_eq!(tilde_in(Path::new("/home/u/Документы/a.txt"), home), "~/Документы/a.txt");
        assert_eq!(tilde_in(home, home), "~");
        assert_eq!(tilde_in(Path::new("/home/user2/x"), home), "/home/user2/x", "a neighbour is not home");
        assert_eq!(tilde_in(Path::new("/etc"), Path::new("/")), "/etc", "no home: no tilde");
        assert_eq!(expand_tilde_in("~/a/b", home), PathBuf::from("/home/u/a/b"));
        assert_eq!(expand_tilde_in("~", home), home);
        assert_eq!(expand_tilde_in("~bob/x", home), PathBuf::from("~bob/x"), "another user's ~ is not ours");
        assert_eq!(expand_tilde_in("/etc", home), PathBuf::from("/etc"));
    }
}

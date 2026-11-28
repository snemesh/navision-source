// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which programs open a type of file, and which one does: macOS's «Open
//! with» on freedesktop's terms. A type's programs are the `.desktop`
//! files whose `MimeType=` names it; the default for every file of a type
//! is a line of the user's `mimeapps.list` (`[Default Applications]`, the
//! file `xdg-mime default` writes); one file's own program, chosen in its
//! «Свойства» as Finder's Get Info does, is an extended attribute on the
//! file ([`XATTR`]), as macOS keeps it in `com.apple.LaunchServices.OpenWith`.
//! `nova-open` asks the file first, then the type.
//!
//! The readers block (they read folders of `.desktop` files and start
//! `xdg-mime`): call them off any window's thread.

use crate::open::{application_dirs, chosen_default, mimeapps_paths};
#[cfg(target_os = "linux")]
use std::ffi::CString;
use std::io;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

/// The extended attribute that names one file's own program (a `.desktop` id).
pub const XATTR: &str = "user.nova.open-with";

/// A program that opens a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    /// Its `.desktop` file's name: `org.gnome.Loupe.desktop`.
    pub id: String,
    /// What it is called, in Russian where the file says it.
    pub name: String,
}

/// What a `.desktop` file says about opening files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    pub name: String,
    pub mime_types: Vec<String>,
    /// `Hidden=true`: deleted, as far as the user is concerned.
    pub hidden: bool,
    pub exec: Option<String>,
}

/// The `[Desktop Entry]` of a `.desktop` file: its name (`Name[ru_RU]`,
/// then `Name[ru]`, then `Name`, in whatever order the file has them), types and whether it is hidden.
/// None for one whose `TryExec=` program is not installed: the spec ignores it. Blocks: it looks.
pub fn parse_desktop(text: &str) -> Option<Desktop> {
    let mut section = "";
    let (mut name, mut ru, mut ru_ru, mut mime, mut hidden, mut exec) = (None, None, None, Vec::new(), false, None);
    let mut try_exec = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section != "[Desktop Entry]" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "Name" => name = Some(value.to_string()),
            "Name[ru]" => ru = Some(value.to_string()),
            "Name[ru_RU]" => ru_ru = Some(value.to_string()),
            "MimeType" => mime = value.split(';').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect(),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "Exec" => exec = Some(value.to_string()),
            "TryExec" => try_exec = Some(crate::open::unescape(value)),
            _ => {}
        }
    }
    if try_exec.is_some_and(|t| !crate::try_exec_found(&t)) {
        return None;
    }
    Some(Desktop { name: ru_ru.or(ru).or(name)?, mime_types: mime, hidden, exec })
}

/// Whether a `.desktop` file's `MimeType=` takes `mime` (`image/*` takes
/// every picture).
pub fn takes(types: &[String], mime: &str) -> bool {
    let major = mime.split('/').next().unwrap_or("");
    types.iter().any(|t| t == mime || t.strip_suffix("/*").is_some_and(|m| m == major))
}

/// The programs among `desktops` (id and text, the user's first: an id
/// seen again is the same program, shadowed) that open `mime`, by name.
/// Two files of one program (Chrome installs `google-chrome.desktop` and
/// `com.google.Chrome.desktop`, the same name and command) are one entry:
/// the one `prefer` names (the type's default, the file's own), else the
/// first.
pub fn handlers_of(desktops: impl IntoIterator<Item = (String, String)>, mime: &str, prefer: &[&str]) -> Vec<Handler> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<(Handler, String)> = Vec::new();
    for (id, text) in desktops.into_iter().filter(|(id, _)| seen.insert(id.clone())) {
        let Some(d) = parse_desktop(&text).filter(|d| !d.hidden && takes(&d.mime_types, mime)) else { continue };
        let Some(exec) = d.exec else { continue };
        match out.iter_mut().find(|(h, e)| h.name == d.name && *e == exec) {
            Some((twin, _)) => {
                if prefer.contains(&id.as_str()) && !prefer.contains(&twin.id.as_str()) {
                    twin.id = id;
                }
            }
            None => out.push((Handler { id, name: d.name }, exec)),
        }
    }
    let mut out: Vec<Handler> = out.into_iter().map(|(h, _)| h).collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Every `.desktop` file of the application folders, the user's first.
fn desktops() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for dir in application_dirs() {
        let Ok(list) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = list.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect();
        files.sort();
        for p in files {
            let (Some(id), Ok(text)) = (p.file_name().map(|n| n.to_string_lossy().into_owned()), std::fs::read_to_string(&p)) else { continue };
            out.push((id, text));
        }
    }
    out
}

/// The programs that open `mime`, twins as `prefer` says ([`handlers_of`]). Blocks.
pub fn handlers(mime: &str, prefer: &[&str]) -> Vec<Handler> {
    handlers_of(desktops(), mime, prefer)
}

/// The `.desktop` file of program `id`, the user's first. Blocks.
pub fn desktop(id: &str) -> Option<Desktop> {
    if id.contains('/') {
        return None;
    }
    application_dirs().into_iter().find_map(|d| std::fs::read_to_string(d.join(id)).ok()).and_then(|t| parse_desktop(&t))
}

/// What `xdg-mime ARGS…` prints, trimmed; empty when it fails.
fn xdg_mime(args: &[&std::ffi::OsStr]) -> String {
    Command::new("xdg-mime").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// The type of the file at `path`, as freedesktop's shared MIME info
/// says (by name and first bytes). Blocks.
pub fn mime_of(path: &Path) -> String {
    xdg_mime(&["query".as_ref(), "filetype".as_ref(), path.as_os_str()])
}

/// The program every file of `mime` opens with: the user's choice, else
/// the system's. Blocks.
pub fn default_for(mime: &str) -> Option<String> {
    let own = mimeapps_paths().iter().find_map(|p| std::fs::read_to_string(p).ok().and_then(|t| chosen_default(&t, mime)));
    own.or_else(|| Some(xdg_mime(&["query".as_ref(), "default".as_ref(), mime.as_ref()])).filter(|d| !d.is_empty()))
}

/// `mimeapps` with `id` the default for `mime`: its line in `[Default
/// Applications]` replaced or added, the section made when missing,
/// everything else as it was.
pub fn with_default(mimeapps: &str, mime: &str, id: &str) -> String {
    let line = format!("{mime}={id};");
    let mut out: Vec<String> = Vec::new();
    let (mut section, mut placed, mut seen) = (String::new(), false, false);
    for l in mimeapps.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            if section == "[Default Applications]" && !placed {
                // The section ends: the type was not in it.
                while out.last().is_some_and(|x| x.trim().is_empty()) {
                    out.pop();
                }
                out.push(line.clone());
                out.push(String::new());
                placed = true;
            }
            section = t.to_string();
            seen |= t == "[Default Applications]";
        } else if section == "[Default Applications]" && t.split_once('=').is_some_and(|(k, _)| k.trim() == mime) {
            if !placed {
                out.push(line.clone());
                placed = true;
            }
            continue;
        }
        out.push(l.to_string());
    }
    if !placed {
        if !seen {
            if out.last().is_some_and(|x| !x.trim().is_empty()) {
                out.push(String::new());
            }
            out.push("[Default Applications]".into());
        }
        out.push(line);
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// Make `id` the program every file of `mime` opens with, in the user's
/// own `mimeapps.list`.
pub fn set_default(mime: &str, id: &str) -> io::Result<()> {
    let path = nova_paths::xdg::config_home().join("mimeapps.list");
    let old = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    nova_paths::file::write_atomic(&path, with_default(&old, mime, id).as_bytes())
}

#[cfg(target_os = "linux")]
fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a NUL in the path"))
}

/// The program this one file opens with, when one was chosen for it.
#[cfg(target_os = "linux")]
pub fn file_choice(path: &Path) -> Option<String> {
    let (p, name) = (c_path(path).ok()?, CString::new(XATTR).ok()?);
    let mut buf = [0u8; 256];
    // SAFETY: both strings are NUL-terminated and live through the call;
    // the buffer's length is passed with it.
    let n = unsafe { libc::getxattr(p.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    let id = std::str::from_utf8(buf.get(..usize::try_from(n).ok()?)?).ok()?.trim();
    (!id.is_empty() && !id.contains('/')).then(|| id.to_string())
}

/// Choose the program this one file opens with; `None` goes back to its type's.
#[cfg(target_os = "linux")]
pub fn set_file_choice(path: &Path, id: Option<&str>) -> io::Result<()> {
    let (p, name) = (c_path(path)?, CString::new(XATTR)?);
    // SAFETY: as in `file_choice`: NUL-terminated strings, the value's length passed.
    let r = unsafe {
        match id {
            Some(id) => libc::setxattr(p.as_ptr(), name.as_ptr(), id.as_ptr().cast(), id.len(), 0),
            None => libc::removexattr(p.as_ptr(), name.as_ptr()),
        }
    };
    match (r, id) {
        (0, _) => Ok(()),
        // Nothing to remove: it was not set.
        (_, None) if io::Error::last_os_error().raw_os_error() == Some(libc::ENODATA) => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// No choice per file outside Linux (Linux's xattr calls; the crate builds
/// on macOS only for the types the Remote Navision client shares).
#[cfg(not(target_os = "linux"))]
pub fn file_choice(_path: &Path) -> Option<String> {
    None
}

#[cfg(not(target_os = "linux"))]
pub fn set_file_choice(_path: &Path, _id: Option<&str>) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUPE: &str = "[Desktop Entry]\nName=Image Viewer\nName[ru]=Просмотр изображений\nExec=loupe %U\nMimeType=image/jpeg;image/png;\n";

    #[test]
    fn a_types_programs_come_from_desktop_files_the_users_first() {
        let gimp = "[Desktop Entry]\nName=GIMP\nExec=gimp %U\nMimeType=image/*;\n[Desktop Action new]\nName=New\n";
        let gone = "[Desktop Entry]\nName=Old\nExec=old\nMimeType=image/png;\nHidden=true\n";
        let text = "[Desktop Entry]\nName=Gedit\nExec=gedit\nMimeType=text/plain;\n";
        let mine = "[Desktop Entry]\nName=My Loupe\nExec=loupe\nMimeType=text/plain;\n";
        let list = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let found = handlers_of(list(&[("org.gnome.Loupe.desktop", LOUPE), ("gimp.desktop", gimp), ("old.desktop", gone), ("gedit.desktop", text)]), "image/png", &[]);
        assert_eq!(found, vec![Handler { id: "gimp.desktop".into(), name: "GIMP".into() }, Handler { id: "org.gnome.Loupe.desktop".into(), name: "Просмотр изображений".into() }]);
        let shadowed = handlers_of(list(&[("org.gnome.Loupe.desktop", mine), ("org.gnome.Loupe.desktop", LOUPE)]), "image/png", &[]);
        assert!(shadowed.is_empty(), "the user's copy wins, and it opens text");
        assert!(takes(&["image/*".into()], "image/webp") && !takes(&["image/*".into()], "text/plain"));
    }

    /// «Открыть в программе» offers programs that are there: by the Desktop
    /// Entry spec an entry whose `TryExec=` is not found is ignored (an app
    /// removed, its `.desktop` file left in ~/.local). One whose `TryExec=`
    /// is found, or that has none, is as before.
    #[test]
    fn an_entry_whose_try_exec_is_missing_is_no_handler() {
        let entry = |try_exec: &str| format!("[Desktop Entry]\nName=P\n{try_exec}Exec=p %U\nMimeType=image/png;\n");
        let ids = |try_exec: &str| handlers_of(vec![("p.desktop".to_string(), entry(try_exec))], "image/png", &[]).len();
        assert_eq!(ids("TryExec=/nonexistent/nova-launch-gone\n"), 0, "a program that is not installed");
        assert_eq!(ids("TryExec=nova-launch-gone-from-path\n"), 0, "nor in PATH");
        assert_eq!(ids("TryExec=/bin/sh\n"), 1, "a program that is there");
        assert_eq!(ids("TryExec=sh\n"), 1, "found in PATH");
        assert_eq!(ids(""), 1, "no TryExec: as before");
        assert!(parse_desktop(&entry("TryExec=/nonexistent/nova-launch-gone\n")).is_none(), "nor is its name looked up");
    }

    /// `Name[ru_RU]` is more specific than `Name[ru]`, whatever their order.
    #[test]
    fn the_regional_name_wins_over_the_language_one() {
        for text in ["Name[ru_RU]=Точнее\nName[ru]=Общее", "Name[ru]=Общее\nName[ru_RU]=Точнее"] {
            let d = parse_desktop(&format!("[Desktop Entry]\nName=X\n{text}\nExec=x\n")).unwrap();
            assert_eq!(d.name, "Точнее");
        }
    }

    #[test]
    fn two_files_of_one_program_are_one_entry_the_default_kept() {
        let chrome = "[Desktop Entry]\nName=Google Chrome\nExec=/usr/bin/google-chrome-stable %U\nMimeType=image/png;\n";
        let list = || vec![("com.google.Chrome.desktop".to_string(), chrome.to_string()), ("google-chrome.desktop".to_string(), chrome.to_string()), ("org.gnome.Loupe.desktop".to_string(), LOUPE.to_string())];
        let ids = |prefer: &[&str]| handlers_of(list(), "image/png", prefer).into_iter().map(|h| h.id).collect::<Vec<_>>();
        assert_eq!(ids(&[]), ["com.google.Chrome.desktop", "org.gnome.Loupe.desktop"]);
        assert_eq!(ids(&["google-chrome.desktop"]), ["google-chrome.desktop", "org.gnome.Loupe.desktop"], "the one the type opens with");
        let other = "[Desktop Entry]\nName=Google Chrome\nExec=/opt/chrome-beta %U\nMimeType=image/png;\n";
        assert_eq!(handlers_of(vec![("a.desktop".into(), chrome.into()), ("b.desktop".into(), other.into())], "image/png", &[]).len(), 2, "another command is another program");
    }

    #[test]
    fn a_default_is_one_line_of_the_list_the_rest_kept() {
        let list = "[Added Associations]\nimage/png=gimp.desktop;\n\n[Default Applications]\ntext/plain=gedit.desktop\nimage/png=google-chrome.desktop;\n";
        let new = with_default(list, "image/png", "nova-view.desktop");
        assert_eq!(new, "[Added Associations]\nimage/png=gimp.desktop;\n\n[Default Applications]\ntext/plain=gedit.desktop\nimage/png=nova-view.desktop;\n");
        assert_eq!(chosen_default(&new, "image/png").as_deref(), Some("nova-view.desktop"));
        let added = with_default("[Default Applications]\ntext/plain=gedit.desktop\n\n[Added Associations]\nx=y\n", "image/png", "v.desktop");
        assert_eq!(added, "[Default Applications]\ntext/plain=gedit.desktop\nimage/png=v.desktop;\n\n[Added Associations]\nx=y\n");
        assert_eq!(with_default("", "image/png", "v.desktop"), "[Default Applications]\nimage/png=v.desktop;\n");
        assert_eq!(with_default("[Added Associations]\na=b\n", "image/png", "v.desktop"), "[Added Associations]\na=b\n\n[Default Applications]\nimage/png=v.desktop;\n");
    }

    #[test]
    fn one_files_program_is_kept_on_the_file() {
        let dir = std::env::temp_dir().join(format!("nova-launch-assoc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("photo.jpg");
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(file_choice(&f), None);
        match set_file_choice(&f, Some("gimp.desktop")) {
            // A file system without user attributes (tmpfs on old kernels).
            Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) => {}
            r => {
                r.unwrap();
                assert_eq!(file_choice(&f).as_deref(), Some("gimp.desktop"));
                set_file_choice(&f, None).unwrap();
                assert_eq!(file_choice(&f), None);
                set_file_choice(&f, None).unwrap();
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! New files and folders: "Новая папка", "Новый документ.txt" or a copy
//! of a template from the XDG Templates folder, always at a free name
//! ("Новая папка 2", "Новый документ 2.txt") and never over anything.

use super::list::natural_cmp;
use super::*;

/// Most templates offered in a menu.
const MAX_TEMPLATES: usize = 64;

/// A name the user typed, refused when it cannot be a file name.
fn checked(name: &str) -> io::Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.contains('\0') || name == "." || name == ".." {
        return Err(invalid("недопустимое имя"));
    }
    Ok(name)
}

/// "name" (n = 1), "name 2", "name 3"… with the number before the
/// extension when `ext` (files): "отчёт.txt" → "отчёт 2.txt".
fn numbered(name: &str, n: u64, ext: bool) -> OsString {
    match n {
        0 | 1 => OsString::from(name),
        _ => with_tail(OsStr::new(name), &format!(" {n}"), NAME_MAX, ext),
    }
}

/// Create "Новая папка" (or "Новая папка 2"…) in `dir`.
pub fn new_folder(dir: &Path) -> io::Result<PathBuf> {
    new_folder_named(dir, "Новая папка")
}

/// Create the folder `name` in `dir`, or "`name` 2", "`name` 3"… when
/// taken. A folder's name has no extension: the number goes at the end.
pub fn new_folder_named(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let name = checked(name)?;
    for n in 1.. {
        let p = dir.join(numbered(name, n, false));
        match fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "нет свободного имени"))
}

/// Create a file at a free name for `name` in `dir` ("Новый документ.txt",
/// "Новый документ 2.txt"…): empty, or with the contents and permissions of
/// `template` (setuid and setgid left out). The new file is created
/// exclusively, so nothing that has the name — not even a dangling link —
/// is written through; a template that fails half way leaves no file.
pub fn new_file(dir: &Path, name: &str, template: Option<&Path>) -> io::Result<PathBuf> {
    let name = checked(name)?;
    // The template is opened before anything is made, non-blocking and
    // checked: a pipe would block the copy, a folder cannot be one.
    let source = match template {
        Some(t) => {
            let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(t)?;
            let meta = f.metadata()?;
            if !meta.is_file() {
                return Err(invalid("шаблон — не обычный файл"));
            }
            Some((f, meta.permissions().mode() & 0o777))
        }
        None => None,
    };
    for n in 1.. {
        let p = dir.join(numbered(name, n, true));
        let mode = source.as_ref().map_or(0o666, |(_, m)| *m);
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&p) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Some((from, mode)) = &source {
            // The mode the file was made with went through the umask; the
            // template's own permissions are what a copy of it carries.
            let filled = io::copy(&mut &*from, &mut file).and_then(|_| file.set_permissions(fs::Permissions::from_mode(*mode)));
            if let Err(e) = filled {
                drop(file);
                let _ = fs::remove_file(&p);
                return Err(e);
            }
        }
        return Ok(p);
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "нет свободного имени"))
}

/// A new file holding `bytes` (a pasted picture) at a free name for
/// `name` in `dir`, created exclusively; a failed write leaves no file.
pub fn save_new(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let name = checked(name)?;
    for n in 1.. {
        let p = dir.join(numbered(name, n, true));
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).mode(0o666).open(&p) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = io::Write::write_all(&mut file, bytes) {
            drop(file);
            let _ = fs::remove_file(&p);
            return Err(e);
        }
        return Ok(p);
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "нет свободного имени"))
}

/// Files in the templates folder `dir` (`XDG_TEMPLATES_DIR`) that can
/// become new documents: regular files (links followed), not hidden, in
/// natural order, at most 64. No folder: none.
pub fn templates(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            (!name.starts_with('.') && fs::metadata(&path).is_ok_and(|m| m.is_file())).then_some((name, path))
        })
        .collect();
    out.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    out.truncate(MAX_TEMPLATES);
    out.into_iter().map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-create-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn name(p: &Path) -> &str {
        p.file_name().unwrap().to_str().unwrap()
    }

    #[test]
    fn folders_get_numbers_at_the_end() {
        let d = tmp("folders");
        assert_eq!(name(&new_folder(&d).unwrap()), "Новая папка");
        assert_eq!(name(&new_folder(&d).unwrap()), "Новая папка 2");
        assert_eq!(name(&new_folder_named(&d, "v1.2").unwrap()), "v1.2");
        assert_eq!(name(&new_folder_named(&d, "v1.2").unwrap()), "v1.2 2", "a folder's dot is not an extension");
        assert!(new_folder_named(&d, "a/b").is_err() && new_folder_named(&d, " ").is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn new_files_take_free_names_before_the_extension() {
        let d = tmp("files");
        let a = new_file(&d, "Новый документ.txt", None).unwrap();
        assert_eq!(name(&a), "Новый документ.txt");
        assert_eq!(fs::metadata(&a).unwrap().len(), 0);
        assert_eq!(name(&new_file(&d, "Новый документ.txt", None).unwrap()), "Новый документ 2.txt");
        // A dangling link at the name is taken, never written through.
        std::os::unix::fs::symlink(d.join("nowhere"), d.join("x.md")).unwrap();
        assert_eq!(name(&new_file(&d, "x.md", None).unwrap()), "x 2.md");
        assert!(!d.join("nowhere").exists());
        assert_eq!(name(&new_file(&d, ".env", None).unwrap()), ".env");
        assert_eq!(name(&new_file(&d, ".env", None).unwrap()), ".env 2");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn new_files_can_number_a_name_with_an_extension_at_the_limit() {
        let d = tmp("long-ext");
        let long = format!("a.{}x", "ж".repeat(126));
        fs::write(d.join(&long), "original").unwrap();

        let made = new_file(&d, &long, None).unwrap();
        let expected = format!("a.{} 2", "ж".repeat(125));
        assert_eq!(name(&made), expected);
        assert_eq!(fs::read(d.join(long)).unwrap(), b"original");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_template_gives_its_contents_and_mode() {
        let d = tmp("template");
        let t = d.join("Скрипт.sh");
        fs::write(&t, "#!/bin/sh\necho hi\n").unwrap();
        fs::set_permissions(&t, fs::Permissions::from_mode(0o4750)).unwrap();
        let out = d.join("out");
        fs::create_dir(&out).unwrap();
        let made = new_file(&out, "Скрипт.sh", Some(&t)).unwrap();
        assert_eq!(fs::read_to_string(&made).unwrap(), "#!/bin/sh\necho hi\n");
        assert_eq!(fs::metadata(&made).unwrap().permissions().mode() & 0o7777, 0o750, "no setuid");
        assert!(new_file(&out, "dir", Some(&d)).is_err(), "a folder is no template");
        assert!(!out.join("dir").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn templates_are_visible_files_in_natural_order() {
        let d = tmp("templates");
        for f in ["doc10.odt", "doc2.odt", ".hidden", "Таблица.ods"] {
            fs::write(d.join(f), "x").unwrap();
        }
        fs::create_dir(d.join("folder")).unwrap();
        std::os::unix::fs::symlink(d.join("doc2.odt"), d.join("link.odt")).unwrap();
        std::os::unix::fs::symlink(d.join("gone"), d.join("broken.odt")).unwrap();
        let names: Vec<String> = templates(&d).iter().map(|p| name(p).to_owned()).collect();
        assert_eq!(names, ["doc2.odt", "doc10.odt", "link.odt", "Таблица.ods"]);
        assert!(templates(&d.join("missing")).is_empty());
        fs::remove_dir_all(d).unwrap();
    }
}

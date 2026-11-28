// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Installed programs for the "Программы" window, and the program behind a
//! window: read from the freedesktop `.desktop` files that Ubuntu packages
//! (and apps like Telegram) install ([`desktop`]), shown as the rules say
//! ([`rules`], the user's kept in a [`store`]), each with the package that
//! installed it ([`nova_packages`]).

mod desktop;
mod icons;
pub mod rules;
pub mod store;

use icons::find_icon;
use nova_packages::Package;
use rules::Rule;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppEntry {
    /// Its `.desktop` file's name (`steam.desktop`): what rules name it by.
    pub id: String,
    pub file: PathBuf,
    pub name: String,
    /// Program and arguments, with the `%u`-style field codes removed.
    pub exec: Vec<String>,
    pub icon: Option<PathBuf>,
    /// `StartupWMClass`: the app id of its windows, where it is not the
    /// file's name.
    pub wm_class: Option<String>,
    /// A rule hides it: «Программы» lists it only with «Показать скрытые».
    pub hidden: bool,
    /// NovaOS's own rules hide it (whatever the user chose).
    pub default_hidden: bool,
    /// The package that installed it, when a package source knows.
    pub package: Option<Package>,
    /// Other names it answers to in the command bar ([`desktop::Entry::keywords`]).
    pub keywords: Vec<String>,
}

/// Every program a user would launch, hidden ones too, sorted by name;
/// `owners` names the packages of their files. Reads folders (and `owners`
/// may ask a package manager): for a worker thread.
pub fn scan(rules: &[Rule], owners: impl FnOnce(&[&Path]) -> HashMap<PathBuf, Package>) -> Vec<AppEntry> {
    let data = data_dirs();
    let icon_dirs: Vec<PathBuf> = data.iter().map(|d| d.join("icons")).collect();
    scan_dirs(&app_dirs(&data), &icon_dirs, &lang(), rules, own(), owners)
}

/// The programs of `.desktop` files in `dirs`, then NovaOS's `own` ones.
fn scan_dirs(
    dirs: &[PathBuf],
    icon_dirs: &[PathBuf],
    lang: &str,
    rules: &[Rule],
    own: Vec<AppEntry>,
    owners: impl FnOnce(&[&Path]) -> HashMap<PathBuf, Package>,
) -> Vec<AppEntry> {
    let builtin = rules::builtin();
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(read) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<PathBuf> = read.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect();
        files.sort();
        for path in files {
            // The first directory with a given file wins (the user's own overrides the system's).
            let id = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if !ids.insert(id.clone()) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Some(entry) = desktop::read_entry(&text, lang, true) else { continue };
            let look = rules::look(rules, &id, &entry.name, Path::exists);
            let default_hidden = rules::look(&builtin, &id, &entry.name, Path::exists).hidden;
            let name = look.name.clone().unwrap_or(entry.name);
            // Two files for one program (Chrome ships two) show once; a hidden one takes no name.
            if !look.hidden && !names.insert(name.to_lowercase()) {
                continue;
            }
            let icon = icon_of(look.icon.as_deref(), entry.icon, icon_dirs);
            apps.push(AppEntry { id, file: path, name, exec: entry.exec, icon, wm_class: entry.wm_class, hidden: look.hidden, default_hidden, package: None, keywords: entry.keywords });
        }
    }
    for mut app in own {
        let look = rules::look(rules, &app.id, &app.name, Path::exists);
        app.hidden = look.hidden;
        if look.hidden || names.insert(app.name.to_lowercase()) {
            apps.push(app);
        }
    }
    let files: Vec<&Path> = apps.iter().map(|a| a.file.as_path()).filter(|f| !f.as_os_str().is_empty()).collect();
    let mut owned = owners(&files);
    for app in &mut apps {
        app.package = owned.remove(&app.file);
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// NovaOS's own apps that «Программы» and the command bar list though no
/// .desktop file shown in launchers names them («Диски»; «Просмотр», whose
/// file `nova-portals` writes hidden, for opening pictures only, #963):
/// they live next to the compositor, and their app id is their program's
/// name, so the launcher shows their own face. Rules name them by that
/// program.
pub fn own() -> Vec<AppEntry> {
    [("Диски", "nova-disks"), ("Просмотр", "nova-view")]
        .into_iter()
        .map(|(name, bin)| AppEntry {
            id: bin.into(),
            name: name.into(),
            exec: vec![nova_launch::sibling(bin).to_string_lossy().into_owned()],
            wm_class: Some(bin.into()),
            ..Default::default()
        })
        .collect()
}

/// The icon file a program shows: the one its rules give (none when they
/// give an empty one), else its own.
fn icon_of(rule: Option<&str>, own: Option<PathBuf>, icon_dirs: &[PathBuf]) -> Option<PathBuf> {
    let own = || own.and_then(|i| find_icon(&i.to_string_lossy(), icon_dirs));
    match rule {
        Some("") => None,
        Some(icon) => find_icon(icon, icon_dirs).or_else(own),
        None => own(),
    }
}

/// The program whose windows have `app_id`, its icon file found: the
/// .desktop file of that name (Telegram's `org.telegram.desktop._1f2e….desktop`),
/// else one that names it its `StartupWMClass`. Entries hidden from the
/// launcher count too. Reads folders: for a worker thread.
pub fn find(app_id: &str) -> Option<AppEntry> {
    let lang = lang();
    let data = data_dirs();
    let dirs = app_dirs(&data);
    let read = |path: PathBuf| {
        let entry = std::fs::read_to_string(&path).ok().and_then(|text| desktop::read_entry(&text, &lang, false))?;
        Some((path, entry))
    };
    let named = dirs.iter().find_map(|d| read(d.join(format!("{app_id}.desktop"))));
    let (file, entry) = named.or_else(|| {
        dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|r| r.flatten()).find_map(|e| {
            let path = e.path();
            let stem = path.file_stem()?.to_str()?.to_owned();
            read(path).filter(|(_, entry)| names(&stem, entry, app_id))
        })
    })?;
    let icon_dirs: Vec<PathBuf> = data.iter().map(|d| d.join("icons")).collect();
    let id = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // NovaOS's own names and icons (the user's choices are the launcher's).
    let look = rules::look(&rules::builtin(), &id, &entry.name, Path::exists);
    Some(AppEntry {
        icon: icon_of(look.icon.as_deref(), entry.icon, &icon_dirs),
        name: look.name.unwrap_or(entry.name),
        id,
        file,
        exec: entry.exec,
        wm_class: entry.wm_class,
        ..Default::default()
    })
}

/// Whether the entry of the file `stem`.desktop is the program of `app_id`.
fn names(stem: &str, entry: &desktop::Entry, app_id: &str) -> bool {
    stem.eq_ignore_ascii_case(app_id) || entry.wm_class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(app_id))
}

/// The language of names, from the locale (`ru_RU.UTF-8` → `ru`).
fn lang() -> String {
    let lang = std::env::var("LC_MESSAGES").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    lang.split(['_', '.', '@']).next().unwrap_or("").to_owned()
}

/// Where .desktop files are: `applications` of every data folder, and snaps'.
fn app_dirs(data: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = data.iter().map(|d| d.join("applications")).collect();
    dirs.push("/var/lib/snapd/desktop/applications".into());
    dirs
}

/// `$XDG_DATA_HOME` first, then `$XDG_DATA_DIRS`.
fn data_dirs() -> Vec<PathBuf> {
    std::iter::once(nova_paths::xdg::data_home()).chain(nova_paths::xdg::data_dirs()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_packages::Origin;

    #[test]
    fn a_window_finds_its_program_by_file_name_or_wm_class() {
        let text = "[Desktop Entry]\nType=Application\nName=Telegram\nExec=tg\nIcon=org.telegram.desktop\nStartupWMClass=TelegramDesktop\nNoDisplay=true\n";
        let entry = desktop::read_entry(text, "", false).unwrap();
        assert!(names("org.telegram.desktop._1f", &entry, "org.telegram.desktop._1f"));
        assert!(names("telegram", &entry, "telegramdesktop"), "the class, in any case");
        assert!(!names("telegram", &entry, "org.telegram.desktop._2a"));
    }

    #[test]
    fn novaos_own_apps_are_listed_by_their_program() {
        let disks = own().into_iter().find(|a| a.name == "Диски").expect("«Диски» is listed");
        assert!(disks.exec[0].ends_with("nova-disks"));
        assert_eq!(disks.wm_class.as_deref(), Some("nova-disks"));
        let hide = [Rule { app: "nova-disks".into(), hide: Some(true), ..Default::default() }];
        let apps = scan_dirs(&[], &[], "", &hide, own(), |_| HashMap::new());
        assert!(apps.iter().any(|a| a.name == "Диски" && a.hidden), "a rule hides it too");
        // #963: the viewer's own .desktop file is hidden from launchers, it is still found.
        let view = own().into_iter().find(|a| a.name == "Просмотр").expect("«Просмотр» is listed");
        assert!(view.exec[0].ends_with("nova-view") && view.wm_class.as_deref() == Some("nova-view"));
    }

    #[test]
    fn a_rule_gives_an_icon_or_takes_it_away() {
        let own = Some(PathBuf::from("/nonexistent/own.png"));
        assert_eq!(icon_of(Some(""), own.clone(), &[]), None);
        assert_eq!(icon_of(None, Some(PathBuf::from("/bin/sh")), &[]), Some(PathBuf::from("/bin/sh")), "a path as is");
        assert_eq!(icon_of(Some("/bin/sh"), own, &[]), Some(PathBuf::from("/bin/sh")));
    }

    /// `files` (name, text) in a folder of their own.
    fn folder(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-scan-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        dir
    }

    fn app(name: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec={}\n", name.to_lowercase())
    }

    #[test]
    fn the_rules_name_and_hide_and_every_program_gets_its_package() {
        let (foot, xterm, chrome) = (app("Foot"), app("XTerm"), app("Google Chrome"));
        let user = folder("user", &[("google-chrome.desktop", &chrome)]);
        let system = folder("system", &[("foot.desktop", &foot), ("debian-xterm.desktop", &xterm), ("google-chrome.desktop", &app("Chrome old")), ("com.google.Chrome.desktop", &chrome)]);
        let owners = |files: &[&Path]| {
            files.iter().filter(|f| f.starts_with(&system)).map(|f| (f.to_path_buf(), Package::new(Origin::Apt, f.file_stem().unwrap().to_str().unwrap()))).collect()
        };
        let apps = scan_dirs(&[user.clone(), system.clone()], &[], "", &rules::builtin(), Vec::new(), owners);
        let shown: Vec<(&str, bool)> = apps.iter().map(|a| (a.name.as_str(), a.hidden)).collect();
        assert_eq!(shown, [("Google Chrome", false), ("XTerm", true), ("Терминал", false)], "the user's Chrome wins, its twin shows once");
        assert_eq!(apps[2].package, Some(Package::new(Origin::Apt, "foot")));
        assert_eq!(apps[0].package, None, "the user's own file is no package's");
        assert_eq!((apps[1].id.as_str(), apps[1].file.clone()), ("debian-xterm.desktop", system.join("debian-xterm.desktop")));
        std::fs::remove_dir_all(user).unwrap();
        std::fs::remove_dir_all(system).unwrap();
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The installed apps, read off the main thread: for the «Программы»
//! window on every opening (a thread of its own scans them, asks the
//! package managers whose they are and decodes their icons, so the frame
//! only ever sees finished bitmaps; icons and packages of the last list go
//! along to the next scan, so an opening decodes and asks only about new
//! ones), and for the control socket's requests about apps, which are
//! answered once the scan is done.

use crate::{programs::apps::AppEntry, state::NovaState};
use nova_ipc::{AppInfo, Message, Request};
use nova_packages::Package;
use nova_render::Bitmap;
use nova_shell_ui::{Action, LauncherApp, SettingsAction};
use smithay::reexports::calloop::channel;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Pixels per side of a decoded icon: the window's 64 px at 2×.
const ICON_PX: u32 = 128;

/// What a scan found: each app with its icon.
type Found = Vec<(AppEntry, Option<Bitmap>)>;

/// What a control socket's client asked of the installed apps.
pub enum Ask {
    /// The names of those «Программы» shows.
    List,
    /// Every one, hidden ones too, with its file and package.
    Info,
    /// Start the one called so (any case), else the first whose name holds it.
    Launch(String),
    /// Hide the one called so (or of this `.desktop` file), or show it.
    Hide(String, bool),
    /// List hidden ones too in «Программы», or not.
    ShowHidden(bool),
    /// Remove the one called so (or of this `.desktop` file).
    Remove(String),
}

impl Ask {
    /// What `req` asks; `None` for a request about something else.
    pub fn of(req: Request) -> Option<Ask> {
        Some(match req {
            Request::Apps => Ask::List,
            Request::AppList => Ask::Info,
            Request::Launch { name } => Ask::Launch(name),
            Request::HideApp { name, hidden } => Ask::Hide(name, hidden),
            Request::ShowHiddenApps { on } => Ask::ShowHidden(on),
            Request::RemoveApp { name } => Ask::Remove(name),
            _ => return None,
        })
    }
}

/// The packages of the files of the last scan, those of no package too.
type Owners = HashMap<PathBuf, Option<Package>>;

enum Scanned {
    Launcher(Found),
    Asked { client: u64, ask: Ask, apps: Vec<AppEntry> },
}

#[derive(Default)]
pub struct AppScan {
    /// Answers come back through the event loop; made with the first scan.
    sender: Option<channel::Sender<Scanned>>,
    /// A scan runs: an opening meanwhile waits for its answer.
    running: bool,
}

impl NovaState {
    /// Read the installed apps off the main thread; the window shows the
    /// last list until the new one is there.
    pub fn scan_apps(&mut self) {
        if self.shell.scan().running {
            return;
        }
        let Some(sender) = self.scan_sender() else { return };
        let known: HashMap<PathBuf, Bitmap> =
            self.shell.apps().iter().zip(self.shell.launcher()).filter_map(|(app, shown)| Some((app.icon.clone()?, shown.icon.clone()?))).collect();
        let (rules, owners) = (self.shell.manage().rules().all(), self.owners());
        let spawned = nova_panic::spawn("nova-apps", move || {
            let apps = crate::programs::apps::scan(&rules, |files| owned(files, &owners, |new| nova_packages::owners(&nova_packages::sources(), new)));
            let found = with_icons(apps, &known, |path| nova_render::file_bitmap(path, ICON_PX));
            let _ = sender.send(Scanned::Launcher(found));
        });
        match spawned {
            Ok(_) => self.shell.scan_mut().running = true,
            Err(err) => tracing::warn!(%err, "cannot read the installed apps"),
        }
    }

    /// Read the installed apps for control socket client `client`; it gets
    /// its reply once they are read ([`Self::ipc_reply`]).
    pub fn ask_apps(&mut self, client: u64, ask: Ask) -> Result<(), String> {
        let sender = self.scan_sender().ok_or("cannot read the installed apps")?;
        let (rules, owners) = (self.shell.manage().rules().all(), self.owners());
        nova_panic::spawn("nova-apps", move || {
            let apps = crate::programs::apps::scan(&rules, |files| owned(files, &owners, |new| nova_packages::owners(&nova_packages::sources(), new)));
            let _ = sender.send(Scanned::Asked { client, ask, apps });
        })
            .map(drop)
            .map_err(|err| format!("cannot read the installed apps: {err}"))
    }

    /// What the last scan found of packages.
    fn owners(&self) -> Owners {
        self.shell.apps().iter().map(|a| (a.file.clone(), a.package.clone())).collect()
    }

    fn scan_sender(&mut self) -> Option<channel::Sender<Scanned>> {
        if let Some(sender) = &self.shell.scan().sender {
            return Some(sender.clone());
        }
        let (sender, answers) = channel::channel();
        let inserted = self.loop_handle.insert_source(answers, |event, _, state| {
            match event {
                channel::Event::Msg(Scanned::Launcher(found)) => state.apps_scanned(found),
                channel::Event::Msg(Scanned::Asked { client, ask, apps }) => state.apps_asked(client, ask, &apps),
                channel::Event::Closed => {}
            }
        });
        match inserted {
            Ok(_) => {
                self.shell.scan_mut().sender = Some(sender.clone());
                Some(sender)
            }
            Err(err) => {
                tracing::warn!(error = %err.error, "cannot read the installed apps");
                None
            }
        }
    }

    fn apps_scanned(&mut self, found: Found) {
        self.shell.scan_mut().running = false;
        *self.shell.launcher_mut() = found
            .iter()
            .map(|(app, icon)| LauncherApp {
                name: app.name.clone(),
                icon: icon.clone(),
                hidden: app.hidden,
                package: app.package.as_ref().map(|p| format!("{} ({})", p.name, p.origin.name())),
                app_id: app.wm_class.clone().unwrap_or_default(),
            })
            .collect();
        *self.shell.apps_mut() = found.into_iter().map(|(app, _)| app).collect();
        self.command_sources_changed();
    }

    /// NovaOS's own window `entry` ([`crate::programs::own_windows`]), opened
    /// as a click on its dock icon opens it.
    pub fn open_own_window(&mut self, entry: nova_apps::DockEntry) {
        match nova_shell_ui::dock_action(entry.app_ids()[0]) {
            Some(Action::OpenFiles) => self.open_files(None),
            Some(Action::OpenEditor) => self.open_editor(),
            Some(Action::OpenMonitor) => self.open_monitor(),
            Some(Action::OpenApps) => self.open_apps(),
            Some(Action::Settings(SettingsAction::Open)) => self.settings_action(SettingsAction::Open),
            Some(Action::Launch(cmd)) => self.open_or_launch(cmd),
            _ => self.open_brain(&[]),
        }
    }

    fn apps_asked(&mut self, client: u64, ask: Ask, apps: &[AppEntry]) {
        let missing = |name: &str| Message::Error { message: format!("no installed app is called «{name}»") };
        let done = |r: Result<(), String>| r.map_or_else(|message| Message::Error { message }, |()| Message::Ok);
        let reply = match ask {
            Ask::List => Message::Apps { apps: apps.iter().filter(|a| !a.hidden).map(|a| a.name.clone()).collect() },
            Ask::Info => Message::AppList { apps: apps.iter().map(info).collect(), removing: self.removal_info(), show_hidden: self.shell.manage().show_hidden() },
            Ask::ShowHidden(on) => {
                self.shell.manage_mut().set_show_hidden(on);
                Message::Ok
            }
            // An installed app of that very name, else NovaOS's own window
            // of it («Помощник»), else an installed app whose name holds it.
            Ask::Launch(name) => match (exactly(apps, &name), crate::programs::own_windows::own_window(&name)) {
                (None, Some(own)) => {
                    self.open_own_window(own);
                    Message::Ok
                }
                (app, _) => match app.or_else(|| named(apps, &name)) {
                    Some(app) => {
                        self.launch_exec(&app.name, app.exec.clone());
                        Message::Ok
                    }
                    None => missing(&name),
                },
            },
            Ask::Hide(name, hidden) => match exactly(apps, &name) {
                Some(app) => {
                    if !self.shell.apps().iter().any(|a| a.id == app.id) {
                        // «Программы» was not read yet: this list is.
                        *self.shell.apps_mut() = apps.to_vec();
                        *self.shell.launcher_mut() = apps.iter().map(|a| LauncherApp { name: a.name.clone(), hidden: a.hidden, ..Default::default() }).collect();
                    }
                    self.set_app_hidden(&app.id, hidden);
                    Message::Ok
                }
                None => missing(&name),
            },
            Ask::Remove(name) => match exactly(apps, &name) {
                Some(app) => done(self.remove_app(app)),
                None => missing(&name),
            },
        };
        self.ipc_reply(client, reply);
    }
}

fn info(app: &AppEntry) -> AppInfo {
    AppInfo {
        name: app.name.clone(),
        file: app.id.clone(),
        hidden: app.hidden,
        package: app.package.clone(),
        icon: app.icon.as_ref().map(|p| p.to_string_lossy().into_owned()),
        app_id: app.wm_class.clone().unwrap_or_default(),
    }
}

/// The app called `name` (any case) or of `.desktop` file `name`, never a
/// guess: for what changes it.
fn exactly<'a>(apps: &'a [AppEntry], name: &str) -> Option<&'a AppEntry> {
    let want = name.to_lowercase();
    apps.iter().find(|a| a.name.to_lowercase() == want || a.id == name || a.id.strip_suffix(".desktop") == Some(name))
}

/// The package of each of `files`: what the last scan knew, else what `ask`
/// finds out about the new ones.
fn owned(files: &[&Path], known: &Owners, ask: impl FnOnce(&[&Path]) -> Vec<(PathBuf, Package)>) -> HashMap<PathBuf, Package> {
    let new: Vec<&Path> = files.iter().copied().filter(|f| !known.contains_key(*f)).collect();
    let mut found: HashMap<PathBuf, Package> = files.iter().filter_map(|f| Some((f.to_path_buf(), known.get(*f)?.clone()?))).collect();
    if !new.is_empty() {
        found.extend(ask(&new));
    }
    found
}

/// The app called `name` (any case), else the first whose name holds it.
fn named<'a>(apps: &'a [AppEntry], name: &str) -> Option<&'a AppEntry> {
    let want = name.to_lowercase();
    apps.iter().find(|a| a.name.to_lowercase() == want).or_else(|| apps.iter().find(|a| a.name.to_lowercase().contains(&want)))
}

/// Each app with its icon: one decoded before for the same file, else
/// `decode`d now.
fn with_icons(apps: Vec<AppEntry>, known: &HashMap<PathBuf, Bitmap>, decode: impl Fn(&Path) -> Option<Bitmap>) -> Found {
    apps.into_iter()
        .map(|app| {
            let icon = app.icon.as_deref().and_then(|path| known.get(path).cloned().or_else(|| decode(path)));
            (app, icon)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn app(name: &str, icon: Option<&str>) -> AppEntry {
        AppEntry { name: name.into(), exec: vec![name.into()], icon: icon.map(PathBuf::from), ..Default::default() }
    }

    #[test]
    fn an_app_is_found_by_its_name_or_part_of_it() {
        let apps = [app("Google Chrome", None), app("Chrome Remote Desktop", None), app("Files", None)];
        assert_eq!(named(&apps, "chrome remote desktop").map(|a| a.name.as_str()), Some("Chrome Remote Desktop"), "the whole name first");
        assert_eq!(named(&apps, "chrome").map(|a| a.name.as_str()), Some("Google Chrome"));
        assert!(named(&apps, "gimp").is_none());
    }

    #[test]
    fn what_changes_an_app_names_it_exactly() {
        let mut steam = app("Steam", None);
        steam.id = "steam.desktop".into();
        let apps = [app("Google Chrome", None), steam];
        assert!(exactly(&apps, "chrome").is_none(), "no guess");
        assert_eq!(exactly(&apps, "google chrome").map(|a| a.name.as_str()), Some("Google Chrome"));
        assert_eq!(exactly(&apps, "steam.desktop").map(|a| a.name.as_str()), Some("Steam"));
        assert_eq!(exactly(&apps, "steam").map(|a| a.name.as_str()), Some("Steam"));
    }

    #[test]
    fn only_new_files_are_asked_about() {
        use nova_packages::Origin;
        let (old, mine, new) = (Path::new("/usr/a.desktop"), Path::new("/home/u/b.desktop"), Path::new("/usr/c.desktop"));
        let known: Owners = HashMap::from([(old.to_path_buf(), Some(Package::new(Origin::Apt, "a"))), (mine.to_path_buf(), None)]);
        let asked = std::cell::RefCell::new(Vec::new());
        let found = owned(&[old, mine, new], &known, |files| {
            asked.borrow_mut().extend(files.iter().map(|f| f.to_path_buf()));
            vec![(new.to_path_buf(), Package::new(Origin::Apt, "c"))]
        });
        assert_eq!(*asked.borrow(), [new.to_path_buf()], "known files, owned or not, are not asked about again");
        assert_eq!((found[old].name.as_str(), found[new].name.as_str()), ("a", "c"));
        assert!(!found.contains_key(mine), "the user's own file stays no package's");
    }

    #[test]
    fn only_new_icons_are_decoded() {
        let old = Bitmap::new(1, 1, vec![0; 4]);
        let known = HashMap::from([(PathBuf::from("/icons/files.svg"), old.clone())]);
        let decoded = Cell::new(0);
        let found = with_icons(vec![app("Files", Some("/icons/files.svg")), app("Chrome", Some("/icons/chrome.png")), app("xterm", None)], &known, |_| {
            decoded.set(decoded.get() + 1);
            Some(Bitmap::new(1, 1, vec![255; 4]))
        });
        assert_eq!(decoded.get(), 1, "Files keeps its picture, xterm has none");
        assert_eq!(found[0].1, Some(old), "the same bitmap: its texture stays");
        assert!(found[1].1.is_some() && found[2].1.is_none());
    }
}

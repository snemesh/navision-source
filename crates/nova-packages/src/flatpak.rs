// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Flatpaks: they export `<app id>.desktop` into `…/flatpak/exports/share/
//! applications`, system-wide or in the user's data folder; `flatpak
//! uninstall` removes them, with root only for the system's. An app may
//! export more files named after its id (`org.libreoffice.LibreOffice.calc
//! .desktop`): each is a link into the app's own folder, which names it.

use crate::{sudo, Origin, Package, PackageSource};
use std::path::{Path, PathBuf};

const EXPORTS: &str = "flatpak/exports/share/applications";

pub struct Flatpak {
    /// The user's installation (`~/.local/share/flatpak`).
    home: Option<PathBuf>,
}

impl Flatpak {
    pub fn new() -> Self {
        Self { home: Some(nova_paths::xdg::data_home().join(EXPORTS)) }
    }
}

impl Default for Flatpak {
    fn default() -> Self {
        Self::new()
    }
}

impl PackageSource for Flatpak {
    fn origin(&self) -> Origin {
        Origin::Flatpak
    }

    fn owners(&self, files: &[&Path]) -> Vec<(PathBuf, Package)> {
        files
            .iter()
            .filter(|f| f.parent().is_some_and(|dir| dir.ends_with(EXPORTS)))
            .filter_map(|f| {
                let id = app_of_link(f).or_else(|| f.file_stem()?.to_str().map(str::to_string))?;
                let user = self.home.as_deref().is_some_and(|h| f.starts_with(h));
                Some((f.to_path_buf(), Package { user, ..Package::new(Origin::Flatpak, id) }))
            })
            .collect()
    }

    fn removal(&self, package: &Package) -> Vec<String> {
        let args = ["flatpak", "uninstall", "-y", "--noninteractive", if package.user { "--user" } else { "--system" }, "--", &package.name];
        if package.user {
            args.iter().map(|a| a.to_string()).collect()
        } else {
            sudo(&args)
        }
    }
}

/// The app an exported file links into: `…/app/<id>/<arch>/<branch>/active/
/// export/share/applications/<file>`. Reads the link (blocks).
fn app_of_link(file: &Path) -> Option<String> {
    let target = std::fs::read_link(file).ok()?;
    let parts: Vec<_> = target.components().rev().take(9).collect();
    let [_, apps, share, export, _, _, _, id, app] = parts[..] else { return None };
    let ok = [(apps, "applications"), (share, "share"), (export, "export"), (app, "app")].iter().all(|(c, n)| c.as_os_str() == *n);
    ok.then(|| id.as_os_str().to_str().map(str::to_string)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exported_file_names_the_app_and_its_installation() {
        let flatpak = Flatpak { home: Some(PathBuf::from("/home/u/.local/share").join(EXPORTS)) };
        let system = Path::new("/var/lib/flatpak/exports/share/applications/org.gimp.GIMP.desktop");
        let user = Path::new("/home/u/.local/share/flatpak/exports/share/applications/com.spotify.Client.desktop");
        let found = flatpak.owners(&[system, user, Path::new("/usr/share/applications/gimp.desktop")]);
        assert_eq!(found[0].1, Package::new(Origin::Flatpak, "org.gimp.GIMP"));
        assert_eq!(found[1].1, Package { user: true, ..Package::new(Origin::Flatpak, "com.spotify.Client") });
        assert_eq!(found.len(), 2);
        assert_eq!(flatpak.removal(&found[0].1)[..2], ["nova-sudo", "flatpak"]);
        assert_eq!(flatpak.removal(&found[1].1), ["flatpak", "uninstall", "-y", "--noninteractive", "--user", "--", "com.spotify.Client"]);
    }

    /// An extra exported file is named by the app its link points into, not by its stem.
    #[test]
    fn an_extra_exported_file_names_its_app() {
        let d = std::env::temp_dir().join(format!("nova-flatpak-extra-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let exports = d.join(EXPORTS);
        let target = d.join("flatpak/app/org.libreoffice.LibreOffice/x86_64/stable/active/export/share/applications");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(&exports).unwrap();
        let name = "org.libreoffice.LibreOffice.calc.desktop";
        std::fs::write(target.join(name), "[Desktop Entry]\nName=Calc\nExec=x\n").unwrap();
        // As flatpak links them: relative, from the exports folder.
        let link = "../../../app/org.libreoffice.LibreOffice/x86_64/stable/active/export/share/applications/org.libreoffice.LibreOffice.calc.desktop";
        std::os::unix::fs::symlink(link, exports.join(name)).unwrap();
        let file = exports.join(name);
        let found = Flatpak { home: None }.owners(&[file.as_path()]);
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(found, vec![(file.clone(), Package::new(Origin::Flatpak, "org.libreoffice.LibreOffice"))]);
    }
}

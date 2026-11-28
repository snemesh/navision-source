// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where an installed program comes from and how it goes away: every
//! package source (apt, snap, flatpak) is an adapter behind
//! [`PackageSource`]. The compositor's app scan asks them which package put
//! each `.desktop` file in place ([`owners`]); `nova-sysd` asks them how to
//! remove one ([`source`]). Calls may block: they are for worker threads.

mod apt;
mod flatpak;
mod run;
mod snap;

pub use apt::Apt;
pub use flatpak::Flatpak;
pub use snap::Snap;

use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
};

/// A package manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Apt,
    Snap,
    Flatpak,
}

impl Origin {
    pub const ALL: [Origin; 3] = [Origin::Apt, Origin::Snap, Origin::Flatpak];

    pub fn name(self) -> &'static str {
        match self {
            Origin::Apt => "apt",
            Origin::Snap => "snap",
            Origin::Flatpak => "flatpak",
        }
    }
}

/// An installed package: what removes a program.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Package {
    pub origin: Origin,
    /// `steam-installer`, `firefox`, `org.gimp.GIMP`.
    pub name: String,
    /// Installed for this user only (`flatpak --user`): removed without root.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
}

impl Package {
    pub fn new(origin: Origin, name: impl Into<String>) -> Self {
        Self { origin, name: name.into(), user: false }
    }

    /// Whether the name can be a package's of any source (`libc6:amd64`,
    /// `g++`, `org.gimp.GIMP`): what goes to a package manager run as root
    /// is never an option of it (`-o…`) nor anything but a name. The
    /// commands put `--` before it as well.
    pub fn named_plainly(&self) -> Result<(), String> {
        let plain = self.name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && self.name.chars().all(|c| c.is_ascii_alphanumeric() || ".+-_:~".contains(c));
        if plain {
            Ok(())
        } else {
            Err(format!("«{}» не похоже на имя пакета", self.name.escape_debug()))
        }
    }
}

impl fmt::Display for Package {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.origin.name(), self.name)
    }
}

/// One package manager behind an adapter.
pub trait PackageSource: Send + Sync {
    fn origin(&self) -> Origin;

    /// The packages of this source that installed `files` (`.desktop`
    /// files); files it did not install are left out. May block.
    fn owners(&self, files: &[&Path]) -> Vec<(PathBuf, Package)>;

    /// Why removing `package` must not go ahead, if it must not: apt would
    /// take other packages along. May block.
    fn check(&self, _package: &Package) -> Result<(), String> {
        Ok(())
    }

    /// The command that removes `package`: [`SUDO`] first where it needs
    /// root, so NovaOS asks for the password in its own dialog.
    fn removal(&self, package: &Package) -> Vec<String>;

    /// How far along a line of the removal's output says it is, in percent.
    fn progress(&self, _line: &str) -> Option<u8> {
        None
    }
}

/// Every package source of this computer.
pub fn sources() -> Vec<Box<dyn PackageSource>> {
    vec![Box::new(Apt), Box::new(Snap), Box::new(Flatpak::new())]
}

/// The source of packages of `origin`.
pub fn source(origin: Origin) -> Box<dyn PackageSource> {
    match origin {
        Origin::Apt => Box::new(Apt),
        Origin::Snap => Box::new(Snap),
        Origin::Flatpak => Box::new(Flatpak::new()),
    }
}

/// The package that installed each of `files`, as far as any source knows.
/// May block (apt asks dpkg).
pub fn owners(sources: &[Box<dyn PackageSource>], files: &[&Path]) -> Vec<(PathBuf, Package)> {
    let mut found: Vec<(PathBuf, Package)> = Vec::new();
    for source in sources {
        let left: Vec<&Path> = files.iter().copied().filter(|f| !found.iter().any(|(p, _)| p == f)).collect();
        if left.is_empty() {
            break;
        }
        found.extend(source.owners(&left));
    }
    found
}

/// The program a removal that needs root starts with: `nova-sudo`, which
/// hands the command to NovaOS's root broker (`docs/ROOT.md`); whoever runs
/// the removal finds it. The same name as `nova_root::SUDO`, written out:
/// this crate stays std and serde, and nova-root links D-Bus.
pub const SUDO: &str = "nova-sudo";

/// [`SUDO`] before `args`.
fn sudo(args: &[&str]) -> Vec<String> {
    std::iter::once(&SUDO).chain(args).map(|a| a.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_has_a_stable_shape() {
        let p = Package::new(Origin::Apt, "steam-installer");
        assert_eq!(serde_json::to_string(&p).unwrap(), r#"{"origin":"apt","name":"steam-installer"}"#);
        let user = Package { user: true, ..Package::new(Origin::Flatpak, "org.gimp.GIMP") };
        let text = serde_json::to_string(&user).unwrap();
        assert_eq!(text, r#"{"origin":"flatpak","name":"org.gimp.GIMP","user":true}"#);
        assert_eq!(serde_json::from_str::<Package>(&text).unwrap(), user);
        assert_eq!(p.to_string(), "apt steam-installer");
    }

    #[test]
    fn only_plain_names_go_to_a_package_manager() {
        for name in ["steam-installer", "libc6:amd64", "g++", "org.gimp.GIMP", "gimp_2.10", "1password", "libstdc++6~1"] {
            assert_eq!(Package::new(Origin::Apt, name).named_plainly(), Ok(()), "{name}");
        }
        for name in ["", "-o", "--purge", "a b", "x;rm", "a\nb", "../x", "пакет"] {
            assert!(Package::new(Origin::Apt, name).named_plainly().is_err(), "{name:?}");
        }
    }

    #[test]
    fn the_name_never_reads_as_an_option() {
        for source in sources() {
            let package = Package { user: true, ..Package::new(source.origin(), "-o") };
            let argv = source.removal(&package);
            let name = argv.iter().rposition(|a| a == "-o").unwrap();
            assert_eq!(argv[name - 1], "--", "{}: {argv:?}", source.origin().name());
        }
    }

    /// Owns every file whose name starts with its prefix.
    struct Prefixed(Origin, &'static str);

    impl PackageSource for Prefixed {
        fn origin(&self) -> Origin {
            self.0
        }
        fn owners(&self, files: &[&Path]) -> Vec<(PathBuf, Package)> {
            files
                .iter()
                .filter(|f| f.file_name().unwrap().to_str().unwrap().starts_with(self.1))
                .map(|f| (f.to_path_buf(), Package::new(self.0, self.1)))
                .collect()
        }
        fn removal(&self, _package: &Package) -> Vec<String> {
            Vec::new()
        }
    }

    #[test]
    fn the_first_source_that_knows_a_file_owns_it() {
        let sources: Vec<Box<dyn PackageSource>> = vec![Box::new(Prefixed(Origin::Snap, "f")), Box::new(Prefixed(Origin::Apt, "f"))];
        let (a, b) = (Path::new("/a/firefox.desktop"), Path::new("/a/gimp.desktop"));
        let found = owners(&sources, &[a, b]);
        assert_eq!(found, vec![(a.to_path_buf(), Package::new(Origin::Snap, "f"))]);
    }

    #[test]
    fn root_is_asked_for_through_nova_sudo() {
        assert_eq!(sudo(&["snap", "remove", "x"]), ["nova-sudo", "snap", "remove", "x"]);
    }
}

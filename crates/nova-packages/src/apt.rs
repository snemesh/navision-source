// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Debian packages: dpkg knows which package put a file in place, apt
//! removes it, telling its progress through `APT::Status-Fd`.

use crate::{run::ask, sudo, Origin, Package, PackageSource};
use std::path::{Path, PathBuf};

pub struct Apt;

impl PackageSource for Apt {
    fn origin(&self) -> Origin {
        Origin::Apt
    }

    fn owners(&self, files: &[&Path]) -> Vec<(PathBuf, Package)> {
        // dpkg installs under /usr; asking about the rest only costs time.
        let ours: Vec<&str> = files.iter().filter(|f| f.starts_with("/usr")).filter_map(|f| f.to_str()).collect();
        if ours.is_empty() {
            return Vec::new();
        }
        let args: Vec<&str> = std::iter::once("-S").chain(ours).collect();
        ask("dpkg-query", &args).map(|(_, out)| parse_owners(&out)).unwrap_or_default()
    }

    fn check(&self, package: &Package) -> Result<(), String> {
        let Some((ok, out)) = ask("apt-get", &["-s", "remove", "--", &package.name]) else {
            return Err("apt-get не найден".into());
        };
        if !ok {
            return Err(format!("apt не может удалить пакет {}", package.name));
        }
        let others: Vec<String> = removed(&out).into_iter().filter(|p| bare(p) != bare(&package.name)).collect();
        if others.is_empty() {
            Ok(())
        } else {
            Err(format!("вместе с {} apt удалит ещё: {} — удалите их сами, если они не нужны", package.name, others.join(", ")))
        }
    }

    fn removal(&self, package: &Package) -> Vec<String> {
        sudo(&["apt-get", "remove", "-y", "-o", "APT::Status-Fd=1", "--", &package.name])
    }

    fn progress(&self, line: &str) -> Option<u8> {
        // `pmstatus:xterm:33.3333:Removing xterm (amd64)`
        let rest = line.strip_prefix("pmstatus:")?;
        let percent: f32 = rest.split(':').nth(1)?.parse().ok()?;
        Some(percent.clamp(0.0, 100.0) as u8)
    }
}

/// `dpkg-query -S` lines: `pkg[, pkg2]: /path`. Diversions are not owners:
/// `diversion by PKG from: …` and the admin's own `local diversion to: …`.
/// A package's name has no blank, so a line whose names do is no owner.
fn parse_owners(out: &str) -> Vec<(PathBuf, Package)> {
    out.lines()
        .filter(|l| !l.starts_with("diversion "))
        .filter_map(|l| {
            let (packages, path) = l.split_once(": ")?;
            let mut names = packages.split(", ").map(str::trim);
            if names.clone().any(|n| n.is_empty() || n.contains(char::is_whitespace)) {
                return None;
            }
            let first = names.next()?;
            path.starts_with('/').then(|| (PathBuf::from(path.trim()), Package::new(Origin::Apt, first)))
        })
        .collect()
}

/// The packages an `apt-get -s remove` would remove (`Remv name [version]`).
fn removed(out: &str) -> Vec<String> {
    out.lines().filter_map(|l| l.strip_prefix("Remv ")).filter_map(|l| l.split_whitespace().next()).map(str::to_owned).collect()
}

/// A package name without its architecture (`libc6:amd64` → `libc6`).
fn bare(name: &str) -> &str {
    name.split(':').next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpkg_names_the_owner_of_each_file() {
        let out = "steam-installer: /usr/share/applications/steam.desktop\n\
                   diversion by foo from: /usr/share/applications/a.desktop\n\
                   libreoffice-common, libreoffice-calc: /usr/share/applications/libreoffice-calc.desktop\n";
        assert_eq!(
            parse_owners(out),
            vec![
                (PathBuf::from("/usr/share/applications/steam.desktop"), Package::new(Origin::Apt, "steam-installer")),
                (PathBuf::from("/usr/share/applications/libreoffice-calc.desktop"), Package::new(Origin::Apt, "libreoffice-common")),
            ]
        );
    }

    /// dpkg's `querycmd.c` names a diversion with no package after «by»
    /// when it is the admin's own: such a line is no owner either.
    #[test]
    fn a_local_diversion_is_no_owner() {
        let out = "local diversion from: /usr/share/applications/foo.desktop\n\
                   local diversion to: /usr/share/applications/foo.desktop.distrib\n\
                   diversion by bar to: /usr/share/applications/b.desktop.real\n\
                   foo: /usr/share/applications/foo.desktop\n\
                   libc6:amd64, libc6:i386: /usr/share/applications/c.desktop\n";
        assert_eq!(
            parse_owners(out),
            vec![
                (PathBuf::from("/usr/share/applications/foo.desktop"), Package::new(Origin::Apt, "foo")),
                (PathBuf::from("/usr/share/applications/c.desktop"), Package::new(Origin::Apt, "libc6:amd64")),
            ],
            "only the package lines name an owner"
        );
    }

    #[test]
    fn files_outside_usr_are_not_asked_about() {
        assert!(Apt.owners(&[Path::new("/var/lib/snapd/desktop/applications/firefox_firefox.desktop")]).is_empty());
    }

    #[test]
    fn a_simulation_tells_what_else_would_go() {
        let out = "The following packages will be REMOVED:\n  xterm\nRemv xterm [407-1ubuntu1]\nRemv xterm-extra:amd64 [1]\n";
        assert_eq!(removed(out), ["xterm", "xterm-extra:amd64"]);
        assert_eq!(bare("xterm-extra:amd64"), "xterm-extra");
    }

    #[test]
    fn progress_comes_from_the_status_lines() {
        assert_eq!(Apt.progress("pmstatus:xterm:33.3333:Removing xterm (amd64)"), Some(33));
        assert_eq!(Apt.progress("pmstatus:xterm:100:Removed"), Some(100));
        assert_eq!(Apt.progress("Removing xterm (407-1ubuntu1) ..."), None);
        assert_eq!(Apt.progress("dlstatus:1:50:x"), None);
    }

    #[test]
    fn removal_asks_for_root_and_status_lines() {
        let cmd = Apt.removal(&Package::new(Origin::Apt, "xterm"));
        assert_eq!(cmd, ["nova-sudo", "apt-get", "remove", "-y", "-o", "APT::Status-Fd=1", "--", "xterm"]);
    }
}

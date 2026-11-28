// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Snaps: snapd exports `<snap>_<app>.desktop` files, so the file's name
//! says the package (a parallel instance `<snap>_<key>` names them
//! `<snap>+<key>_<app>.desktop`); `snap remove` takes it away.

use crate::{sudo, Origin, Package, PackageSource};
use std::path::{Path, PathBuf};

/// Where snapd puts the `.desktop` files of snaps.
const EXPORTS: &str = "/var/lib/snapd/desktop/applications";

pub struct Snap;

impl PackageSource for Snap {
    fn origin(&self) -> Origin {
        Origin::Snap
    }

    fn owners(&self, files: &[&Path]) -> Vec<(PathBuf, Package)> {
        files.iter().filter_map(|f| Some((f.to_path_buf(), Package::new(Origin::Snap, snap_of(f)?)))).collect()
    }

    fn removal(&self, package: &Package) -> Vec<String> {
        sudo(&["snap", "remove", "--", &package.name])
    }
}

/// `…/firefox_firefox.desktop` → `firefox`, `…/firefox+beta_firefox.desktop`
/// → `firefox_beta` (snapd's desktop prefix is the instance name with `+`
/// for `_`; neither is allowed in a snap's or a key's name).
fn snap_of(file: &Path) -> Option<String> {
    if !file.starts_with(EXPORTS) {
        return None;
    }
    let stem = file.file_stem()?.to_str()?;
    let name = stem.split_once('_').map_or(stem, |(snap, _)| snap);
    (!name.is_empty()).then(|| name.replace('+', "_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_name_says_the_snap() {
        let f = Path::new("/var/lib/snapd/desktop/applications/firefox_firefox.desktop");
        assert_eq!(Snap.owners(&[f, Path::new("/usr/share/applications/firefox.desktop")]), vec![(f.to_path_buf(), Package::new(Origin::Snap, "firefox"))]);
        assert_eq!(snap_of(Path::new("/var/lib/snapd/desktop/applications/code_code-url-handler.desktop")), Some("code".into()));
        assert_eq!(Snap.removal(&Package::new(Origin::Snap, "code")), ["nova-sudo", "snap", "remove", "--", "code"]);
    }

    /// A parallel instance's files are `<snap>+<key>_<app>`; snap knows it as `<snap>_<key>`.
    #[test]
    fn a_parallel_instance_is_named_as_snap_knows_it() {
        let f = Path::new("/var/lib/snapd/desktop/applications/firefox+beta_firefox.desktop");
        assert_eq!(Snap.owners(&[f]), vec![(f.to_path_buf(), Package::new(Origin::Snap, "firefox_beta"))]);
    }
}

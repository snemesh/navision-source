// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the owner keeps its delivery ledger on the installed layout (review 582, open P5 item): beside the root
//! authority's state under `/var/lib/novaos`, never under `~/.local/state`. Ubuntu's user private groups and umask 002
//! leave the XDG state chain group-writable, which `delivery_store::walk` refuses — and the user's permissions are not
//! ours to change. `/var/lib/novaos/phone-owner/<uid>` is made by the installation (root-owned ancestors 0755, the
//! last component the user's, 0700); the owner only creates `delivery` inside it and never creates or repairs the
//! ancestors, so a missing or unsafe one is a refusal to start, not a fallback.
use std::path::{Path, PathBuf};

/// The installed state root (the root authority lives in `<root>/phone`).
pub(crate) const INSTALLED_ROOT: &str = "/var/lib/novaos";

/// The owner's ledger under a state root: `<root>/phone-owner/<uid>/delivery`. Tests give an isolated temporary root.
pub(crate) fn ledger(root: &Path, uid: u32) -> PathBuf { root.join("phone-owner").join(uid.to_string()).join("delivery") }

/// The owner's media staging under a state root: `<root>/phone-owner/<uid>/media` (inside the user's 0700 directory).
pub(crate) fn media(root: &Path, uid: u32) -> PathBuf { root.join("phone-owner").join(uid.to_string()).join("media") }

/// The ledger of this process's user on the installed layout.
#[cfg(test)]
pub(crate) fn installed_ledger() -> PathBuf {
    // SAFETY: geteuid has no preconditions.
    ledger(Path::new(INSTALLED_ROOT), unsafe { libc::geteuid() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::owner::delivery_store::Dir;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_installed_path_is_outside_the_users_xdg_state() {
        let path = installed_ledger();
        assert!(path.starts_with("/var/lib/novaos/phone-owner"), "{path:?}");
        assert!(!path.to_string_lossy().contains(".local"));
    }

    #[test]
    fn the_layout_opens_under_safe_ancestors_and_never_makes_them() {
        // An isolated root shaped as the installation makes it: ancestors 0755, the user's directory 0700.
        let root = crate::journal::tests::scratch();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let path = ledger(&root, uid);
        assert!(Dir::open(path.clone(), true).is_err(), "the owner does not create the installation's directories");
        assert!(!root.join("phone-owner").exists());
        let user = path.parent().unwrap();
        std::fs::create_dir_all(user).unwrap();
        std::fs::set_permissions(root.join("phone-owner"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(user, std::fs::Permissions::from_mode(0o700)).unwrap();
        drop(Dir::open(path.clone(), true).unwrap());
        assert!(Dir::open(path.clone(), false).is_ok());
        // A group-writable ancestor, as ~/.local is here, is refused — the check is not relaxed for the layout.
        std::fs::set_permissions(root.join("phone-owner"), std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(Dir::open(path.clone(), false).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}

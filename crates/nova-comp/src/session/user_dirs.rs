// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The standard folders at login: a worker writes the keys `user-dirs.dirs`
//! lacks and makes the folders that are not there (`nova_paths::user_dirs`),
//! so programs that read the file never make English twins of them
//! (`~/Pictures` beside `~/Изображения`). Then the screenshots read it again.

/// Sets the user's standard folders up off the main thread. Never moves or
/// removes anything; what it did goes to the log.
pub(crate) fn set_up() {
    let spawned = nova_panic::spawn("user-dirs-setup", || {
        match nova_paths::user_dirs::set_up() {
            Ok(done) => {
                if done.written {
                    tracing::info!(target: "user_dirs", "user-dirs.dirs got the standard folders it lacked");
                }
                for dir in &done.made {
                    tracing::info!(target: "user_dirs", dir = %dir.display(), "made a standard folder");
                }
                for (dir, err) in &done.failed {
                    tracing::warn!(target: "user_dirs", dir = %dir.display(), %err, "cannot make a standard folder");
                }
            }
            Err(err) => tracing::warn!(target: "user_dirs", %err, "cannot write user-dirs.dirs; the standard folders stay as they are"),
        }
        crate::screen::shot::files::reread_user_dirs();
    });
    if let Err(err) = spawned {
        tracing::warn!(target: "user_dirs", %err, "cannot start the standard folders' worker");
    }
}

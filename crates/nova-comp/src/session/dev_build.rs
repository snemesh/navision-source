// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether this compositor is a build from the working folder rather than
//! the installed release (`docs/ROOT.md`, stage 3): `nova-session` says so
//! with `NOVA_DEV_BUILD=1` when it runs from a checkout, and the top bar
//! wears a «dev» badge for it. Read once at start and never again: nothing
//! on a socket, an agent's least of all, can take the badge away.

use std::{ffi::OsStr, sync::OnceLock};

/// The variable `nova-session` sets.
pub const VAR: &str = "NOVA_DEV_BUILD";

/// What a click on the badge says.
pub const NOTE: &str = "Сборка из рабочей папки, а не установленная версия: её код могут менять агенты. Установить проверенный main — scripts/promote";

static DEV: OnceLock<bool> = OnceLock::new();

/// Read the environment, first thing in `main`.
pub fn read() {
    DEV.get_or_init(|| dev(std::env::var_os(VAR).as_deref()));
}

/// The badge is on: this is a build from the working folder.
pub fn on() -> bool {
    *DEV.get_or_init(|| dev(std::env::var_os(VAR).as_deref()))
}

/// Any value but empty and `0` turns it on.
fn dev(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_means_a_build_from_the_working_folder() {
        assert!(dev(Some(OsStr::new("1"))));
        assert!(dev(Some(OsStr::new("yes"))));
        assert!(!dev(None), "the installed release's session sets nothing");
        assert!(!dev(Some(OsStr::new(""))));
        assert!(!dev(Some(OsStr::new("0"))));
    }
}

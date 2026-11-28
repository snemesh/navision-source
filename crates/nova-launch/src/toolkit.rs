// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What apps of other toolkits (Qt, Electron, Chromium, GTK) are started
//! with, so they run natively on NovaOS's Wayland: frames timed by the
//! monitor (frame callbacks, `wp_presentation`), the exact fractional scale,
//! and the smooth wheel scrolling their own code has. A table of variables,
//! each set only when the user has not set it; why each one, what was left
//! out and the measurements are in `docs/FOREIGN-APPS.md`.

use std::process::Command;

/// Qt apps put their accessibility tree on the bus only when told to (GTK
/// and Firefox do by themselves): agents read it as a hint where things
/// are (`nova-mcp`'s `ui_tree`). Cheap — Qt builds the tree only when
/// asked — and the user's own choice, if set, stays.
///
/// Chrome, Chromium and Electron the same with `ACCESSIBILITY_ENABLED=1`:
/// without it the agent working in the user's own browser (their sites,
/// their logins) has no page elements and aims by pictures, which missed
/// on the user's LinkedIn evening (16.11): a filter for the search field,
/// another chat for the one meant. The page then keeps its tree up to date,
/// which costs a little on every change of a page: chosen, for the agent
/// finding a button by its words in one call. `ACCESSIBILITY_ENABLED=0` in
/// the user's environment turns it off.
pub const A11Y_ENV: [(&str, &str); 2] = [("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1"), ("ACCESSIBILITY_ENABLED", "1")];

/// Qt apps follow a fractional monitor scale (1.25, 1.5) exactly, and
/// again when it changes while they run. Qt 6 does so by itself, but an app
/// may round the scale for itself: Telegram Desktop rounds 1.5 down to 1
/// (`RoundPreferFloor`) and makes up the rest with its own interface scale,
/// which it works out once, at its start; after a change of the monitor's
/// scale it keeps the old one and comes out 2/3 or 3/2 of its size. The
/// variable wins over the app's own policy (Qt reads it after the app set
/// its). Qt 5 apps get whole scales on Wayland either way. The user's own
/// choice, if set, stays.
pub const SCALE_ENV: [(&str, &str); 1] = [("QT_SCALE_FACTOR_ROUNDING_POLICY", "PassThrough")];

/// Apps that would otherwise go through Xwayland run as Wayland clients:
/// their frames follow our frame callbacks and presentation times at the
/// monitor's rate, and they are drawn at the exact scale, not stretched.
/// - Electron 28–37 start on X11 unless told `auto` (Wayland when the
///   session is one, else X11); Electron 38+ do that by themselves and no
///   longer read the variable, so it costs them nothing.
///
/// Chromium 140+, Qt 5.11+/6 and GTK pick Wayland by themselves from
/// `XDG_SESSION_TYPE`, which [`SESSION_TYPE`] makes right.
pub const NATIVE_ENV: [(&str, &str); 1] = [("ELECTRON_OZONE_PLATFORM_HINT", "auto")];

/// What toolkits read to choose Wayland over X11 (Chromium's and Electron's
/// `--ozone-platform-hint=auto`, Qt's default platform). An app started on
/// NovaOS's Wayland socket is in a Wayland session whatever the compositor
/// itself was started from: from a text console it says `tty`, and Chrome
/// then looks for an X display, finds none and does not start.
pub const SESSION_TYPE: (&str, &str) = ("XDG_SESSION_TYPE", "wayland");

/// What every app is started with unless the user set it otherwise
/// ([`A11Y_ENV`], [`SCALE_ENV`], [`NATIVE_ENV`]).
pub fn default_env() -> impl Iterator<Item = (&'static str, &'static str)> {
    A11Y_ENV.into_iter().chain(SCALE_ENV).chain(NATIVE_ENV).filter(|(var, _)| std::env::var_os(var).is_none())
}

pub(crate) fn set_default_env(command: &mut Command) {
    for (var, value) in default_env() {
        command.env(var, value);
    }
}

/// [`SESSION_TYPE`] for an app started on NovaOS's socket (`ours`); one
/// that keeps its starter's socket keeps its session type too.
pub(crate) fn set_session_type(command: &mut Command, ours: bool) {
    if ours {
        command.env(SESSION_TYPE.0, SESSION_TYPE.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn envs(c: &Command) -> Vec<(&OsStr, Option<&OsStr>)> {
        c.get_envs().collect()
    }

    #[test]
    fn apps_get_the_defaults_the_user_did_not_set() {
        let mut c = Command::new("true");
        set_default_env(&mut c);
        let set = envs(&c);
        for (var, value) in A11Y_ENV.into_iter().chain(SCALE_ENV).chain(NATIVE_ENV) {
            let expected = std::env::var_os(var).is_none().then_some((OsStr::new(var), Some(OsStr::new(value))));
            assert_eq!(set.iter().find(|(k, _)| *k == var).copied(), expected, "{var}: ours only when the user has none");
        }
    }

    #[test]
    fn one_variable_has_one_default() {
        let vars: Vec<&str> = A11Y_ENV.into_iter().chain(SCALE_ENV).chain(NATIVE_ENV).chain([SESSION_TYPE]).map(|(v, _)| v).collect();
        let mut unique = vars.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), vars.len(), "{vars:?}");
    }

    #[test]
    fn apps_on_novas_socket_are_in_a_wayland_session() {
        let mut ours = Command::new("true");
        set_session_type(&mut ours, true);
        assert_eq!(envs(&ours), [(OsStr::new("XDG_SESSION_TYPE"), Some(OsStr::new("wayland")))]);
        let mut theirs = Command::new("true");
        set_session_type(&mut theirs, false);
        assert!(envs(&theirs).is_empty(), "the starter's own session stays");
    }
}

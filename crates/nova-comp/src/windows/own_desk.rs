// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which windows get a desktop of their own after the user's
//! ([`nova_core::Command::OwnDesk`]): «Мониторинг», which fills one below
//! the top bar, the dock hiding there as with «Автоскрытие»
//! (`chrome/dock_bar`). The desktop goes once its window closes.

/// App ids of the windows that get one.
const OWN_DESK: &[&str] = &["nova-monitor"];

/// Whether a window of `app_id` gets a desktop of its own.
pub(crate) fn wants(app_id: &str) -> bool {
    OWN_DESK.contains(&app_id)
}

#[cfg(test)]
mod tests {
    use super::wants;

    #[test]
    fn the_monitor_gets_one_and_its_widgets_and_other_apps_do_not() {
        assert!(wants("nova-monitor"));
        assert!(!wants("nova-monitor-widgets"));
        assert!(!wants("foot"));
    }
}

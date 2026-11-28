// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own windows by the names the dock and the title bars give them
//! («Помощник», «Файлы», «Мониторинг»…), for the control socket's
//! `Launch`: they are no installed app with a .desktop file, so an agent
//! asking for one by name opens it as its dock icon does (#831,
//! [`crate::programs::scan`] opens it).

use nova_apps::{app_name, DockEntry};

/// The dock's entry called `name` (any case), or of the app id `name`
/// («nova-brain»): never a guess at part of a name.
pub fn own_window(name: &str) -> Option<DockEntry> {
    let want = name.trim().to_lowercase();
    DockEntry::ALL.into_iter().find(|e| {
        let id = e.app_ids()[0];
        app_name(id).to_lowercase() == want || e.app_ids().iter().any(|i| i.to_lowercase() == want)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shell_ui::Action;

    #[test]
    fn own_windows_are_found_by_the_names_the_user_sees() {
        assert_eq!(own_window("Помощник"), Some(DockEntry::Brain), "the issue's case (#831)");
        assert_eq!(own_window("помощник"), Some(DockEntry::Brain), "any case");
        assert_eq!(own_window("nova-brain"), Some(DockEntry::Brain), "or its app id");
        assert_eq!(own_window("Мониторинг"), Some(DockEntry::Monitor));
        assert_eq!(own_window("Настройки"), Some(DockEntry::Settings));
        assert_eq!(own_window("Программы"), Some(DockEntry::Programs));
        assert_eq!(own_window("Файлы"), Some(DockEntry::Files));
        assert_eq!(own_window("Редактор"), Some(DockEntry::Editor));
        assert_eq!(own_window("Терминал"), Some(DockEntry::Terminal));
        assert_eq!(own_window("Помощ"), None, "no guess at part of a name");
        assert_eq!(own_window("Steam"), None);
    }

    #[test]
    fn each_own_window_opens_as_its_dock_icon_does() {
        // Every entry has an action of the dock to open it with: none falls
        // through to the Помощник by mistake.
        for e in DockEntry::ALL {
            let action = nova_shell_ui::dock_action(e.app_ids()[0]);
            assert!(action.is_some() && !matches!(action, Some(Action::FocusApp(_))), "{e:?}: {action:?}");
            assert!(matches!(action, Some(Action::OpenBrain)) == (e == DockEntry::Brain), "{e:?}: {action:?}");
        }
    }
}

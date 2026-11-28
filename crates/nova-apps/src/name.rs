// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The human name of an app the title bars, the dock and the screenshot
//! picker show.

use crate::ids::{is_terminal, BROWSERS};

/// Human name of an app for the title bar (and the screenshot picker).
pub fn app_name(app_id: &str) -> String {
    match app_id {
        a if is_terminal(a) => "Терминал".into(),
        a if BROWSERS.contains(&a) => "Браузер".into(),
        "nova-files" => "Файлы".into(),
        "nova-brain" => "Помощник".into(),
        "nova-editor" => "Редактор".into(),
        "nova-shot" => "Разметка".into(),
        // A NovaOS in a window: «Стол агента», or a development one.
        "nova-agent-desk" | "nova-nested" => "NovaOS".into(),
        "nova-disks" => "Диски".into(),
        "nova-view" => "Просмотр".into(),
        "nova-monitor" => "Мониторинг".into(),
        "nova-settings" => "Настройки".into(),
        "nova-assistant-settings" => "Настройки Помощника".into(),
        "nova-programs" => "Программы".into(),
        // The polkit agent's password window (docs/POLKIT.md).
        "nova-polkit-agent" => "Система".into(),
        "claude" | "Claude" | "claude-desktop" | "com.anthropic.claudefordesktop" => "Claude".into(),
        "" => String::new(),
        other if other.contains('.') => reverse_dns_name(other),
        other => other.to_owned(),
    }
}

/// `org.telegram.desktop._1f2e…` → "Telegram", `org.gnome.Nautilus` →
/// "Nautilus": the last part that names the program.
fn reverse_dns_name(app_id: &str) -> String {
    let part = app_id
        .split('.')
        .rfind(|p| !p.is_empty() && !p.starts_with('_') && !matches!(p.to_ascii_lowercase().as_str(), "desktop" | "app" | "client"))
        .unwrap_or(app_id);
    let mut chars = part.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_windows_get_app_name_in_title() {
        assert_eq!(app_name("foot"), "Терминал");
        assert_eq!(app_name("nova-term-3"), "Терминал");
    }

    #[test]
    fn browsers_and_reverse_dns_ids_get_a_readable_name() {
        assert_eq!(app_name("google-chrome"), "Браузер");
        assert_eq!(app_name("org.telegram.desktop._d21aaf162271f749c45c72beab4e2b7c"), "Telegram");
        assert_eq!(app_name("org.gnome.Nautilus"), "Nautilus");
    }

    #[test]
    fn own_apps_are_named_in_russian_whatever_the_locale() {
        // «Просмотр» was «Preview» in the top bar: its .desktop file's Name[en] won (#2135).
        assert_eq!(app_name("nova-view"), "Просмотр");
        assert!(crate::OwnApp::ALL.iter().all(|a| app_name(a.app_id()) != a.app_id()), "every own app has a name");
    }
}

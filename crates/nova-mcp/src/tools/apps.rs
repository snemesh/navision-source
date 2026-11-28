// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Installed apps: list them with the package each came from, start one,
//! hide one from «Программы» or show it again, remove one with its package
//! manager.

use super::{desktop::act, text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{AppInfo, Request};
use serde_json::Value;

const NAME: &str = "App name as the apps tool lists it, or its .desktop file";

pub struct Apps;

impl ToolSet for Apps {
    fn tools(&self) -> Vec<Value> {
        [
            Tool::new(
                "apps",
                "List the graphical apps installed on this machine, one per line: the name (as launch_app takes it), its .desktop file, the package it came from (apt, snap or flatpak; none for the user's own files) and whether «Программы» hides it.",
            )
            .read_only(),
            Tool::new("launch_app", "Start an installed graphical app in NovaOS by its name (or part of it), as the user starts it from the launcher; NovaOS's own windows open by their names too (Помощник, Файлы, Редактор, Мониторинг, Настройки, Программы), as their dock icons do.").arg("name", "string", "App name, e.g. \"Google Chrome\""),
            Tool::new("hide_app", "Hide an installed app from the NovaOS «Программы» window, or show it again (hidden: false), as its icon's menu does; the choice is kept. Nothing is uninstalled.")
                .arg("name", "string", NAME)
                .arg("hidden", "boolean", "true hides it, false shows it again"),
            Tool::new(
                "remove_app",
                "Uninstall an app with the package manager it came from (apt, snap, flatpak), as «Удалить программу» does in «Программы». NovaOS asks the user for the administrator password in its own dialog. Returns once the removal has started: system_status shows its progress (packages), and apps no longer lists it when it is done. Refused for an app of no package, and when apt would remove other packages along with it. Ask the user before removing anything.",
            )
            .arg("name", "string", NAME),
        ]
        .into_iter()
        .map(Tool::json)
        .collect()
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let a = Args(args);
        let done = match name {
            "apps" => connect().and_then(|mut c| c.app_list().map(|apps| apps.iter().map(line).collect::<Vec<_>>().join("\n")).map_err(nova)),
            "launch_app" => a.text("name").and_then(|name| act(Request::Launch { name }, "Started.")),
            "hide_app" => a.text("name").and_then(|name| {
                let hidden = a.boolean("hidden")?;
                act(Request::HideApp { name, hidden }, if hidden { "Hidden from «Программы»." } else { "Shown in «Программы» again." })
            }),
            "remove_app" => a.text("name").and_then(|name| act(Request::RemoveApp { name }, "The removal has started; system_status shows its progress.")),
            _ => return None,
        };
        Some(done.map(|t| vec![text(t)]))
    }
}

/// `Steam — steam.desktop — apt steam-installer`, `— hidden` at the end.
fn line(app: &AppInfo) -> String {
    let package = app.package.as_ref().map_or_else(|| "no package".to_string(), ToString::to_string);
    let hidden = if app.hidden { " — hidden" } else { "" };
    format!("{} — {} — {package}{hidden}", app.name, app.file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_app_is_one_line_with_its_package() {
        let package = nova_ipc::Package::new(nova_ipc::Origin::Apt, "steam-installer");
        let steam = AppInfo { name: "Steam".into(), file: "steam.desktop".into(), hidden: false, package: Some(package), icon: None, app_id: String::new() };
        assert_eq!(line(&steam), "Steam — steam.desktop — apt steam-installer");
        let notes = AppInfo { name: "Notes".into(), file: "notes.desktop".into(), hidden: true, package: None, icon: None, app_id: String::new() };
        assert_eq!(line(&notes), "Notes — notes.desktop — no package — hidden");
    }

    #[test]
    fn hiding_needs_a_yes_or_no() {
        assert!(Apps.call("hide_app", &json!({ "name": "XTerm" })).unwrap().is_err());
        assert!(Apps.call("remove_app", &json!({})).unwrap().is_err());
        assert!(Apps.call("screenshot", &json!({})).is_none());
    }
}

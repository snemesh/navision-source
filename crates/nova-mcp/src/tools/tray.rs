// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tray: programs without a window (Telegram closed to the tray,
//! nm-applet, Steam) and what the user does to their icons in the top bar —
//! clicks, the wheel, the menu and its lines.

use super::{text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{describe_menu, find_line, find_tray, Request, TrayAct};
use serde_json::Value;

pub struct Tray;

const ITEM: &str = "The icon: its id from the tray tool, or words of its name (e.g. \"telegram\")";

impl ToolSet for Tray {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new("tray", "List the programs in the NovaOS tray (icons in the top bar of programs without a window, like Telegram closed to the tray or nm-applet): id, program, title, tooltip, status (passive ones are hidden from the bar), whether NovaOS draws a menu for it, and where its icon is.").read_only().json(),
            Tool::new(
                "tray_action",
                "Do to a tray icon what the user does: \"activate\" (a left click: the program shows its window, as a rule), \"secondary_activate\" (a middle click), \"context_menu\" (the program's own menu, for icons without one), \"scroll\" (the wheel, delta steps), \"menu\" (open its menu on screen and read its lines with their ids), \"pick\" (click a line of its menu by id or label words; a submenu line opens it), \"close_menu\".",
            )
            .arg("item", "string", ITEM)
            .arg("action", "string", "activate | secondary_activate | context_menu | scroll | menu | pick | close_menu")
            .optional("line", "string", "For pick: the line's id from menu, or words of its label")
            .optional("delta", "integer", "For scroll: steps, down (or right) positive")
            .optional("horizontal", "boolean", "For scroll: sideways")
            .json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "tray" => list(),
            "tray_action" => action(&Args(args)),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

fn list() -> Result<String, String> {
    let items = connect()?.tray().map_err(nova)?;
    if items.is_empty() {
        return Ok("The tray is empty.".into());
    }
    serde_json::to_string_pretty(&items).map_err(|e| e.to_string())
}

/// What `action` asks, before the compositor is asked anything.
fn act(a: &Args) -> Result<TrayAct, String> {
    Ok(match a.text("action")?.as_str() {
        "activate" => TrayAct::Activate,
        "secondary_activate" => TrayAct::SecondaryActivate,
        "context_menu" => TrayAct::ContextMenu,
        "scroll" => {
            let delta = a.number("delta")?;
            if delta.fract() != 0.0 || delta.abs() > 100.0 {
                return Err("delta is a whole number of steps, at most 100".into());
            }
            TrayAct::Scroll { delta: delta as i32, horizontal: a.0.get("horizontal").and_then(Value::as_bool).unwrap_or(false) }
        }
        "menu" => TrayAct::Menu,
        // The line is found once the menu is known.
        "pick" => TrayAct::Pick { item: 0 },
        "close_menu" => TrayAct::CloseMenu,
        other => return Err(format!("unknown action {other}")),
    })
}

/// A string argument that an agent may give as a number too (an id).
fn word(a: &Args, key: &str) -> Result<String, String> {
    match &a.0[key] {
        Value::Number(n) => Ok(n.to_string()),
        _ => a.text(key),
    }
}

fn action(a: &Args) -> Result<String, String> {
    let act = act(a)?;
    let key = word(a, "item")?;
    let mut c = connect()?;
    let items = c.tray().map_err(nova)?;
    let item = find_tray(&items, &key)?;
    let (id, name) = (item.id, if item.title.is_empty() { item.app.clone() } else { item.title.clone() });
    let act = match act {
        TrayAct::Menu => {
            let menu = c.tray_menu(id).map_err(nova)?;
            return Ok(format!("The menu of {name} is open on screen. Its lines (id, marks, label):\n{}", describe_menu(&menu)));
        }
        TrayAct::Pick { .. } => {
            let line = word(a, "line")?;
            let item = match line.parse::<i32>() {
                Ok(n) => n,
                Err(_) => find_line(&c.tray_menu(id).map_err(nova)?, &line)?,
            };
            TrayAct::Pick { item }
        }
        other => other,
    };
    c.act(&Request::TrayAction { id, action: act.clone() }).map_err(nova)?;
    Ok(match act {
        TrayAct::Pick { item } => format!("Clicked line {item} of the menu of {name}."),
        TrayAct::CloseMenu => format!("Closed the menu of {name}."),
        _ => format!("Done to {name}; a screenshot shows what the program did."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn actions_are_read_before_anything_is_asked() {
        assert_eq!(act(&Args(&json!({ "action": "activate" }))), Ok(TrayAct::Activate));
        assert_eq!(act(&Args(&json!({ "action": "scroll", "delta": -3 }))), Ok(TrayAct::Scroll { delta: -3, horizontal: false }));
        assert_eq!(act(&Args(&json!({ "action": "scroll", "delta": 1, "horizontal": true }))), Ok(TrayAct::Scroll { delta: 1, horizontal: true }));
        assert!(act(&Args(&json!({ "action": "scroll", "delta": 1.5 }))).is_err());
        assert!(act(&Args(&json!({ "action": "scroll" }))).is_err(), "scroll needs delta");
        assert!(act(&Args(&json!({ "action": "poke" }))).is_err());
        assert!(Tray.call("tray_action", &json!({ "item": "x", "action": "poke" })).unwrap().is_err());
        assert!(Tray.call("windows", &json!({})).is_none());
        assert_eq!(word(&Args(&json!({ "item": 3 })), "item"), Ok("3".into()), "an id as a number");
        assert_eq!(word(&Args(&json!({ "item": "telegram" })), "item"), Ok("telegram".into()));
    }
}

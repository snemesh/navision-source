// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Сочетания for agents: the shortcuts as the user sees them,
//! and a change to one. A change is the user's call, so NovaOS asks them
//! in its own window (`nova-comp/src/agent/ask.rs`) and the call waits for
//! their answer: «Разрешить» changes it, «Отмена» comes back as an error.

use super::{text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{Request, ShortcutTable};
use serde_json::Value;

pub struct Shortcuts;

/// How an asked change goes, said in each tool that makes one.
pub(super) const ASKED: &str = "NovaOS asks the user in a window of its own and the call waits for their answer, however long it takes: \
                     «Разрешить» does it, «Отмена» comes back as an error (then leave it, or ask the user in words why). \
                     Tell the user before the call what you ask and why.";

impl ToolSet for Shortcuts {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new(
                "shortcuts",
                "The keyboard shortcuts of NovaOS, as Settings → Сочетания shows them: action (the name set_shortcut takes), \
                 label (the user's words), table (pc, or mac for macOS mode), chords (in settings.json spelling, e.g. \
                 Super+Enter, Alt+#, Cmd+W @terminal), fixed (cannot be changed), custom (changed by the user).",
            )
            .read_only()
            .json(),
            Tool::new(
                "set_shortcut",
                format!(
                    "Change a keyboard shortcut of NovaOS, or put it back as it was by default (reset). Read shortcuts first: \
                     a chord another action has is refused before anything is asked. {ASKED}"
                ),
            )
            .optional("action", "string", "The action, as shortcuts lists it (terminal, close…); with reset and without it: every shortcut")
            .optional_strings("chords", "The new chords, all of the action's (an empty list: none); spelled as shortcuts shows them")
            .optional("reset", "boolean", "true: back to the default instead of chords")
            .optional("mac", "boolean", "The macOS-mode table rather than the PC one")
            .json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "shortcuts" => list(),
            "set_shortcut" => request(&Args(args)).and_then(|(req, said)| {
                connect()?.act(&req).map_err(nova)?;
                Ok(format!("The user allowed it: {said}. shortcuts shows them now."))
            }),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

fn list() -> Result<String, String> {
    let all = connect()?.shortcuts().map_err(nova)?;
    let lines: Vec<String> = all
        .iter()
        .map(|s| {
            let table = if s.table == ShortcutTable::Mac { " (mac)" } else { "" };
            let chords = if s.chords.is_empty() { "—".to_string() } else { s.chords.join(", ") };
            let marks = [(s.fixed, " fixed"), (s.custom, " custom")].iter().filter(|(on, _)| *on).map(|(_, m)| *m).collect::<String>();
            format!("{}{table}: {} = {chords}{marks}", s.action, s.label)
        })
        .collect();
    Ok(lines.join("\n"))
}

/// The request a call makes and how to say it is done, read before
/// anything is asked.
fn request(a: &Args) -> Result<(Request, String), String> {
    let mac = a.0["mac"].as_bool().unwrap_or(false);
    let action = match &a.0["action"] {
        Value::Null => None,
        _ => Some(a.text("action")?.trim().to_string()).filter(|s| !s.is_empty()),
    };
    if a.0["reset"].as_bool().unwrap_or(false) {
        if !a.0["chords"].is_null() {
            return Err("give chords or reset, not both".into());
        }
        let said = action.as_ref().map_or_else(|| "every shortcut is back to its default".to_string(), |n| format!("{n} is back to its default"));
        return Ok((Request::ResetShortcut { action, mac }, said));
    }
    let action = action.ok_or("action is missing: the action's name from shortcuts")?;
    let chords: Vec<String> = match &a.0["chords"] {
        Value::Array(list) => list.iter().map(|c| c.as_str().map(|s| s.trim().to_string()).ok_or("chords are text")).collect::<Result<_, _>>()?,
        // One chord given as text is a list of one.
        Value::String(one) => vec![one.trim().to_string()],
        _ => return Err("chords is missing: a list of chords (empty for none), or reset true".into()),
    };
    let said = if chords.is_empty() { format!("{action} has no shortcut") } else { format!("{action} is {}", chords.join(" or ")) };
    Ok((Request::SetShortcut { action, chords, mac }, said))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn req(v: Value) -> Result<Request, String> {
        request(&Args(&v)).map(|(r, _)| r)
    }

    #[test]
    fn a_call_is_read_before_the_user_is_asked() {
        let set = req(json!({ "action": "terminal", "chords": ["Super+Enter"] })).unwrap();
        assert_eq!(set, Request::SetShortcut { action: "terminal".into(), chords: vec!["Super+Enter".into()], mac: false });
        assert_eq!(req(json!({ "action": "terminal", "chords": "Super+Enter", "mac": true })).unwrap(), Request::SetShortcut { action: "terminal".into(), chords: vec!["Super+Enter".into()], mac: true });
        assert_eq!(req(json!({ "action": "close", "chords": [] })).unwrap(), Request::SetShortcut { action: "close".into(), chords: vec![], mac: false });
        assert_eq!(req(json!({ "reset": true })).unwrap(), Request::ResetShortcut { action: None, mac: false });
        assert_eq!(req(json!({ "reset": true, "action": "desk" })).unwrap(), Request::ResetShortcut { action: Some("desk".into()), mac: false });
        assert!(req(json!({ "action": "terminal" })).is_err(), "neither chords nor reset");
        assert!(req(json!({ "chords": ["Super+Enter"] })).is_err(), "whose chords");
        assert!(req(json!({ "action": "terminal", "chords": ["A"], "reset": true })).is_err());
        assert!(req(json!({ "action": "terminal", "chords": [1] })).is_err());
    }

    #[test]
    fn the_tools_say_the_user_is_asked() {
        let tools = Shortcuts.tools();
        assert!(tools[1]["description"].as_str().unwrap().contains("Разрешить"));
        assert_eq!(tools[1]["inputSchema"]["properties"]["chords"]["items"]["type"], "string");
        assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);
    }
}

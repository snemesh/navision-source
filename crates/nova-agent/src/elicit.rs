// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An MCP server's question to the user (MCP elicitation) that is a yes or
//! no: «Отправить в «Семья» от вашего имени?», asked by a server whose
//! settings want the person, not the model, to agree (`tg`, the user's
//! Telegram). Both CLIs pass such a question on to the program that runs
//! them — Claude Code as a `control_request` of subtype `elicitation`
//! (`requested_schema`), Codex as `mcpServer/elicitation/request`
//! (`requestedSchema`) — and both take `{action, content}` back.
//!
//! The question becomes an approval card of its own, answered only by the
//! user: by the click — «Разрешить» accepts it, anything else declines —
//! or aloud in a voice talk, once the window read them the card's words
//! whole ([`crate::consent`], [`crate::wire::Request::AnswerSaid`]). A form
//! with fields to fill in is not a yes or no and is declined, as before
//! (there is nothing to fill it in yet); so is a link to open (`url`).
//! Nothing answers it for the user — no mode, no «на сессию», no parent
//! task, no dispatcher (the service refuses every agent's door,
//! `nova-agentd`'s `hub/voiced`): the server asked precisely because the
//! model may not decide.

use crate::{words, Decision, Tool};
use serde_json::{json, Map, Value};

/// The card's tool, as its approval names it; no CLI's tool is called so.
pub const TOOL: &str = "mcp_elicitation";

/// What a server asks, as its card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked<'a> {
    pub server: &'a str,
    pub message: &'a str,
}

/// A question waiting for the user: what «Разрешить» sends back.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    content: Value,
}

/// The card for a server's question, when it is a yes or no: the
/// approval's tool and what waits for the answer. `None`: decline it.
///
/// A yes or no is a form (its schema given) with no fields, or with one boolean field (`tg`'s
/// `confirm`), which «Разрешить» sets to true; two fields or one of another
/// kind need answers the card cannot give.
pub fn confirmation(server: &str, message: &str, mode: &str, schema: &Value) -> Option<(Tool, Waiting)> {
    if !matches!(mode, "" | "form") || message.trim().is_empty() || !schema.is_object() {
        return None;
    }
    let fields = match schema.get("properties") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(fields)) => fields.clone(),
        Some(_) => return None,
    };
    let content = match fields.len() {
        0 => json!({}),
        1 => {
            let (name, field) = fields.iter().next()?;
            if field.get("type").and_then(Value::as_str) != Some("boolean") {
                return None;
            }
            json!({ name: true })
        }
        _ => return None,
    };
    let tool = Tool::Other { name: TOOL.into(), input: json!({ "server": server, "message": message }) };
    Some((tool, Waiting { content }))
}

/// The answer to send back for the user's `decision`. «На сессию» counts
/// as once: the next question of the server is asked again.
pub fn answer(waiting: &Waiting, decision: Decision) -> Value {
    match decision {
        Decision::Allow | Decision::AllowSession => json!({ "action": "accept", "content": waiting.content }),
        Decision::Deny => json!({ "action": "decline" }),
    }
}

/// The answer to a question that gets no card.
pub fn declined() -> Value {
    json!({ "action": "decline" })
}

/// The server's question `tool` carries; `None` when it is no such card.
pub fn read(tool: &Tool) -> Option<Asked<'_>> {
    let Tool::Other { name, input } = tool else { return None };
    if name != TOOL {
        return None;
    }
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("");
    Some(Asked { server: s("server"), message: s("message") })
}

/// The question as one line where cards are short: «tg спрашивает: …».
pub fn line(tool: &Tool) -> Option<String> {
    let asked = read(tool)?;
    Some(words::server_asks(asked.server, asked.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tg_schema() -> Value {
        json!({"type": "object", "properties": {"confirm": {"type": "boolean", "default": true, "description": "Да, выполнить"}}, "required": []})
    }

    #[test]
    fn a_yes_or_no_becomes_a_card_and_only_allow_accepts_it() {
        let (tool, waiting) = confirmation("tg", "Отправить в «Избранное» от вашего имени?\n\nпроверка", "form", &tg_schema()).expect("a card");
        let asked = read(&tool).unwrap();
        assert_eq!((asked.server, asked.message), ("tg", "Отправить в «Избранное» от вашего имени?\n\nпроверка"));
        assert_eq!(answer(&waiting, Decision::Allow), json!({"action": "accept", "content": {"confirm": true}}));
        assert_eq!(answer(&waiting, Decision::AllowSession), json!({"action": "accept", "content": {"confirm": true}}), "once, never remembered");
        assert_eq!(answer(&waiting, Decision::Deny), json!({"action": "decline"}));
        let (_, empty) = confirmation("x", "Продолжить?", "", &json!({"type": "object", "properties": {}})).unwrap();
        assert_eq!(answer(&empty, Decision::Allow), json!({"action": "accept", "content": {}}));
    }

    #[test]
    fn forms_to_fill_in_and_links_get_no_card() {
        let text = json!({"type": "object", "properties": {"name": {"type": "string"}}});
        let two = json!({"type": "object", "properties": {"confirm": {"type": "boolean"}, "remember": {"type": "boolean"}}});
        assert!(confirmation("x", "Ваше имя?", "form", &text).is_none());
        assert!(confirmation("x", "Подтвердить и запомнить?", "form", &two).is_none(), "the card cannot answer a second field");
        assert!(confirmation("x", "Войдите", "url", &Value::Null).is_none());
        assert!(confirmation("x", "Продолжить?", "form", &Value::Null).is_none(), "no schema: not a form it knows");
        assert!(confirmation("x", " ", "form", &tg_schema()).is_none(), "nothing to show the user");
        assert_eq!(declined(), json!({"action": "decline"}));
    }

    #[test]
    fn other_tools_are_not_its_cards() {
        assert!(read(&Tool::Other { name: crate::QUESTION_TOOL.into(), input: json!({}) }).is_none());
        assert!(read(&Tool::Command { command: "ls".into(), cwd: None }).is_none());
        let (tool, _) = confirmation("tg", "Отметить «VoX» прочитанным?", "form", &tg_schema()).unwrap();
        assert!(line(&tool).unwrap().contains("Отметить «VoX» прочитанным?"));
        assert_eq!(tool.summary(), line(&tool).unwrap(), "the short card says the question too");
    }
}

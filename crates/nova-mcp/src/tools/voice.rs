// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The voice of NovaOS for agents: report progress aloud in the voice the
//! user chose (Settings → Голос), through the compositor's one voice
//! service, and see which voices there are. Speech is the user's desktop's
//! even while the tools act on the agent's own desk; the user may forbid
//! agents to speak («Агентам можно говорить»), and the compositor refuses.

use super::{text, Args, Tool, ToolSet};
use crate::host::{connect_user, nova};
use nova_ipc::{Request, SpeechPriority};
use serde_json::Value;

pub struct Voice;

impl ToolSet for Voice {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new(
                "say",
                "Say a short sentence aloud to the user in the voice of NovaOS (Settings → Голос), e.g. to report progress or that a long task is done while the user looks away. Keep it short and plain, no code or markup. Refused when the user does not let agents speak. Returns the speech's id at once; the speech is queued behind more urgent ones.",
            )
            .arg("text", "string", "What to say, in the user's language (at most a few sentences)")
            .optional("priority", "string", "notification (default: after everything else), normal, or conversation (only when answering the user's spoken question)")
            .json(),
            Tool::new("voices", "List the voices of the engine NovaOS speaks with (id, gender, description, languages), and the one the user chose.").read_only().json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "say" => say(&Args(args)),
            "voices" => voices(),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

/// The request `say` makes, before the compositor is asked anything.
fn speak_request(a: &Args) -> Result<Request, String> {
    let words = a.text("text")?;
    if words.trim().is_empty() {
        return Err("text is empty: say something".into());
    }
    let priority = match a.0.get("priority").and_then(Value::as_str).unwrap_or("notification") {
        "notification" => SpeechPriority::Notification,
        "normal" => SpeechPriority::Normal,
        "conversation" => SpeechPriority::Conversation,
        other => return Err(format!("priority is notification, normal or conversation, not {other}")),
    };
    Ok(Request::Speak { text: words, voice: None, priority, utterance: None, more: false, agent: true })
}

fn say(a: &Args) -> Result<String, String> {
    let request = speak_request(a)?;
    let id = connect_user()?.speak(&request).map_err(nova)?;
    Ok(format!("Speaking (speech {id})."))
}

fn voices() -> Result<String, String> {
    let (engine, current, voices) = connect_user()?.voices().map_err(nova)?;
    let chosen = if current.is_empty() { "the engine's own voice for the language".to_string() } else { current };
    let list = serde_json::to_string_pretty(&voices).map_err(|e| e.to_string())?;
    Ok(format!("Engine {engine}, chosen: {chosen}.\n{list}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn say_is_an_agent_s_notification_unless_asked_otherwise() {
        let r = speak_request(&Args(&json!({ "text": "Сборка готова" }))).unwrap();
        assert_eq!(r, Request::Speak { text: "Сборка готова".into(), voice: None, priority: SpeechPriority::Notification, utterance: None, more: false, agent: true });
        let r = speak_request(&Args(&json!({ "text": "Да", "priority": "conversation" }))).unwrap();
        assert!(matches!(r, Request::Speak { priority: SpeechPriority::Conversation, agent: true, .. }));
        assert!(speak_request(&Args(&json!({ "text": " " }))).is_err());
        assert!(speak_request(&Args(&json!({ "text": "x", "priority": "loud" }))).is_err());
        assert!(speak_request(&Args(&json!({}))).is_err());
    }

    #[test]
    fn the_tools_describe_themselves() {
        let tools = Voice.tools();
        assert_eq!(tools[0]["name"], "say");
        assert_eq!(tools[0]["inputSchema"]["required"], json!(["text"]));
        assert_eq!(tools[0]["inputSchema"]["properties"]["priority"]["type"], "string");
        assert!(tools[0].get("annotations").is_none(), "say acts");
        assert_eq!(tools[1]["name"], "voices");
        assert_eq!(tools[1]["annotations"]["readOnlyHint"], true);
        assert!(Voice.call("teleport", &json!({})).is_none());
    }
}

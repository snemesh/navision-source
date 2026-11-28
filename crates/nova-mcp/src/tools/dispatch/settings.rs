// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! MCP adapter for the same dispatcher settings commands used by the controller.
use super::Dispatch;
use crate::tools::{text, Tool};
use nova_agent::{dispatcher_settings::Command, wire::{Message, Request}};
use serde_json::Value;

impl Dispatch {
    pub(super) fn settings_tools(&self) -> Vec<Value> {
        vec![Tool::new("dispatcher_settings", "Read or save dispatcher rules and project knowledge/instructions; read paginated audit. \
            Supply command as a JSON string: action=get with scope, or action=save with scope, expected_revision, \
            settings (only the fields to change; the rest stay as saved) and reason. \
            Project actions: project_get; project_save with expected_revision, reason and edit (field=instructions with text, \
            or field=knowledge with auto and paths; auto=false plus [] disables discovery). History actions history/project_history \
            use after_revision (start 0), optional max_bytes; follow next_revision until null. Get/Save omit audit. \
            Scope kind is defaults, system, or project with id. A dispatcher accesses only its own scope. \
            History includes the old and new text and reason; saved rules take effect on the next agent start. Returns at once.")
            .arg("command", "string", "JSON command using the dispatcher_settings protocol.").json()]
    }

    pub(super) fn settings_command(&self, args: &Value) -> Result<Vec<Value>, String> {
        let raw = args.get("command").and_then(Value::as_str).ok_or("command must be a JSON string")?;
        let mut value: Value = serde_json::from_str(raw).map_err(|e| format!("invalid settings command: {e}"))?;
        if value.get("action").and_then(Value::as_str) == Some("save") {
            self.over_saved(&mut value)?;
        }
        let command: Command = serde_json::from_value(value).map_err(|e| format!("invalid settings command: {e}"))?;
        self.reply(Request::DispatcherSettings { command: Box::new(command) }, |message| match message {
            Message::DispatcherSettings { snapshot } => Ok(vec![text(serde_json::to_string(&snapshot).unwrap_or_default())]),
            other => Err(Box::new(other)),
        })
    }

    /// A save's `settings` are the fields to change, put over the scope's saved ones (#1722): whole `Settings`
    /// with serde defaults, a model's save of `instructions` alone wiped the skill folders, the additions and
    /// inheritance. The revision the model read still guards the save against an edit in between.
    fn over_saved(&self, command: &mut Value) -> Result<(), String> {
        let scope = command.get("scope").cloned().ok_or("save needs scope")?;
        let scope = serde_json::from_value(scope).map_err(|e| format!("invalid settings command: {e}"))?;
        let saved = self.reply(Request::DispatcherSettings { command: Box::new(Command::Get { scope }) }, |message| match message {
            Message::DispatcherSettings { snapshot } => Ok(snapshot.record.settings),
            other => Err(Box::new(other)),
        })?;
        let Value::Object(mut whole) = serde_json::to_value(saved).map_err(|e| e.to_string())? else { return Err("settings".into()) };
        match command.get("settings") {
            Some(Value::Object(given)) => over(&mut whole, given),
            _ => return Err("save needs settings: an object of the fields to change".into()),
        }
        command["settings"] = Value::Object(whole);
        Ok(())
    }
}

/// `given` put over `saved` at every depth: an object named (the soul) keeps the fields it does not name;
/// anything else named — a text, a list — is taken whole.
fn over(saved: &mut serde_json::Map<String, Value>, given: &serde_json::Map<String, Value>) {
    for (key, value) in given {
        match (saved.get_mut(key), value) {
            (Some(Value::Object(old)), Value::Object(new)) => over(old, new),
            _ => drop(saved.insert(key.clone(), value.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{dispatch::tests::Fake, ToolSet};
    use nova_agent::dispatcher_settings::{Catalog, Scope};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn dispatcher_settings_tool_uses_the_shared_protocol_and_rejects_malformed_commands() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let fake = Fake { seen: seen.clone(), reply: Box::new(|_| Ok(Message::DispatcherSettings {
            snapshot: Box::new(Catalog::default().snapshot(&Scope::System)),
        })) };
        let dispatch = Dispatch::new(Box::new(fake), Some(1));
        assert!(dispatch.tools().iter().any(|t| t["name"] == "dispatcher_settings"));
        assert!(dispatch.call("dispatcher_settings", &json!({"command":"{"})).unwrap().is_err());
        let command = Command::Get { scope: Scope::System };
        let args = json!({"command":serde_json::to_string(&command).unwrap()});
        assert!(dispatch.call("dispatcher_settings", &args).unwrap().is_ok());
        assert_eq!(*seen.lock().unwrap(), vec![Request::DispatcherSettings { command: Box::new(command) }]);
    }

    #[test]
    fn project_manual_empty_and_audit_cursor_are_forwarded_by_the_same_mcp_tool() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let fake = Fake { seen: seen.clone(), reply: Box::new(|_| Ok(Message::DispatcherSettings {
            snapshot: Box::new(Catalog::default().snapshot(&Scope::Project { id: "p1".into() })),
        })) };
        let dispatch = Dispatch::new(Box::new(fake), Some(1));
        let save = json!({"action":"project_save", "scope":{"kind":"project","id":"p1"},
            "expected_revision":3,"edit":{"field":"knowledge","auto":false,"paths":[]},"reason":"manual"});
        let history = json!({"action":"project_history", "scope":{"kind":"project","id":"p1"},"after_revision":5});
        for command in [save, history] {
            assert!(dispatch.call("dispatcher_settings", &json!({"command":command.to_string()})).unwrap().is_ok());
        }
        let requests = seen.lock().unwrap();
        let Request::DispatcherSettings { command } = &requests[0] else { panic!() };
        assert!(matches!(command.as_ref(), Command::ProjectSave { expected_revision: 3, edit, reason, .. }
            if edit == &nova_agent::dispatcher_settings::project::Edit::Knowledge { auto: false, paths: vec![] } && reason == "manual"));
        let Request::DispatcherSettings { command } = &requests[1] else { panic!() };
        assert!(matches!(command.as_ref(), Command::ProjectHistory { after_revision: 5, max_bytes: None, .. }));
    }

    #[test]
    fn a_save_changes_only_the_fields_it_names() {
        let mut saved = nova_agent::dispatcher_settings::Settings { instructions: "old".into(), inherit_defaults: false,
            skill_roots: vec!["/srv/skills".into()], manager_additions: "keep".into(), ..Default::default() };
        saved.extra.clear();
        let mut catalog = Catalog::default();
        catalog.save(Scope::System, 0, saved, "first".into(), 1).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = catalog.snapshot(&Scope::System);
        let fake = Fake { seen: seen.clone(), reply: Box::new(move |_| Ok(Message::DispatcherSettings { snapshot: Box::new(reply.clone()) })) };
        let dispatch = Dispatch::new(Box::new(fake), Some(1));
        let save = json!({"action":"save","scope":{"kind":"system"},"expected_revision":1,"settings":{"instructions":"new"},"reason":"r"});
        assert!(dispatch.call("dispatcher_settings", &json!({"command":save.to_string()})).unwrap().is_ok());
        let requests = seen.lock().unwrap();
        let Request::DispatcherSettings { command } = requests.last().unwrap() else { panic!() };
        let Command::Save { settings, .. } = command.as_ref() else { panic!("{command:?}") };
        assert_eq!(settings.instructions, "new");
        assert_eq!((settings.inherit_defaults, settings.skill_roots.clone(), settings.manager_additions.as_str()),
            (false, vec!["/srv/skills".to_string()], "keep"), "the fields it did not name stay as saved");
    }

    /// Ревью-2: сохранение одного поля души (`soul.humor`) — «только поля,
    /// которые меняются» — не стирает описание и примеры, что человек
    /// написал в «Настройке души».
    #[test]
    fn review2_a_save_of_one_soul_field_keeps_the_rest_of_the_soul() {
        use nova_agent::soul::{Example, Humor, Soul};
        let soul = Soul { text: Some("Моя душа: сухо и по делу".into()), own: vec![Example { text: "мой пример".into(), source: "добавлено вами".into() }],
            dark: false, ..Soul::default() };
        let saved = nova_agent::dispatcher_settings::Settings { soul: Some(soul), ..Default::default() };
        let mut catalog = Catalog::default();
        catalog.save(Scope::System, 0, saved, "first".into(), 1).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = catalog.snapshot(&Scope::System);
        let fake = Fake { seen: seen.clone(), reply: Box::new(move |_| Ok(Message::DispatcherSettings { snapshot: Box::new(reply.clone()) })) };
        let dispatch = Dispatch::new(Box::new(fake), Some(1));
        let save = json!({"action":"save","scope":{"kind":"system"},"expected_revision":1,"settings":{"soul":{"humor":"sharp"}},"reason":"острее"});
        assert!(dispatch.call("dispatcher_settings", &json!({"command":save.to_string()})).unwrap().is_ok());
        let requests = seen.lock().unwrap();
        let Request::DispatcherSettings { command } = requests.last().unwrap() else { panic!() };
        let Command::Save { settings, .. } = command.as_ref() else { panic!("{command:?}") };
        let soul = settings.soul.clone().expect("a soul");
        assert_eq!(soul.humor, Humor::Sharp);
        assert_eq!((soul.text.as_deref(), soul.own.len(), soul.dark), (Some("Моя душа: сухо и по делу"), 1, false),
            "the soul's fields it did not name stay as saved");
    }
}

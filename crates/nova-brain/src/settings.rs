// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a new chat starts with, from Settings → Помощник: the compositor's
//! `settings.json` read into a [`NewChat`]. The Помощник window and the
//! terminal's agent (`nova-ctl term`) start their chats the same way.

use crate::{Autonomy, NewChat};
use nova_agent::roles::Choice;
use std::path::PathBuf;

/// `$XDG_CONFIG_HOME/nova/settings.json` (default `~/.config/nova`), as the
/// compositor has it (`nova_app::look::settings_path` is the same path).
pub fn settings_path() -> PathBuf {
    nova_paths::xdg::settings()
}

/// The subscription, its model and the autonomy chosen in `settings`
/// (the file's text; anything unreadable gives the defaults).
pub fn new_chat(settings: &str, cwd: String) -> NewChat {
    let v: serde_json::Value = serde_json::from_str(settings).unwrap_or_default();
    let Choice { provider, model } = Choice::parse(settings);
    let autonomy = if v.get("autonomy").and_then(|x| x.as_u64()) == Some(1) { Autonomy::Auto } else { Autonomy::Ask };
    NewChat { provider, model, autonomy, cwd, profile: None }
}

/// The model Settings' role «Чаты» chose for `provider`'s CLI in
/// `settings` (an older file's `<id>_model` too); `None`: its default. A
/// new chat moved to another agent («Агент ›») takes it.
pub fn chat_model(settings: &str, provider: crate::Provider) -> Option<String> {
    let mut models = nova_agent::roles::RoleModels::parse(settings);
    models.adopt_older(&serde_json::from_str(settings).unwrap_or_default());
    models.chats.get(provider).map(String::from)
}

/// Speak the language `settings` chose (Settings → Помощник → «Язык»)
/// from now on; none chosen: as before.
pub fn speak(settings: &str) {
    nova_agent::roles::RoleModels::parse(settings).speak();
}

/// [`new_chat`] from the settings file on disk.
pub fn read_new_chat(cwd: String) -> NewChat {
    new_chat(&std::fs::read_to_string(settings_path()).unwrap_or_default(), cwd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Provider;

    #[test]
    fn new_chats_follow_settings() {
        let chat = new_chat(r#"{"assistant":1,"codex_model":"gpt-5","claude_model":"opus","autonomy":1}"#, "/p".into());
        assert_eq!(chat, NewChat { provider: Provider::CODEX, model: Some("gpt-5".into()), autonomy: Autonomy::Auto, cwd: "/p".into(), profile: None });
        let chat = new_chat(r#"{"claude_model":null}"#, "/p".into());
        assert_eq!(chat, NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/p".into(), profile: None });
        assert_eq!(new_chat("not json", "/p".into()).provider, Provider::CLAUDE);
    }

    #[test]
    fn another_agents_chat_model_is_its_own() {
        let text = r#"{"assistant":0,"role_models":{"chats":{"codex":"gpt-5"}},"claude_model":"opus"}"#;
        assert_eq!(chat_model(text, Provider::CODEX).as_deref(), Some("gpt-5"));
        assert_eq!(chat_model(text, Provider::CLAUDE).as_deref(), Some("opus"), "an older file's");
        assert_eq!(chat_model(text, Provider::named("opencode")), None);
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The models Claude Code offers the main subscription: the `models` of its
//! answer to `initialize` (the list its own `/model` shows, the SDK's
//! `supportedModels`), each with the efforts it takes. The menus get its
//! aliases and the models newer than an alias of their family (Fable 5.2
//! while `fable` still runs 5.1); older pinned versions are what an
//! agent's page offers to add. Nothing the CLI did not list is offered:
//! when it does not answer, its three aliases, which it always takes.

use crate::detect::{Catalog, Model};
use serde_json::Value;
use std::process::Command;

/// How long Claude Code may take to list its models: it starts, reads the
/// user's settings and may ask Anthropic which models the subscription
/// has, on a desktop that is itself starting (it answered in 0.25 s on an
/// idle build-node). Then it is killed and the menus offer its aliases.
const MODELS_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The control request's id, to know its answer among the lines.
const ASK: &str = "nova-models";

/// The models, else (it is missing, did not answer, answered nothing) its
/// aliases.
pub(super) fn catalog() -> Catalog {
    list().unwrap_or_else(|| Catalog { models: aliases(), more: Vec::new() })
}

/// The aliases Claude Code takes whatever its subscription
/// (<https://code.claude.com/docs/en/model-config>).
pub(super) fn aliases() -> Vec<Model> {
    [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")].map(|(id, label)| Model { id: id.into(), label: label.into(), efforts: Vec::new() }).to_vec()
}

fn list() -> Option<Catalog> {
    let program = crate::detect::find(super::ID)?;
    let hello = format!(r#"{{"type":"control_request","request_id":"{ASK}","request":{{"subtype":"initialize"}}}}"#) + "\n";
    let mut command = Command::new(program);
    command
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        // Nothing kept, no MCP server started: only the list is wanted.
        .args(["--no-session-persistence", "--strict-mcp-config"])
        .current_dir(nova_paths::xdg::home());
    if let Some((var, folder)) = main_subscription() {
        command.env(var, folder);
    }
    let is_reply = |line: &str| serde_json::from_str::<Value>(line).is_ok_and(|v| v["type"] == "control_response" && v["response"]["request_id"] == ASK);
    // Its input stays open (on EOF it may end before answering); killed,
    // with its group, once it has answered.
    let line = match nova_child::probe::ask(command, hello.as_bytes(), false, MODELS_WAIT, is_reply) {
        Ok(line) => line,
        Err(err) => {
            tracing::warn!(%err, "Claude Code did not list its models; its aliases offered");
            return None;
        }
    };
    let catalog = parse(&serde_json::from_str(&line).ok()?);
    if catalog.is_none() {
        tracing::warn!("Claude Code listed no models; its aliases offered");
    }
    catalog
}

/// The variable and folder of the main subscription when it is one of the
/// user's own ([`crate::accounts`]): its models are the ones new chats get.
/// `None`: the user's own login, as the CLI finds it.
fn main_subscription() -> Option<(&'static str, std::path::PathBuf)> {
    let accounts = crate::accounts::Accounts::user();
    let account = accounts.get(accounts.main_of(super::ID).ok()??).ok()??;
    let folder = account.folder().filter(|f| f.is_dir())?;
    Some((account.home()?.var, folder))
}

/// The catalog in the answer to `initialize`; `None` when it lists none.
pub(super) fn parse(reply: &Value) -> Option<Catalog> {
    let listed: Vec<Listed> = reply["response"]["response"]["models"].as_array()?.iter().filter_map(Listed::of).filter(|l| l.model.id != "default").collect();
    if listed.is_empty() {
        return None;
    }
    // What each family's alias runs now.
    let runs: Vec<Version> = listed.iter().filter(|l| l.alias()).filter_map(|l| version(&l.resolved)).collect();
    let superseded = |l: &Listed| !l.alias() && version(&l.model.id).is_some_and(|v| runs.iter().any(|a| a.family == v.family && a.number >= v.number));
    let (more, models): (Vec<Listed>, Vec<Listed>) = listed.into_iter().partition(superseded);
    Some(Catalog { models: models.into_iter().map(|l| l.model).collect(), more: more.into_iter().map(|l| l.model).collect() })
}

/// A model as Claude Code lists it.
struct Listed {
    model: Model,
    /// The model it runs now (an alias's newest).
    resolved: String,
}

impl Listed {
    fn of(m: &Value) -> Option<Listed> {
        let id = m["value"].as_str().filter(|v| !v.is_empty())?.to_string();
        let label = m["displayName"].as_str().filter(|d| !d.is_empty()).unwrap_or(&id).to_string();
        let efforts = match m["supportsEffort"].as_bool() {
            Some(true) => m["supportedEffortLevels"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect(),
            _ => Vec::new(),
        };
        let resolved = m["resolvedModel"].as_str().unwrap_or(&id).to_string();
        Some(Listed { model: Model { id, label, efforts }, resolved })
    }

    /// An alias (`opus`, `fable`, `sonnet[1m]`) follows the newest of its
    /// family; a full name (`claude-opus-4-8`) is pinned.
    fn alias(&self) -> bool {
        !self.model.id.starts_with("claude-")
    }
}

/// A full model name's family and version: `claude-fable-5-2` is fable
/// (5, 2), `claude-haiku-4-5-20251001` haiku (4, 5).
#[derive(Debug, PartialEq)]
struct Version {
    family: String,
    number: Vec<u32>,
}

fn version(id: &str) -> Option<Version> {
    // `[1m]` and the like name a context, not a version.
    let mut parts = id.split('[').next()?.strip_prefix("claude-")?.split('-');
    let family = parts.next().filter(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_alphabetic()))?.to_string();
    // A date (8 digits) ends the version.
    let number: Vec<u32> = parts.take_while(|p| p.len() < 8).map_while(|p| p.parse().ok()).collect();
    (!number.is_empty()).then_some(Version { family, number })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude Code 2.1.319's answer on a Claude Ultra subscription
    /// (2026-11-14), the account left out.
    const REPLY: &str = include_str!("models_2.1.319.json");

    fn ids(models: &[Model]) -> Vec<&str> {
        models.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn the_menus_get_the_aliases_and_what_is_newer_than_them() {
        let c = parse(&serde_json::from_str(REPLY).unwrap()).unwrap();
        assert_eq!(ids(&c.models), ["opus", "claude-fable-5-2", "sonnet", "haiku", "fable"], "in the CLI's order, without its «default»");
        assert_eq!(
            ids(&c.more),
            ["claude-haiku-4-5-20251001", "claude-sonnet-5", "claude-opus-5", "claude-fable-5", "claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6", "claude-sonnet-4-6"]
        );
        let label = |id: &str| c.models.iter().chain(&c.more).find(|m| m.id == id).unwrap().label.clone();
        assert_eq!((label("claude-fable-5-2"), label("opus"), label("fable")), ("Fable 5.2".into(), "Opus 5.5".into(), "Fable 5.1".into()));
    }

    #[test]
    fn a_model_takes_the_efforts_it_lists() {
        let c = parse(&serde_json::from_str(REPLY).unwrap()).unwrap();
        let of = |id: &str| c.models.iter().chain(&c.more).find(|m| m.id == id).unwrap().efforts.clone();
        assert_eq!(of("claude-fable-5-2"), ["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(of("claude-opus-4-6"), ["low", "medium", "high", "max"]);
        assert!(of("claude-haiku-4-5-20251001").is_empty(), "no effort said: the common list");
    }

    #[test]
    fn an_alias_catching_up_sends_the_pinned_one_to_the_more() {
        let reply = serde_json::json!({"type": "control_response", "response": {"request_id": ASK, "response": {"models": [
            {"value": "fable", "resolvedModel": "claude-fable-5-2", "displayName": "Fable 5.2"},
            {"value": "claude-fable-5-2", "displayName": "Fable 5.2"},
            {"value": "claude-fable-6", "displayName": "Fable 6"},
            {"value": "claude-nova", "displayName": "Nova"},
            {"value": "opus[1m]", "resolvedModel": "claude-opus-5-5[1m]"},
        ]}}});
        let c = parse(&reply).unwrap();
        assert_eq!(ids(&c.models), ["fable", "claude-fable-6", "claude-nova", "opus[1m]"], "newer and unknown names stay in the menus");
        assert_eq!(ids(&c.more), ["claude-fable-5-2"]);
        assert_eq!(c.models[3].label, "opus[1m]", "no name: its id");
    }

    #[test]
    fn nothing_listed_is_no_catalog() {
        for reply in [r#"{"type":"control_response","response":{"response":{}}}"#, r#"{"response":{"response":{"models":[{"value":"default"}]}}}"#] {
            assert!(parse(&serde_json::from_str(reply).unwrap()).is_none(), "{reply}");
        }
    }

    /// The installed Claude Code answers and every model offered is one it
    /// listed (needs it signed in: `NOVA_TEST_REAL_HOME=1 cargo test -- --ignored`).
    #[test]
    #[ignore = "runs the installed, signed-in Claude Code"]
    fn the_installed_cli_lists_its_models() {
        let c = list().expect("Claude Code listed its models");
        assert!(c.models.iter().any(|m| m.id == "opus"), "{c:?}");
        assert!(c.models.iter().chain(&c.more).all(|m| m.id != "default" && !m.label.is_empty()), "{c:?}");
        eprintln!("menus: {:?}\nmore: {:?}", ids(&c.models), ids(&c.more));
    }

    #[test]
    fn versions_are_read_from_full_names() {
        let v = |f: &str, n: &[u32]| Some(Version { family: f.into(), number: n.to_vec() });
        assert_eq!(version("claude-fable-5-2"), v("fable", &[5, 2]));
        assert_eq!(version("claude-haiku-4-5-20251001"), v("haiku", &[4, 5]));
        assert_eq!(version("claude-opus-5"), v("opus", &[5]));
        assert_eq!(version("claude-opus-5-5[1m]"), v("opus", &[5, 5]), "a context is not a version");
        for none in ["opus", "claude-nova", "claude-3-opus", "gpt-5"] {
            assert_eq!(version(none), None, "{none}");
        }
    }
}

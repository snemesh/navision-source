// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user set about each CLI's models in the Помощник's settings
//! (the agent's page): models hidden from the menus, models of their own
//! the CLI takes by id though it does not list them, and each model's
//! effort when a role chooses none. Kept with the roles' choices
//! ([`crate::roles::RoleModels::models`]), by the CLI's id: the
//! subscriptions of one CLI offer the same models.

use crate::{detect::Model, Provider};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One CLI's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliModels {
    /// Ids left out of the menus.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// Ids the user added, after the CLI's own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<String>,
    /// A model's effort when nothing else chooses one, by its id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub efforts: BTreeMap<String, String>,
}

impl CliModels {
    fn is_empty(&self) -> bool {
        *self == CliModels::default()
    }
}

/// Every CLI's, by its id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ModelPrefs(BTreeMap<String, CliModels>);

impl ModelPrefs {
    pub fn is_empty(&self) -> bool {
        self.0.values().all(CliModels::is_empty)
    }

    pub fn of(&self, provider: Provider) -> CliModels {
        self.0.get(provider.as_str()).cloned().unwrap_or_default()
    }

    /// Change `provider`'s with `f`; one left with nothing is dropped.
    pub fn change(&mut self, provider: Provider, f: impl FnOnce(&mut CliModels)) {
        let mut m = self.of(provider);
        f(&mut m);
        if m.is_empty() {
            self.0.remove(provider.as_str());
        } else {
            self.0.insert(provider.as_str().to_string(), m);
        }
    }

    /// `model`'s effort of `provider` when nothing else chooses one.
    pub fn effort(&self, provider: Provider, model: &str) -> Option<&str> {
        self.0.get(provider.as_str())?.efforts.get(model).map(String::as_str).filter(|e| !e.is_empty())
    }

    /// The models a menu offers of `provider`: the CLI's `listed` ones
    /// without the hidden, then the user's own.
    pub fn shown(&self, provider: Provider, listed: &[Model]) -> Vec<Model> {
        let m = self.of(provider);
        let own = m.custom.iter().filter(|id| !listed.iter().any(|l| &l.id == *id)).map(|id| Model { id: id.clone(), label: id.clone(), efforts: Vec::new() });
        listed.iter().filter(|l| !m.hidden.contains(&l.id)).cloned().chain(own).collect()
    }

    /// Show or hide `model` of `provider`.
    pub fn set_hidden(&mut self, provider: Provider, model: &str, hidden: bool) {
        self.change(provider, |m| {
            m.hidden.retain(|h| h != model);
            if hidden {
                m.hidden.push(model.to_string());
            }
        });
    }

    /// Add a model of the user's own; a blank or a known one changes nothing.
    pub fn add(&mut self, provider: Provider, model: &str) -> bool {
        let model = model.trim();
        if model.is_empty() || model.chars().any(char::is_whitespace) || self.of(provider).custom.iter().any(|c| c == model) {
            return false;
        }
        self.change(provider, |m| m.custom.push(model.to_string()));
        true
    }

    /// Forget a model of the user's own, with its effort.
    pub fn remove(&mut self, provider: Provider, model: &str) {
        self.change(provider, |m| {
            m.custom.retain(|c| c != model);
            m.hidden.retain(|h| h != model);
            m.efforts.remove(model);
        });
    }

    /// `model`'s effort of `provider` when nothing else chooses one; `None`: the CLI's own.
    pub fn set_effort(&mut self, provider: Provider, model: &str, effort: Option<String>) {
        self.change(provider, |m| match effort.filter(|e| !e.is_empty()) {
            Some(e) => {
                m.efforts.insert(model.to_string(), e);
            }
            None => {
                m.efforts.remove(model);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed() -> Vec<Model> {
        ["opus", "sonnet", "haiku"].map(|id| Model { id: id.into(), label: id.into(), efforts: Vec::new() }).to_vec()
    }

    #[test]
    fn menus_leave_out_the_hidden_and_offer_the_users_own() {
        let mut p = ModelPrefs::default();
        p.set_hidden(Provider::CLAUDE, "haiku", true);
        assert!(p.add(Provider::CLAUDE, " claude-opus-4-8 "));
        assert!(!p.add(Provider::CLAUDE, "claude-opus-4-8"), "once");
        assert!(!p.add(Provider::CLAUDE, "two words"));
        let ids: Vec<String> = p.shown(Provider::CLAUDE, &listed()).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["opus", "sonnet", "claude-opus-4-8"]);
        assert_eq!(p.shown(Provider::CODEX, &listed()).len(), 3, "another CLI's are its own");
        p.set_hidden(Provider::CLAUDE, "haiku", false);
        p.remove(Provider::CLAUDE, "claude-opus-4-8");
        assert!(p.is_empty(), "nothing left: nothing kept");
    }

    #[test]
    fn a_model_keeps_its_effort() {
        let mut p = ModelPrefs::default();
        p.set_effort(Provider::CLAUDE, "opus", Some("high".into()));
        assert_eq!(p.effort(Provider::CLAUDE, "opus"), Some("high"));
        assert_eq!(p.effort(Provider::CLAUDE, "sonnet"), None);
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(text, r#"{"claude":{"efforts":{"opus":"high"}}}"#);
        assert_eq!(serde_json::from_str::<ModelPrefs>(&text).unwrap(), p);
        p.set_effort(Provider::CLAUDE, "opus", None);
        assert!(p.is_empty());
    }
}

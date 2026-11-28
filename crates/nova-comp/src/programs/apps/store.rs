// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the user's rules of «Программы» are kept: behind [`RuleStore`],
//! a JSON file next to `settings.json` ([`JsonFile`]) on the desktop.

use super::rules::{self, Rule};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Keeps the user's rules.
pub trait RuleStore {
    /// The rules kept; none when there are none or they cannot be read
    /// (what cannot be read is kept aside, the next save writes over it).
    fn load(&self) -> Vec<Rule>;
    /// Keeps `rules`, off the caller's thread.
    fn save(&self, rules: &[Rule]);
}

/// `$XDG_CONFIG_HOME/nova/apps.json`: `{"rules": [...]}`.
pub struct JsonFile {
    path: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    rules: Vec<Rule>,
}

impl JsonFile {
    pub fn new() -> Self {
        Self { path: crate::settings::Settings::path().with_file_name("apps.json") }
    }
}

impl RuleStore for JsonFile {
    fn load(&self) -> Vec<Rule> {
        // A broken file is kept beside: the next «Скрыть» writes over it.
        crate::fs::kept::load::<File>(&self.path, "apps").rules
    }

    fn save(&self, rules: &[Rule]) {
        let bytes = serde_json::to_vec_pretty(&File { rules: rules.to_vec() }).unwrap_or_default();
        crate::fs::disk::write(self.path.clone(), bytes, "apps");
    }
}

/// NovaOS's rules and the user's, the user's kept in a [`RuleStore`].
pub struct AppRules {
    store: Box<dyn RuleStore>,
    user: Vec<Rule>,
}

impl AppRules {
    pub fn new(store: Box<dyn RuleStore>) -> Self {
        let user = store.load();
        Self { store, user }
    }

    /// Every rule, NovaOS's first: what a scan applies.
    pub fn all(&self) -> Vec<Rule> {
        rules::builtin().into_iter().chain(self.user.iter().cloned()).collect()
    }

    /// The user's rules as their file says now ([`crate::session::reload`]).
    pub fn set_user(&mut self, user: Vec<Rule>) {
        self.user = user;
    }

    /// Hides `.desktop` file `app` from «Программы» or shows it again, and
    /// keeps the choice. `by_default`: whether NovaOS's rules hide it
    /// ([`super::AppEntry::default_hidden`]).
    pub fn set_hidden(&mut self, app: &str, hidden: bool, by_default: bool) {
        rules::set_hidden(&mut self.user, app, hidden, by_default);
        self.store.save(&self.user);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    /// Rules kept in memory, for tests.
    #[derive(Clone, Default)]
    pub struct Memory(pub Rc<RefCell<Vec<Rule>>>);

    impl RuleStore for Memory {
        fn load(&self) -> Vec<Rule> {
            self.0.borrow().clone()
        }
        fn save(&self, rules: &[Rule]) {
            *self.0.borrow_mut() = rules.to_vec();
        }
    }

    #[test]
    fn a_choice_is_kept_and_comes_after_novaos_rules() {
        let kept = Memory::default();
        let mut rules = AppRules::new(Box::new(kept.clone()));
        rules.set_hidden("gimp.desktop", true, false);
        assert_eq!(kept.0.borrow().len(), 1);
        let again = AppRules::new(Box::new(kept.clone()));
        let all = again.all();
        assert_eq!(all.last().unwrap().app, "gimp.desktop");
        assert!(rules::look(&all, "gimp.desktop", "GIMP", |_| false).hidden);
    }

    #[test]
    fn a_broken_file_is_kept_beside_before_a_hide_writes_over_it() {
        // A slip of a hand edit read as no rules, and the next «Скрыть»
        // saved its one rule over every rule the user had.
        let dir = std::env::temp_dir().join(format!("nova-apps-broken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("apps.json");
        let text = b"{\"rules\":[{\"app\":\"steam.desktop\",\"hide\":true},{\"app\":\"gimp\xff.desktop\",\"hide\":true},]}";
        std::fs::write(&path, text).unwrap();
        let mut rules = AppRules::new(Box::new(JsonFile { path: path.clone() }));
        rules.set_hidden("vlc.desktop", true, false);
        crate::fs::disk::flush();
        let kept = std::fs::read(dir.join("apps.json.broken"));
        let now = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept.ok().as_deref(), Some(&text[..]), "the user's rules are lost: apps.json is now {now}");
        assert!(now.contains("vlc.desktop"), "the new choice is kept: {now}");
    }

    #[test]
    fn the_file_round_trips_and_a_broken_one_is_empty() {
        let dir = std::env::temp_dir().join(format!("nova-apps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = JsonFile { path: dir.join("apps.json") };
        assert!(file.load().is_empty(), "no file yet");
        std::fs::write(&file.path, r#"{"rules":[{"app":"a.desktop","hide":true}]}"#).unwrap();
        assert_eq!(file.load(), vec![Rule { app: "a.desktop".into(), hide: Some(true), ..Default::default() }]);
        std::fs::write(&file.path, "{not json").unwrap();
        assert!(file.load().is_empty());
        // Its copy is written before the folder goes.
        crate::fs::disk::flush();
        std::fs::remove_dir_all(dir).unwrap();
    }
}

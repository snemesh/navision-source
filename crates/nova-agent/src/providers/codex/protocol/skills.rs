// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`Skills`] as Codex loads them (0.164, seen on a `CODEX_HOME` of its
//! own): it finds `.agents/skills` from the working folder up to its
//! repository's root, `$CODEX_HOME/skills` and `~/.agents/skills` by
//! itself, never `.claude/skills`; any other root of skills it takes from
//! the app server's `skills/extraRoots/set` (absolute paths of
//! `<root>/<name>/SKILL.md`), and its model is told those skills with its
//! own (`<skills_instructions>` of the request, seen through a stand-in
//! model server). A root given twice is listed once, one that is not there
//! is none. So every root goes: the project folders' `.claude/skills` and
//! `.agents/skills`, NovaOS's pack's `skills` and the user's of the other
//! CLIs. They are set after `initialize` and before the thread starts,
//! which waits for the answer; a Codex without the request (an error) goes
//! on without them.

use super::CodexProtocol;
use crate::{skills::Skills, CliCommand, Event, Step};
use serde_json::{json, Value};

/// Every root of skills of `skills` Codex is told, absolute, each once.
pub(super) fn roots(skills: &Skills) -> Vec<String> {
    let all = skills.folder_roots().chain(skills.pack_roots()).chain(skills.roots.iter().cloned());
    let mut roots: Vec<String> = Vec::new();
    for root in all.filter(|r| r.is_absolute()) {
        let root = root.to_string_lossy().into_owned();
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

impl CodexProtocol {
    /// `skills/extraRoots/set`, when there are skills to give; the thread
    /// starts once it is answered ([`Self::skills_answered`]).
    pub(super) fn skills_request(&mut self) -> Option<String> {
        if self.skill_roots.is_empty() {
            return None;
        }
        let (id, line) = self.request("skills/extraRoots/set", json!({ "extraRoots": self.skill_roots }));
        self.skills_req = Some(id);
        Some(line)
    }

    /// The answer `msg` to request `id` if it is the skills': the thread is
    /// asked for now, with them or (refused) without.
    pub(super) fn skills_answered(&mut self, id: Option<u64>, msg: &Value, step: &mut Step) -> bool {
        if id.is_some() && id == self.skills_list_req {
            self.skills_list_req = None;
            listed(msg, step);
            return true;
        }
        if id.is_none() || id != self.skills_req {
            return false;
        }
        self.skills_req = None;
        if let Some(err) = msg.get("error") {
            tracing::warn!(error = %err, "codex takes no skills/extraRoots/set: the agent goes without its project's and NovaOS's skills");
            step.events.push(Event::Error(format!("Codex отказался подключить дополнительные навыки: {err}. Обновите CLI или проверьте корни навыков.")));
        }
        // Report the real CLI catalog to the existing skills/commands UI.
        // This request does not gate the thread or the user's work.
        let (id, list) = self.request("skills/list", json!({ "cwds": [self.cwd], "forceReload": true }));
        self.skills_list_req = Some(id);
        step.replies.push(list);
        let line = self.thread_start();
        step.replies.push(line);
        true
    }
}

/// Only enabled skills actually returned by Codex are advertised. Source
/// paths disambiguate its same-name skills; scan errors reach the journal.
fn listed(msg: &Value, step: &mut Step) {
    if let Some(err) = msg.get("error") {
        step.events.push(Event::Error(format!("Не удалось получить список навыков Codex: {err}. Проверьте версию CLI.")));
        return;
    }
    let mut commands = Vec::new();
    for folder in msg["result"]["data"].as_array().into_iter().flatten() {
        for error in folder["errors"].as_array().into_iter().flatten() {
            step.events.push(Event::Error(format!("Codex не загрузил навык: {error}. Проверьте его SKILL.md.")));
        }
        for skill in folder["skills"].as_array().into_iter().flatten() {
            if skill["enabled"].as_bool() == Some(false) { continue; }
            let Some(name) = skill["name"].as_str() else { continue };
            let path = skill["path"].as_str().unwrap_or_default();
            commands.push(CliCommand {
                name: name.into(),
                about: format!("{} ({path})", skill["description"].as_str().unwrap_or_default()),
                hint: String::new(), builtin: false, aliases: Vec::new(), terminal: false,
            });
        }
    }
    step.events.push(Event::Commands { commands });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, Event, Protocol};

    fn method(line: &str) -> String {
        serde_json::from_str::<Value>(line).unwrap()["method"].as_str().unwrap().to_string()
    }

    fn with_skills() -> Config {
        let mut config = Config::new(crate::providers::codex::ID, "/p/main");
        config.skills = Skills { folders: vec!["/p/main".into()], packs: vec!["/d/novaos".into()], roots: vec!["/home/u/.claude/skills".into(), "rel".into()] };
        config
    }

    #[test]
    fn catalog_reports_only_real_enabled_skills_and_scan_errors() {
        let mut p = CodexProtocol::new(&with_skills());
        p.hello();
        p.read(r#"{"id":1,"result":{}}"#);
        let step = p.read(r#"{"id":2,"result":{}}"#);
        let request: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!(request["method"], "skills/list");
        let response = json!({ "id": request["id"], "result": { "data": [{
            "skills": [
                { "name": "live", "description": "usable", "path": "/r/live/SKILL.md", "enabled": true },
                { "name": "off", "enabled": false }
            ], "errors": [{ "path": "/r/bad/SKILL.md", "message": "invalid frontmatter" }]
        }] }});
        let step = p.read(&response.to_string());
        assert!(step.replies.is_empty(), "catalog is independent of opening the thread");
        assert!(step.events.iter().any(|e| matches!(e, Event::Error(s) if s.contains("invalid frontmatter"))));
        let commands = step.events.iter().find_map(|e| match e { Event::Commands { commands } => Some(commands), _ => None }).unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].name, "live");
        assert!(commands[0].about.contains("/r/live/SKILL.md"));
    }

    #[test]
    fn every_root_once_and_absolute() {
        let mut skills = with_skills().skills;
        skills.roots.push("/p/main/.claude/skills".into());
        let roots = roots(&skills);
        let want = ["/p/main/.claude/skills", "/p/main/.agents/skills", "/d/novaos/skills", "/home/u/.claude/skills"];
        assert_eq!(roots, want);
    }

    #[test]
    fn the_skills_are_set_before_the_thread_starts() {
        let mut p = CodexProtocol::new(&with_skills());
        p.hello();
        assert!(p.say("hi").is_empty());
        let step = p.read(r#"{"id":1,"result":{}}"#);
        assert_eq!(step.replies.iter().map(|l| method(l)).collect::<Vec<_>>(), ["initialized", "skills/extraRoots/set"], "no thread before its skills");
        let set: Value = serde_json::from_str(&step.replies[1]).unwrap();
        assert_eq!(set["params"]["extraRoots"][2], "/d/novaos/skills");
        let step = p.read(&json!({ "id": set["id"], "result": {} }).to_string());
        assert_eq!(step.replies.iter().map(|l| method(l)).collect::<Vec<_>>(), ["skills/list", "thread/start"]);
        assert!(step.events.is_empty());
        let step = p.read(r#"{"id":4,"result":{"thread":{"id":"th1"},"model":"m","cwd":"/p/main"}}"#);
        assert_eq!(step.replies.iter().map(|l| method(l)).collect::<Vec<_>>(), ["turn/start"], "the waiting message goes");
    }

    #[test]
    fn a_codex_without_the_request_goes_on_without_them() {
        let mut p = CodexProtocol::new(&with_skills());
        p.hello();
        p.read(r#"{"id":1,"result":{}}"#);
        let step = p.read(r#"{"id":2,"error":{"code":-32601,"message":"method not found"}}"#);
        assert_eq!(step.replies.iter().map(|l| method(l)).collect::<Vec<_>>(), ["skills/list", "thread/start"]);
        assert!(step.events.iter().any(|e| matches!(e, Event::Error(s) if s.contains("method not found"))), "{:?}", step.events);
        assert!(!step.events.iter().any(|e| matches!(e, Event::TurnFinished { .. })));
    }

    #[test]
    fn no_skills_no_request() {
        let mut p = CodexProtocol::new(&Config::new(crate::providers::codex::ID, "/p"));
        p.hello();
        let step = p.read(r#"{"id":1,"result":{}}"#);
        assert_eq!(step.replies.iter().map(|l| method(l)).collect::<Vec<_>>(), ["initialized", "thread/start"]);
    }
}

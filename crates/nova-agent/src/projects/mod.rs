// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Projects of the Помощник, as Projects of Claude: a folder (or several),
//! the user's instructions and the agents of its roles — the dispatcher the
//! user talks to, the tasks it starts and their subtasks (subagents), and
//! «Охрана», the reviewer of the tasks' changes — each an agent CLI with
//! its model, effort and LLM profile. A role left unset
//! runs what Settings → «Модели» chose for the whole system
//! ([`crate::roles::RoleModels`]). The service keeps them ([`store`]) and
//! starts the agents; the window shows and edits them through the
//! service's protocol ([`crate::wire`]). `docs/BRAIN-UI.md`, «Проекты и роли».

pub mod agents;
pub mod knowledge;
pub mod member;
pub mod store;

pub use store::{Catalog, FileStore, MemoryStore, ProjectStore, StoreError};

use crate::words::labels as w;
use crate::{providers, Provider};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One project. Fields of a newer build (or written by hand) are kept as
/// they are through a read and a write ([`Project::extra`]).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    /// Given by the service when the project is made; never changes.
    pub id: String,
    /// Revision of all project fields; stale full forms cannot undo narrow edits.
    #[serde(skip_serializing_if = "is_zero_revision")]
    pub revision: u64,
    pub name: String,
    /// Absolute folders, the main one first: the dispatcher and its tasks
    /// work there unless told another.
    pub folders: Vec<String>,
    /// What the user tells every agent of the project.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    /// Its knowledge base: files and folders of its rules, architecture
    /// and lessons, absolute or in its main folder. Empty: what
    /// [`knowledge::scan`] finds there by the usual names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub knowledge: Vec<String>,
    /// None preserves legacy empty=auto; false means manual, including an empty list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub knowledge_auto: Option<bool>,
    pub roles: Roles,
    /// What the service does in a session's worktree when the session is
    /// archived ([`Archive`]).
    #[serde(skip_serializing_if = "Archive::is_empty")]
    pub archive: Archive,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What the service does with the worktree of a project's session that
/// goes to the archive (closed), besides what it always does — remove one
/// that holds no work (`docs/brain-ui/sessions.md`, «Уборка при архиве»).
/// Kept in the user's own `projects.json`, never in the repository: an
/// agent that writes the repository cannot plant a command run outside
/// its cage. The defaults tidy up without being asked: a worktree whose
/// work is pushed goes, its branch with it when the work is safe on the
/// remote, and the build of one that stays goes too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Archive {
    /// A shell command run in the worktree before it is tidied
    /// (`cargo clean`); empty: none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Remove the worktree also when it holds commits, if every one of
    /// them is pushed (on a remote-tracking branch) and nothing else is
    /// changed in it.
    #[serde(skip_serializing_if = "is_true")]
    pub remove_pushed: bool,
    /// With such a worktree its branch goes too, when its work is safe
    /// elsewhere (the remote has the branch, or the repository's own line
    /// has the commits): a closed chat reopened makes it again from there.
    #[serde(skip_serializing_if = "is_true")]
    pub delete_branch: bool,
    /// A worktree that stays (it holds work) loses its `target/`: the
    /// build is made again, the work is not.
    #[serde(skip_serializing_if = "is_true")]
    pub clean_build: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn is_zero_revision(revision: &u64) -> bool { *revision == 0 }

fn is_true(b: &bool) -> bool {
    *b
}

impl Default for Archive {
    fn default() -> Self {
        Archive { command: String::new(), remove_pushed: true, delete_branch: true, clean_build: true, extra: Map::new() }
    }
}

impl Archive {
    /// The command, trimmed; `None` when there is none.
    pub fn command(&self) -> Option<&str> {
        Some(self.command.trim()).filter(|c| !c.is_empty())
    }

    fn is_empty(&self) -> bool {
        self == &Archive::default()
    }
}

/// The agents of a project's roles; `None`: the system's choice.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Roles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispatcher: Option<AgentChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tasks: Option<AgentChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtasks: Option<AgentChoice>,
    /// «Охрана»'s reviewer: an agent that reads each turn's changes for
    /// security holes. `None`: no reviewer, the fast rules only (it spends
    /// the subscription, so it is the user's to turn on).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<AgentChoice>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The agent of one role: its CLI and, when chosen, its model, effort, LLM
/// profile ([`crate::profiles`]) and subscription ([`crate::accounts`]);
/// `None` or empty: Settings' choice for that role and CLI, else the CLI's
/// own (on its main subscription).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentChoice {
    pub provider: Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// A subscription of the CLI's own; `None`: its main one. Not with a
    /// profile, which is a server and no subscription.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u32>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl AgentChoice {
    pub fn new(provider: Provider) -> Self {
        Self { provider, model: None, effort: None, profile: None, account: None, extra: Map::new() }
    }

    /// Its subscription, when it runs on one of the CLI's own (no profile).
    pub fn account(&self) -> Option<u32> {
        self.account.filter(|_| self.profile().is_none())
    }

    /// Its model, an empty one being none.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref().filter(|m| !m.is_empty())
    }

    pub fn effort(&self) -> Option<&str> {
        self.effort.as_deref().filter(|e| !e.is_empty())
    }

    pub fn profile(&self) -> Option<&str> {
        self.profile.as_deref().filter(|p| !p.trim().is_empty())
    }
}

/// A role of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// The session the user talks to (mostly by voice).
    Dispatcher,
    /// Sessions the dispatcher starts.
    Tasks,
    /// Subagents a task's agent starts inside its own CLI.
    Subtasks,
    /// «Охрана»: reads the changes of each turn for security holes.
    Guard,
}

impl Role {
    pub const ALL: [Role; 4] = [Role::Dispatcher, Role::Tasks, Role::Subtasks, Role::Guard];
}

impl Role {
    /// The project role of a session: the dispatcher's, or the tasks' for
    /// a session a dispatcher started (`parent`); a chat the user started
    /// in a project has none and runs Settings' choice. The service starts
    /// agents by it and the window says it, so they never disagree.
    pub fn of_session(role: crate::wire::Role, parent: Option<u64>) -> Option<Role> {
        match (role, parent) {
            (crate::wire::Role::Dispatcher, _) => Some(Role::Dispatcher),
            (_, Some(_)) => Some(Role::Tasks),
            _ => None,
        }
    }

    /// Its name as the window says it.
    pub fn name(self) -> &'static str {
        match self {
            Role::Dispatcher => w::dispatcher(),
            Role::Tasks => w::tasks(),
            Role::Subtasks => w::subtasks(),
            Role::Guard => w::guard(),
        }
    }
}

impl Roles {
    /// The choice of `role` for an agent on `provider`: a role counts on
    /// its own CLI only.
    pub fn on(&self, role: Role, provider: Provider) -> Option<&AgentChoice> {
        self.of(role).filter(|c| c.provider == provider)
    }

    pub fn of(&self, role: Role) -> Option<&AgentChoice> {
        match role {
            Role::Dispatcher => self.dispatcher.as_ref(),
            Role::Tasks => self.tasks.as_ref(),
            Role::Subtasks => self.subtasks.as_ref(),
            Role::Guard => self.guard.as_ref(),
        }
    }

    pub fn of_mut(&mut self, role: Role) -> &mut Option<AgentChoice> {
        match role {
            Role::Dispatcher => &mut self.dispatcher,
            Role::Tasks => &mut self.tasks,
            Role::Subtasks => &mut self.subtasks,
            Role::Guard => &mut self.guard,
        }
    }
}

impl Project {
    /// Its main folder.
    pub fn folder(&self) -> Option<&str> {
        self.folders.first().map(String::as_str)
    }

    /// Whether `path` lies in one of its folders.
    pub fn contains(&self, path: &str) -> bool {
        self.folders.iter().any(|f| member::holds(f, path))
    }

    /// Made ready to keep: the name and folders trimmed, an empty model,
    /// effort or profile is none. Errors say what to fix: no name, no
    /// folder, a folder that is not absolute, a role's CLI no adapter has.
    pub fn checked(mut self) -> Result<Project, String> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err("a project needs a name".into());
        }
        let mut folders: Vec<String> = Vec::new();
        for f in self.folders.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
            let f = if f == "/" { f.to_string() } else { f.trim_end_matches('/').to_string() };
            if !folders.contains(&f) {
                folders.push(f);
            }
        }
        self.folders = folders;
        let mut knowledge: Vec<String> = Vec::new();
        for k in self.knowledge.iter().map(|k| k.trim()).filter(|k| !k.is_empty()) {
            if !knowledge.iter().any(|kept| kept == k) {
                knowledge.push(k.to_string());
            }
        }
        self.knowledge = knowledge;
        self.archive.command = self.archive.command.trim().to_string();
        if self.archive.command.contains('\n') {
            return Err("the command on archive is one line".into());
        }
        if self.folders.is_empty() {
            return Err("a project needs a folder".into());
        }
        if let Some(f) = self.folders.iter().find(|f| !f.starts_with('/')) {
            return Err(format!("{f}: a project's folder is an absolute path"));
        }
        for role in Role::ALL {
            if let Some(choice) = self.roles.of_mut(role) {
                if choice.provider.adapter().is_none() {
                    return Err(format!("no agent CLI «{}»: one of {}", choice.provider, providers::ids()));
                }
                if role == Role::Guard && !choice.provider.adapter().is_some_and(|a| a.supports_review()) {
                    return Err(format!("{} cannot review project changes", choice.provider.label()));
                }
                if role == Role::Subtasks && choice.profile.as_deref().is_some_and(|name| !name.trim().is_empty()) {
                    return Err("subtasks inherit their task’s model server".into());
                }
                for field in [&mut choice.model, &mut choice.effort, &mut choice.profile] {
                    *field = field.take().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                }
            }
        }
        Ok(self)
    }

    /// Its knowledge base as absolute paths: the user's list, else what
    /// is found in its main folder. Reads the disk when there is no list:
    /// as an agent starts, not on an agent's event.
    pub fn knowledge_base(&self) -> Vec<String> {
        let Some(main) = self.folder() else { return Vec::new() };
        let main = std::path::Path::new(main);
        if self.knowledge_auto.unwrap_or(self.knowledge.is_empty()) {
            return knowledge::scan(main);
        }
        self.knowledge.iter().map(|k| knowledge::absolute(main, k)).collect()
    }

    /// What every agent of the project is told besides NovaOS's own
    /// instructions: the project, its folders, its role in it, and the
    /// user's instructions.
    pub fn context(&self, role: Role) -> String {
        self.told(match role {
            Role::Dispatcher => " You are its dispatcher: the tasks you start belong to this project and work in its main folder unless the user names another.",
            Role::Tasks => " You are one of its tasks, started by the project's dispatcher.",
            Role::Subtasks => " You are a subtask of one of its tasks.",
            Role::Guard => " You review its tasks' changes for security holes.",
        })
    }

    /// What a chat the user started inside the project is told: the
    /// project and its instructions, as its tasks are.
    pub fn chat_context(&self) -> String {
        self.told(" The user started this chat in it.")
    }

    fn told(&self, part: &str) -> String {
        let mut text = format!("You work in the NovaOS project «{}». Its folders: {}.", self.name, self.folders.join(", "));
        text.push_str(part);
        if !self.instructions.trim().is_empty() {
            text.push_str("\n\nThe project's instructions from the user:\n");
            text.push_str(self.instructions.trim());
        }
        text
    }
}

/// An id for a new project, made at `now_ms` (Unix ms), none of `taken`.
pub fn new_id(now_ms: i64, taken: &[&str]) -> String {
    let mut n = now_ms.max(0) as u64;
    loop {
        let id = format!("p{}", base36(n));
        if !taken.contains(&id.as_str()) {
            return id;
        }
        n += 1;
    }
}

fn base36(mut n: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        Project { id: "p1".into(), name: " NovaOS ".into(), folders: vec!["/home/u/projects/NovaOS/".into(), " ".into()], ..Project::default() }
    }

    #[test]
    fn a_project_is_checked_before_it_is_kept() {
        let p = project().checked().unwrap();
        assert_eq!((p.name.as_str(), p.folders.as_slice()), ("NovaOS", ["/home/u/projects/NovaOS".to_string()].as_slice()));
        assert!(Project { name: " ".into(), ..project() }.checked().unwrap_err().contains("name"));
        assert!(Project { folders: vec![], ..project() }.checked().unwrap_err().contains("folder"));
        assert!(Project { folders: vec!["projects/x".into()], ..project() }.checked().unwrap_err().contains("absolute"));
        let mut p = project();
        p.roles.tasks = Some(AgentChoice::new(Provider::named("no-such-cli")));
        assert!(p.checked().unwrap_err().contains("no-such-cli"));
        let mut p = project();
        p.roles.tasks = Some(AgentChoice { model: Some(" ".into()), effort: Some(" high ".into()), ..AgentChoice::new(Provider::CODEX) });
        let tasks = p.checked().unwrap().roles.tasks.unwrap();
        assert_eq!((tasks.model, tasks.effort.as_deref()), (None, Some("high")), "an empty model is the system's");
    }

    #[test]
    fn a_path_is_in_a_folder_of_it_not_one_beside() {
        let p = Project { folders: vec!["/home/u/web".into(), "/srv/api".into()], ..Project::default() };
        assert!(p.contains("/home/u/web") && p.contains("/home/u/web/src/") && p.contains("/srv/api/x"));
        assert!(!p.contains("/home/u/website") && !p.contains("/home/u") && !p.contains("/"));
        assert_eq!(p.folder(), Some("/home/u/web"));
        let root = Project { folders: vec!["/".into()], ..Project::default() };
        assert!(root.contains("/etc/nova") && root.contains("/") && !root.contains("relative"), "a project of the whole machine");
    }

    #[test]
    fn written_without_empty_roles_and_older_files_read() {
        let mut p = project().checked().unwrap();
        p.roles.dispatcher = Some(AgentChoice { model: Some("opus".into()), ..AgentChoice::new(Provider::CLAUDE) });
        let line = serde_json::to_string(&p).unwrap();
        assert_eq!(line, r#"{"id":"p1","name":"NovaOS","folders":["/home/u/projects/NovaOS"],"roles":{"dispatcher":{"provider":"claude","model":"opus"}}}"#);
        assert_eq!(serde_json::from_str::<Project>(&line).unwrap(), p);
        let bare: Project = serde_json::from_str(r#"{"id":"p2","name":"x"}"#).unwrap();
        assert_eq!((bare.folders.len(), bare.roles), (0, Roles::default()), "missing fields are defaults");
    }

    #[test]
    fn fields_of_a_newer_build_survive_a_round_trip() {
        let line = r#"{"id":"p3","name":"x","folders":["/x"],"color":"teal","roles":{"reviewer":{"provider":"codex"},"tasks":{"provider":"codex","sandbox":"none"},"guard":{"provider":"claude","model":"haiku"}}}"#;
        let p: Project = serde_json::from_str(line).unwrap();
        assert_eq!(p.extra.get("color"), Some(&Value::from("teal")));
        assert_eq!(p.roles.guard.as_ref().and_then(|g| g.model()), Some("haiku"), "«Охрана» is a role of its own");
        let again: Value = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(again, serde_json::from_str::<Value>(line).unwrap(), "nothing lost");
    }

    #[test]
    fn the_archive_choice_is_written_only_when_made_and_kept_one_line() {
        let mut p = project().checked().unwrap();
        assert!(!serde_json::to_string(&p).unwrap().contains("archive"), "none: not written");
        p.archive = Archive { command: "  cargo clean ".into(), remove_pushed: false, ..Archive::default() };
        let p = p.checked().unwrap();
        assert_eq!(p.archive.command(), Some("cargo clean"));
        let v: Value = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(v["archive"], serde_json::json!({ "command": "cargo clean", "remove_pushed": false }), "the defaults are not written");
        assert!(Project { archive: Archive { command: "a\nb".into(), ..Archive::default() }, ..project() }.checked().unwrap_err().contains("one line"));
        assert_eq!(Archive { command: " ".into(), ..Archive::default() }.command(), None);
    }

    #[test]
    fn the_archive_tidies_by_default_and_an_old_file_gets_that_too() {
        let a: Archive = serde_json::from_str(r#"{"command":"cargo clean"}"#).unwrap();
        assert_eq!((a.remove_pushed, a.delete_branch, a.clean_build), (true, true, true), "fields an older file lacks");
        let off: Archive = serde_json::from_str(r#"{"remove_pushed":false,"clean_build":false}"#).unwrap();
        assert_eq!((off.remove_pushed, off.delete_branch, off.clean_build), (false, true, false), "a choice made stays");
    }

    #[test]
    fn each_agent_hears_the_project_and_its_role() {
        let p = Project { instructions: "Пиши тесты.".into(), ..project().checked().unwrap() };
        assert!(p.chat_context().contains("started this chat"));
        let d = p.context(Role::Dispatcher);
        assert!(d.contains("«NovaOS»") && d.contains("/home/u/projects/NovaOS") && d.contains("dispatcher") && d.ends_with("Пиши тесты."), "{d}");
        assert!(!Project { instructions: " ".into(), ..p.clone() }.context(Role::Tasks).contains("instructions"));
    }

    #[test]
    fn the_users_knowledge_base_wins_and_is_kept_only_when_made() {
        let mut p = project().checked().unwrap();
        assert!(!serde_json::to_string(&p).unwrap().contains("knowledge"), "none chosen: not written");
        p.knowledge = vec![" docs/ ".into(), "".into(), "/srv/kb".into(), "docs/".into()];
        let p = p.checked().unwrap();
        assert_eq!(p.knowledge, ["docs/", "/srv/kb"]);
        assert_eq!(p.knowledge_base(), ["/home/u/projects/NovaOS/docs/", "/srv/kb"], "relative: in the main folder");
        let back: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back.knowledge, p.knowledge);
        assert!(Project::default().knowledge_base().is_empty(), "no folder, nothing to find");
    }

    #[test]
    fn ids_are_new_and_short() {
        assert_eq!(new_id(0, &[]), "p0");
        assert_eq!(new_id(36, &["p10"]), "p11");
        assert!(new_id(1_793_000_000_000, &[]).len() <= 10);
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the sidebar groups the chats: a [`Grouping`] names the group of each
//! chat and ranks the groups. [`ByProject`] is Claude Code's: one group per
//! project folder, the chats about the machine itself under «Система», a
//! host's projects apart («NovaOS · build-node»);
//! [`ByDay`] is the Помощник's first one: «Сейчас», «Сегодня», «Вчера»…
//! Another way to group is another implementation beside them.

use super::Clock;
use nova_agent::wire::{SessionInfo, State};

/// A group's head as the sidebar shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    /// A quiet word after the title: the project's folder; may be empty.
    pub detail: String,
    /// The user's project it is (`nova_agent::projects`); `None`: a folder,
    /// a day, «Система».
    pub project: Option<String>,
    /// Its chats run on another computer ([`crate::remote`]).
    pub remote: bool,
}

impl Group {
    fn new(title: &str, detail: impl Into<String>) -> Self {
        Self { title: title.to_string(), detail: detail.into(), project: None, remote: false }
    }

    /// What the group is, for its fold, its place in the user's order, its
    /// archive and a press on its head: never its title, which two groups
    /// may share (`/srv/www` and `/var/www`, a project and a folder of one
    /// name, a folder named as «Система» is in English) and a project's
    /// rename changes (#1133). A project's id; «Система»; another group's
    /// folder as its head says it; a day's name.
    pub fn key(&self) -> String {
        match &self.project {
            Some(id) => Self::project_key(id),
            None if self.is_system() => "system".to_string(),
            None if self.detail.is_empty() => self.title.clone(),
            None => format!("folder:{}", self.detail),
        }
    }

    /// The key of project `id`'s group.
    pub fn project_key(id: &str) -> String {
        format!("project:{id}")
    }

    /// The chats about the machine itself, «Система» ([`ByProject`]):
    /// told by what it holds, not by its title alone.
    pub fn is_system(&self) -> bool {
        self.project.is_none() && !self.remote && self.title == system() && self.detail == crate::words::tasks::this_computer()
    }

    /// The group as an action names it: its [`Self::key`], and its title
    /// for the words a screen reader says.
    pub fn id(&self) -> GroupId {
        GroupId { key: self.key(), title: self.title.clone() }
    }
}

/// A group in an action of the window: [`Group::key`] says which, the
/// title only names it (equal and hashed by the key alone).
#[derive(Debug, Clone)]
pub struct GroupId {
    pub key: String,
    pub title: String,
}

impl PartialEq for GroupId {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for GroupId {}

impl std::hash::Hash for GroupId {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.key.hash(h);
    }
}

/// A way to group the chats (not the dispatcher and its tasks).
pub trait Grouping: Send + Sync {
    /// The group of chat `s` as of `clock`.
    fn group(&self, s: &SessionInfo, clock: &Clock) -> Group;
    /// Where the group stands: the lower first, groups of one rank in the
    /// order of their latest chat.
    fn rank(&self, group: &Group) -> usize {
        let _ = group;
        0
    }
    /// Groups shown even with no chat in them (a project just made), after
    /// those with chats of their rank.
    fn heads(&self) -> Vec<Group> {
        Vec::new()
    }
    /// The home folder a head's `~` stands for, when the grouping writes one.
    fn home(&self) -> Option<&str> {
        None
    }
}

/// One group per project, as Claude Code's sidebar: a chat's project is its
/// folder — the folder under `~/projects` it runs in, else its own name; a
/// chat in the home folder or `/` is about the machine: «Система», last.
pub struct ByProject {
    /// The user's home folder, for `~` and `~/projects`.
    pub home: String,
}

/// The head of the chats about the machine itself.
pub use crate::words::tasks::system;

impl ByProject {
    pub fn of_user() -> Self {
        Self { home: std::env::var("HOME").unwrap_or_default() }
    }

    fn tilde(&self, path: &str) -> String {
        match path.strip_prefix(&self.home) {
            Some(rest) if !self.home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("~{rest}"),
            _ => path.to_string(),
        }
    }
}

impl Grouping for ByProject {
    fn group(&self, s: &SessionInfo, _: &Clock) -> Group {
        // Another computer's project is its own: «NovaOS · build-node».
        if let Some(r) = crate::remote::of(&s.cwd) {
            let name = r.path.trim_end_matches('/').rsplit('/').next().filter(|n| !n.is_empty() && *n != "~");
            let title = name.map_or_else(|| r.host.to_string(), |n| format!("{} · {}", project_name(n), r.host));
            return Group { remote: true, ..Group::new(&title, r.said()) };
        }
        let cwd = s.cwd.trim_end_matches('/');
        if cwd.is_empty() || cwd == self.home.trim_end_matches('/') {
            return Group::new(system(), crate::words::tasks::this_computer());
        }
        let projects = format!("{}/projects/", self.home.trim_end_matches('/'));
        if let Some(rest) = cwd.strip_prefix(&projects) {
            // Claude Desktop's worktrees of a repository are its group: one
            // «NovaOS», not two of one name that fold together.
            let folder = project_name(rest.split('/').next().unwrap_or(rest));
            return Group::new(&folder, format!("~/projects/{folder}"));
        }
        let name = cwd.rsplit('/').next().unwrap_or(cwd);
        Group::new(&project_name(name), self.tilde(cwd))
    }

    fn rank(&self, group: &Group) -> usize {
        usize::from(group.is_system())
    }

    fn home(&self) -> Option<&str> {
        Some(&self.home)
    }
}

/// A project folder's name without the hash Claude Desktop gives the
/// folder of a repository's worktrees: the service's rule
/// ([`nova_agent::projects::member::folder_name`]).
fn project_name(folder: &str) -> String {
    nova_agent::projects::member::folder_name(folder).to_string()
}

/// Groups by day: «Сейчас» (working or waiting for the user), «Сегодня»,
/// «Вчера», «На этой неделе», «Раньше».
pub struct ByDay;


impl Grouping for ByDay {
    fn group(&self, s: &SessionInfo, clock: &Clock) -> Group {
        let days = crate::words::tasks::days();
        let day = if matches!(s.state, State::Working | State::Waiting) || s.waits_for_user() {
            days[0]
        } else {
            match s.updated {
                0 => days[4],
                at => match clock.days_ago(at) {
                    ..=0 => days[1],
                    1 => days[2],
                    2..=6 => days[3],
                    _ => days[4],
                },
            }
        };
        Group::new(day, "")
    }

    fn rank(&self, group: &Group) -> usize {
        crate::words::tasks::days().iter().position(|d| *d == group.title).unwrap_or(5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role;
    use nova_agent::{Autonomy, Provider};

    fn at(cwd: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id: 1, provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn a_chat_belongs_to_its_project_folder_and_the_home_to_the_system() {
        let g = ByProject { home: "/home/dev".into() };
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let group = |cwd| g.group(&at(cwd), &clock);
        assert_eq!(group("/home/dev/projects/NovaOS/crates/nova-brain"), Group::new("NovaOS", "~/projects/NovaOS"));
        assert_eq!(group("/home/dev/projects/NovaOS-382a17e7dbb51f39/wt"), Group::new("NovaOS", "~/projects/NovaOS"), "Claude Desktop's worktrees: the repository's own group");
        assert_eq!(group("/home/dev/projects/api-v2"), Group::new("api-v2", "~/projects/api-v2"), "a dash alone is part of the name");
        assert_eq!(group("/home/dev/"), Group::new(system(), "этот компьютер"));
        assert_eq!(group("/"), Group::new(system(), "этот компьютер"));
        assert_eq!(group("/home/dev/notes"), Group::new("notes", "~/notes"));
        assert_eq!(group("/srv/www"), Group::new("www", "/srv/www"));
        assert_eq!(group("ssh://bs/~/projects/NovaOS"), Group { remote: true, ..Group::new("NovaOS · bs", "bs:~/projects/NovaOS") }, "a host's project is its own");
        assert_eq!(group("ssh://bs/~").title, "bs");
        assert!(g.rank(&group("/")) > g.rank(&group("/srv/www")), "the system last");
        // A folder named as the system's head is a folder (#1133: in English, ~/projects/System).
        let named = group("/home/dev/projects/Система");
        assert_eq!(named.title, system());
        assert!(!named.is_system() && group("/").is_system());
        assert_ne!(named.key(), group("/").key());
        assert_eq!(g.rank(&named), g.rank(&group("/srv/www")), "not last");
        assert_ne!(group("/srv/www").key(), group("/var/www").key(), "one title, two groups");
    }

    #[test]
    fn days_rank_in_their_order() {
        let ranks: Vec<usize> = crate::words::tasks::days().iter().map(|d| ByDay.rank(&Group::new(d, ""))).collect();
        assert_eq!(ranks, [0, 1, 2, 3, 4]);
    }
}

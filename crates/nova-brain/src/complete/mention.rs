// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Chats and projects for `@` in the draft, as Claude Code's: the `@` list
//! offers the user's chats and projects by name beside the folder's files.
//! A taken one goes into the draft as `@чат «…»` or `@проект «…»`, and the
//! message that still holds it is sent with a part after
//! [`nova_agent::said::MENTIONED`] that tells the agent where to read it: a
//! chat's journal in the service's folder (the agent's cage reads it), a
//! project's folders and instructions with its chats. A window shows the
//! user's words alone ([`nova_agent::said::words`]). Nothing is read here:
//! the agent reads what it needs, as it does a mentioned file.

use crate::words::composer::mentions as w;
use crate::SessionInfo;
use nova_agent::projects::Project;
use std::path::{Path, PathBuf};

/// How many chats and projects the `@` list shows at most, before the files.
pub const SHOWN: usize = 5;
/// How long a chat's title goes into the draft: the token must stay one
/// readable phrase in the message.
const TITLE: usize = 40;
/// How many of a project's chats its mention names.
const PROJECT_CHATS: usize = 10;

/// What a mention points at.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// An open chat of the service, by its id.
    Chat(u64),
    /// A project, by its id.
    Project(String),
}

/// A chat or project taken from the list: its token in the draft.
#[derive(Debug, Clone, PartialEq)]
pub struct Mention {
    pub token: String,
    pub target: Target,
}

/// The mentions taken for the draft (and the message last sent): only
/// those whose token is still in the text are told.
#[derive(Default)]
pub struct Mentions(Vec<Mention>);

impl Mentions {
    /// `m` was taken into `draft`: those no longer in it are forgotten.
    pub fn add(&mut self, m: Mention, draft: &str) {
        self.0.retain(|x| x.token != m.token && draft.contains(&x.token));
        self.0.push(m);
    }

    /// The mentions `text` holds.
    fn held<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a Mention> {
        self.0.iter().filter(move |m| text.contains(&m.token))
    }
}

/// The token of chat `title` in the draft.
pub fn chat_token(title: &str) -> String {
    format!("@{} «{}»", w::chat(), short(title))
}

/// The token of project `name` in the draft.
pub fn project_token(name: &str) -> String {
    format!("@{} «{}»", w::project(), short(name))
}

/// `name` on one line, without the token's own quotes, cut to [`TITLE`].
fn short(name: &str) -> String {
    let flat: String = name.split_whitespace().collect::<Vec<_>>().join(" ").replace(['«', '»'], "\"");
    nova_agent::cut(&flat, TITLE)
}

/// A chat's name as the list shows it.
pub fn chat_name(s: &SessionInfo) -> String {
    let title = nova_agent::said::words(&s.title).lines().next().unwrap_or("").trim().to_string();
    if title.is_empty() {
        format!("#{}", s.id)
    } else {
        title
    }
}

/// Whether `name` answers `query` (lower case): a word of it starts with it.
pub fn answers(name: &str, query: &str) -> bool {
    query.is_empty() || name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(query)) || name.to_lowercase().contains(query)
}

/// Where the service keeps chat `id`'s journal.
pub fn journal(agents: &Path, id: u64) -> PathBuf {
    agents.join(format!("{id}.jsonl"))
}

/// The service's folder of journals (`$XDG_STATE_HOME/nova/agents`).
pub fn agents_dir() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("agents")
}

/// The part of the message after its words that tells the agent what the
/// user mentioned in `text`; `None` when it mentions nothing.
pub fn told(text: &str, mentions: &Mentions, sessions: &[SessionInfo], projects: &[Project], agents: &Path) -> Option<String> {
    let mut lines = Vec::new();
    for m in mentions.held(text) {
        match &m.target {
            Target::Chat(id) => {
                let Some(s) = sessions.iter().find(|s| s.id == *id) else { continue };
                lines.push(chat_line(&m.token, s, agents));
            }
            Target::Project(id) => {
                let Some(p) = projects.iter().find(|p| &p.id == id) else { continue };
                lines.push(project_line(&m.token, p, sessions, agents));
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    let head = "The user refers with @ in their message above to these chats and projects of NovaOS. \
                Read what you need of them before you answer; do not repeat this note to the user.";
    let how = "A chat's journal holds one JSON entry per line: the user's messages are `.item.type==\"user\"` (`.item.text`), \
               the agent's words the `.item.event.data.delta` of `.item.event.type==\"text\"`. Its conversation alone: \
               `jq -rj 'if .item.type==\"user\" then \"\\n\\n## User\\n\"+.item.text+\"\\n\\n## Agent\\n\" \
               elif .item.event.type?==\"text\" then .item.event.data.delta+\"\\n\" else empty end' JOURNAL`.";
    Some(format!("\n\n{}\n{head}\n{}\n{how}", nova_agent::said::MENTIONED, lines.join("\n")))
}

fn chat_line(token: &str, s: &SessionInfo, agents: &Path) -> String {
    format!(
        "- {token}: chat #{} «{}» ({}, folder {}), journal {}",
        s.id,
        chat_name(s),
        s.provider.label(),
        s.cwd,
        journal(agents, s.id).display()
    )
}

fn project_line(token: &str, p: &Project, sessions: &[SessionInfo], agents: &Path) -> String {
    let mut line = format!("- {token}: project «{}», folders {}", p.name, p.folders.join(", "));
    if !p.instructions.trim().is_empty() {
        line.push_str(&format!("; its instructions to agents: {}", p.instructions.trim()));
    }
    let mut chats: Vec<&SessionInfo> = sessions.iter().filter(|s| s.project.as_deref() == Some(p.id.as_str())).collect();
    chats.sort_by_key(|s| std::cmp::Reverse(s.updated));
    for s in chats.into_iter().take(PROJECT_CHATS) {
        line.push_str(&format!("\n  - its chat #{} «{}», journal {}", s.id, chat_name(s), journal(agents, s.id).display()));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: u64, title: &str, project: Option<&str>) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_value(serde_json::json!({
            "id": id, "provider": "claude", "cwd": "/home/u/p", "title": title, "state": "idle"
        }))
        .unwrap();
        s.project = project.map(String::from);
        s.updated = id as i64;
        s
    }

    fn project() -> Project {
        serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "NovaOS", "folders": ["/home/u/NovaOS"], "instructions": "по-русски", "roles": {}
        }))
        .unwrap()
    }

    #[test]
    fn a_token_is_one_line_with_the_name() {
        assert_eq!(chat_token("Почини\n  «сборку»"), "@чат «Почини \"сборку\"»");
        assert_eq!(project_token("NovaOS"), "@проект «NovaOS»");
        assert!(chat_token(&"ж".repeat(100)).chars().count() < 60, "a long title is cut");
    }

    #[test]
    fn names_answer_by_a_word_or_inside() {
        assert!(answers("Почини сборку", "сбор"));
        assert!(answers("NovaOS", "nova"));
        assert!(answers("NovaOS", "os"));
        assert!(answers("что угодно", ""));
        assert!(!answers("NovaOS", "zz"));
    }

    #[test]
    fn only_mentions_still_in_the_text_are_told() {
        let sessions = [session(7, "Почини сборку", Some("p1")), session(9, "Другое", None)];
        let projects = [project()];
        let mut m = Mentions::default();
        let (chat, proj) = (chat_token("Почини сборку"), project_token("NovaOS"));
        m.add(Mention { token: chat.clone(), target: Target::Chat(7) }, "");
        m.add(Mention { token: proj.clone(), target: Target::Project("p1".into()) }, &chat);
        let agents = Path::new("/s/agents");
        assert_eq!(told("просто текст", &m, &sessions, &projects, agents), None);
        let t = told(&format!("глянь {chat} и {proj}"), &m, &sessions, &projects, agents).unwrap();
        assert!(t.starts_with("\n\n[Упомянуто в NovaOS]\n"), "{t}");
        assert!(t.contains("chat #7 «Почини сборку»") && t.contains("journal /s/agents/7.jsonl"), "{t}");
        assert!(t.contains("project «NovaOS», folders /home/u/NovaOS; its instructions to agents: по-русски"), "{t}");
        assert!(t.contains("its chat #7") && !t.contains("#9"), "the project's own chats: {t}");
        let sent = format!("глянь {chat}{t}");
        assert_eq!(nova_agent::said::words(&sent), format!("глянь {chat}"), "the bubble shows the words alone");
        m.add(Mention { token: "@чат «x»".into(), target: Target::Chat(9) }, "без упоминаний");
        assert_eq!(m.0.len(), 1, "those gone from the draft are forgotten");
    }
}

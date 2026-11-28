// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the draft offers while it is typed: `/` at its start lists the
//! chat's commands («/new», «/модель»…), `@` before a word lists the
//! user's chats and projects ([`mention`]) and the files of the chat's
//! folder (`files`). The list follows the word under the
//! caret; ↑ ↓ move in it, Tab and ⏎ take the item, Esc hides it until the
//! draft changes. A command is done by the window ([`Cmd`]); a file goes
//! into the draft as `@path`, a chat or project as its token.

pub mod files;
pub mod mention;
pub mod offered;
pub mod skills;

use crate::words::composer::commands as c;
use crate::BrainApp;
use files::FileIndex;
use mention::{Mention, Mentions, Target};
use offered::Group;
use skills::SkillIndex;
use std::ops::Range;

/// How many items the list shows at most.
pub const SHOWN: usize = 8;

/// A command of the draft's `/` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cmd {
    New,
    Model,
    Ask,
    Auto,
    Folder,
    Attach,
    Stop,
    Retry,
    Talk,
    Profiles,
    /// «Настроить» on its tab: Claude Code's `/mcp`, `/plugin`, `/skills`,
    /// which its chats here cannot show.
    Mcp,
    Plugins,
    Skills,
}

impl Cmd {
    pub const ALL: [Cmd; 13] = [
        Cmd::New,
        Cmd::Model,
        Cmd::Ask,
        Cmd::Auto,
        Cmd::Folder,
        Cmd::Attach,
        Cmd::Stop,
        Cmd::Retry,
        Cmd::Talk,
        Cmd::Profiles,
        Cmd::Mcp,
        Cmd::Plugins,
        Cmd::Skills,
    ];

    /// Its name after `/`, and the word of the user's language that finds it too.
    pub fn names(self) -> (&'static str, &'static str) {
        let (en, word) = match self {
            Cmd::New => ("new", c::NEW),
            Cmd::Model => ("model", c::MODEL),
            Cmd::Ask => ("ask", c::ASK),
            Cmd::Auto => ("auto", c::AUTO),
            Cmd::Folder => ("folder", c::FOLDER),
            Cmd::Attach => ("attach", c::ATTACH),
            Cmd::Stop => ("stop", c::STOP),
            Cmd::Retry => ("retry", c::RETRY),
            Cmd::Talk => ("talk", c::TALK),
            Cmd::Profiles => ("profiles", c::PROFILES),
            Cmd::Mcp => ("mcp", c::MCP),
            Cmd::Plugins => ("plugins", c::PLUGINS),
            Cmd::Skills => ("skills", c::SKILLS),
        };
        (en, word.get())
    }

    /// What it does, as the list says.
    pub fn about(self) -> &'static str {
        match self {
            Cmd::New => c::new(),
            Cmd::Model => c::model(),
            Cmd::Ask => c::ask(),
            Cmd::Auto => c::auto(),
            Cmd::Folder => c::folder(),
            Cmd::Attach => c::attach(),
            Cmd::Stop => c::stop(),
            Cmd::Retry => c::retry(),
            Cmd::Talk => c::talk(),
            Cmd::Profiles => c::profiles(),
            Cmd::Mcp => c::mcp(),
            Cmd::Plugins => c::plugins(),
            Cmd::Skills => c::skills(),
        }
    }
}

/// A key of the list: ↑, ↓, Tab or ⏎ (take), Esc (hide).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKey {
    Up,
    Down,
    Take,
    Hide,
}

/// What an item of the list does when taken.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Cmd(Cmd),
    /// A path from the chat's folder; a folder ends in `/`.
    File(String),
    /// A skill or command of the CLI: it goes into the draft as `/name `.
    Skill(String),
    /// A chat (its id) or a project (its id) and its token in the draft.
    Mention(Target, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub label: String,
    pub detail: String,
    pub pick: Pick,
    /// Where a skill comes from («проект», «мои», a plugin), at the row's right.
    pub tag: String,
    /// Its group in the `/` list (none in the `@` list).
    pub group: Option<Group>,
}

/// The list as it is shown now.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    pub items: Vec<Item>,
    pub selected: usize,
    /// The folder is still being walked.
    pub loading: bool,
    /// The `/` list (else the `@` one).
    pub commands: bool,
}

/// The word under the caret that asks for a list: its kind (commands or
/// not), its bytes in the draft and the query after `/` or `@`.
fn word(text: &str, caret: usize) -> Option<(bool, Range<usize>, &str)> {
    let before = &text[..caret];
    let start = before.rfind(char::is_whitespace).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let end = caret + text[caret..].find(char::is_whitespace).unwrap_or(text.len() - caret);
    let typed = &text[start..caret];
    match (typed.strip_prefix('/'), typed.strip_prefix('@')) {
        (Some(query), _) if start == 0 => Some((true, 0..end, query)),
        (_, Some(query)) => Some((false, start..end, query)),
        _ => None,
    }
}

/// The list's state between frames.
#[derive(Default)]
pub struct Completer {
    selected: usize,
    /// The query the selection was made in: another starts at the top.
    query: String,
    /// Esc hid the list at this revision of the draft.
    hidden: Option<u64>,
    pub files: FileIndex,
    pub skills: SkillIndex,
    /// The chats and projects taken into the draft.
    pub mentions: Mentions,
}

impl BrainApp {
    /// The list for the draft as it is, if it asks for one. A first `@`
    /// in a folder starts walking it.
    pub fn popup(&mut self) -> Option<Popup> {
        if self.composer.complete.hidden == Some(self.composer.draft.revision()) {
            return None;
        }
        let (commands, _, query) = word(self.composer.draft.text(), self.composer.draft.caret())?;
        let query = query.to_lowercase();
        let items: Vec<Item> = if commands {
            let skills = self.skill_items(&query);
            Cmd::ALL
                .into_iter()
                .filter(|c| self.offers(*c))
                .filter(|c| {
                    let (en, ru) = c.names();
                    en.starts_with(&query) || ru.starts_with(&query) || (query.chars().count() > 2 && c.about().to_lowercase().contains(&query))
                })
                .map(|c| {
                    let label = format!("/{}", c.names().0);
                    Item { label, detail: c.about().into(), pick: Pick::Cmd(c), tag: String::new(), group: Some(Group::Window) }
                })
                .chain(skills)
                .collect()
        } else {
            let mentions = self.mention_items(&query);
            let folder = self.folder().to_string();
            self.composer.complete.files.want(&folder, &self.wake);
            let files = files::matches(self.composer.complete.files.list(), &query, SHOWN);
            mentions
                .into_iter()
                .chain(files.into_iter()
                .map(|p| {
                    let (dir, name) = p.trim_end_matches('/').rsplit_once('/').unwrap_or(("", p.trim_end_matches('/')));
                    let name = if p.ends_with('/') { format!("{name}/") } else { name.to_string() };
                    Item { label: name, detail: dir.to_string(), pick: Pick::File(p.to_string()), tag: String::new(), group: None }
                }))
                .collect()
        };
        let loading = !commands && self.composer.complete.files.loading();
        if items.is_empty() && !loading {
            return None;
        }
        if self.composer.complete.query != query {
            self.composer.complete.query = query;
            self.composer.complete.selected = 0;
        }
        let selected = self.composer.complete.selected.min(items.len().saturating_sub(1));
        Some(Popup { items, selected, loading, commands })
    }

    /// The CLI's skills and commands for `/query`, after the window's own,
    /// each group in turn ([`offered::matching`]): what the chat's CLI said
    /// it offers, else the skill files. Only Claude Code's chats: another
    /// CLI reads no `.claude` folder.
    fn skill_items(&mut self, query: &str) -> Vec<Item> {
        if !self.claude_chat() {
            return Vec::new();
        }
        let folder = self.folder().to_string();
        self.composer.complete.skills.want(&folder, &self.wake);
        let told = told_commands(self.current, &self.transcript);
        let offers = self.composer.complete.skills.offers(&folder, told);
        offered::matching(&offers, query)
            .into_iter()
            .filter(|o| !Cmd::ALL.iter().any(|c| c.names().0 == o.name))
            .map(|o| {
                let detail = if o.hint.is_empty() || o.about.is_empty() { o.about.clone() } else { format!("{} · {}", o.about, o.hint) };
                Item { label: format!("/{}", o.name), detail, pick: Pick::Skill(o.name.clone()), tag: o.tag.clone(), group: Some(o.group) }
            })
            .collect()
    }

    /// Whether the shown chat (or the new one) runs Claude Code.
    fn claude_chat(&self) -> bool {
        self.current_info().map_or(self.chat().provider, |s| s.provider) == crate::Provider::CLAUDE
    }

    /// The projects, then the open chats (the latest first, not the shown
    /// one) whose name answers `@query`, [`mention::SHOWN`] at most.
    fn mention_items(&mut self, query: &str) -> Vec<Item> {
        use crate::words::composer::mentions as w;
        self.want_projects();
        let projects = self.projects.list.iter().filter(|p| mention::answers(&p.name, query)).map(|p| Item {
            label: p.name.clone(),
            detail: p.folders.first().map(|f| nova_paths::xdg::tilde(std::path::Path::new(f))).unwrap_or_default(),
            pick: Pick::Mention(Target::Project(p.id.clone()), mention::project_token(&p.name)),
            tag: w::project().into(),
            group: None,
        });
        let mut chats: Vec<_> = self.sessions.iter().filter(|s| Some(s.id) != self.current).collect();
        chats.sort_by_key(|s| std::cmp::Reverse(s.updated));
        let chats = chats.into_iter().filter_map(|s| {
            let name = mention::chat_name(s);
            mention::answers(&name, query).then(|| Item {
                detail: nova_paths::xdg::tilde(std::path::Path::new(&s.cwd)),
                pick: Pick::Mention(Target::Chat(s.id), mention::chat_token(&name)),
                label: name,
                tag: w::chat().into(),
                group: None,
            })
        });
        projects.chain(chats).take(mention::SHOWN).collect()
    }

    /// What the user mentioned in `text` with `@`, told to the agent after
    /// it ([`mention::told`]); empty when nothing.
    pub(crate) fn mentioned(&self, text: &str) -> String {
        mention::told(text, &self.composer.complete.mentions, &self.sessions, &self.projects.list, &mention::agents_dir()).unwrap_or_default()
    }

    /// Whether the `/` list offers `cmd` in the chat as it is.
    fn offers(&self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Folder => self.current.is_none(),
            Cmd::Stop => self.working(),
            Cmd::Retry => self.last_said().is_some(),
            // «Настроить» is about what Claude Code gets.
            Cmd::Mcp | Cmd::Plugins | Cmd::Skills => self.claude_chat(),
            _ => true,
        }
    }

    /// The shown chat's folder (a new chat's before its first message).
    pub fn folder(&self) -> &str {
        self.current_info().map_or(self.new_chat.cwd.as_str(), |s| s.cwd.as_str())
    }

    /// A key while the list is shown: ↑ ↓ move, Tab and ⏎ take, Esc hides.
    /// `None`: the key is not the list's. `Some(cmd)`: taken, and `cmd`
    /// is the command for the window to do.
    pub fn complete_key(&mut self, key: ListKey) -> Option<Option<Cmd>> {
        let popup = self.popup()?;
        let n = popup.items.len();
        match key {
            ListKey::Up if n > 0 => self.composer.complete.selected = (popup.selected + n - 1) % n,
            ListKey::Down if n > 0 => self.composer.complete.selected = (popup.selected + 1) % n,
            ListKey::Take if n > 0 => return Some(self.take(popup.selected)),
            ListKey::Hide => self.composer.complete.hidden = Some(self.composer.draft.revision()),
            _ => return None,
        }
        Some(None)
    }

    /// Take item `i` of the list (a click on it): a file goes into the
    /// draft; a command clears the draft and is returned for the window.
    pub fn take(&mut self, i: usize) -> Option<Cmd> {
        let item = self.popup()?.items.into_iter().nth(i)?;
        let (_, range, _) = word(self.composer.draft.text(), self.composer.draft.caret())?;
        match item.pick {
            Pick::Cmd(cmd) => {
                self.composer.draft.select(range);
                self.composer.draft.type_text("");
                Some(cmd)
            }
            Pick::File(path) => {
                self.composer.draft.select(range);
                self.composer.draft.paste(&format!("@{path} "));
                None
            }
            Pick::Skill(name) => {
                self.composer.draft.select(range);
                self.composer.draft.paste(&format!("/{name} "));
                None
            }
            Pick::Mention(target, token) => {
                self.composer.draft.select(range);
                self.composer.draft.paste(&format!("{token} "));
                let draft = self.composer.draft.text().to_string();
                self.composer.complete.mentions.add(Mention { token, target }, &draft);
                None
            }
        }
    }
}

/// What the shown chat (`current`) said it offers ([`crate::Event::Commands`]),
/// with the session and seq of the entry that said it; `None` before it did.
fn told_commands(current: Option<u64>, transcript: &[crate::Entry]) -> Option<((u64, u64), &[nova_agent::CliCommand])> {
    let id = current?;
    transcript.iter().rev().find_map(|e| match &e.item {
        crate::Item::Agent { event: crate::Event::Commands { commands } } => Some(((id, e.seq), commands.as_slice())),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, Draft, NewChat, Provider};

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/nonexistent-folder".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-complete-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    #[test]
    fn the_word_under_the_caret_asks_for_a_list() {
        assert_eq!(word("/mo", 3), Some((true, 0..3, "mo")));
        assert_eq!(word("/mo дальше", 2), Some((true, 0..3, "m")), "the whole word is replaced");
        assert_eq!(word("глянь @src/ma и", "глянь @src/ma".len()), Some((false, "глянь ".len().."глянь @src/ma".len(), "src/ma")));
        assert_eq!(word("a /mo", 5), None, "/ only at the start");
        assert_eq!(word("почта a@b", "почта a@b".len()), None, "@ only before a word");
    }

    #[test]
    fn slash_lists_commands_and_keys_take_them() {
        let mut a = app();
        a.composer.draft = Draft::new("/");
        let all = a.popup().unwrap();
        assert!(all.commands);
        assert!(!all.items.iter().any(|i| i.pick == Pick::Cmd(Cmd::Stop)), "nothing to stop");
        assert!(all.items.iter().any(|i| i.pick == Pick::Cmd(Cmd::Folder)), "a new chat picks its folder");
        a.composer.draft = Draft::new("/мод");
        let found = a.popup().unwrap().items;
        assert_eq!(found.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["/model", "/profiles"], "by its Russian word, then by what it does");
        a.composer.draft = Draft::new("/a");
        assert_eq!(a.popup().unwrap().items.len(), 3, "ask, auto, attach");
        assert_eq!(a.complete_key(ListKey::Down), Some(None));
        assert_eq!(a.complete_key(ListKey::Take), Some(Some(Cmd::Auto)));
        assert!(a.composer.draft.is_blank(), "the command leaves the draft");
        a.composer.draft = Draft::new("/zzz");
        assert_eq!(a.popup(), None);
        assert_eq!(a.complete_key(ListKey::Take), None, "no list: ⏎ is the draft's");
        a.composer.draft = Draft::new("/");
        assert_eq!(a.complete_key(ListKey::Hide), Some(None));
        assert_eq!(a.popup(), None, "hidden until the draft changes");
        a.composer.draft.type_text("n");
        assert!(a.popup().is_some());
    }

    /// #1269: the list is what the chat's Claude Code said it offers — the
    /// plugins' skills and its own among them, by groups, found by what
    /// they do — and `/mcp`, `/plugins`, `/skills` open «Настроить».
    #[test]
    fn slash_lists_what_the_cli_offers_by_groups() {
        let mut a = app();
        let chat = serde_json::json!({ "id": 7, "provider": Provider::CLAUDE, "cwd": "/nonexistent-folder", "title": "чат", "state": "idle" });
        a.sessions = vec![serde_json::from_value(chat).unwrap()];
        a.current = Some(7);
        let cmd = |name: &str, about: &str, builtin| nova_agent::CliCommand {
            name: name.into(),
            about: about.into(),
            hint: String::new(),
            builtin,
            aliases: vec![],
            terminal: false,
        };
        let commands = vec![
            cmd("engineering:code-review", "(engineering) Review code changes for security", false),
            cmd("simplify", "Review the changed code for reuse", true),
            cmd("loop", "Run a prompt on a recurring interval", true),
            cmd("mcp", "Manage MCP servers", true),
        ];
        a.transcript = vec![crate::Entry { seq: 3, at: 0, item: crate::Item::Agent { event: crate::Event::Commands { commands } } }];
        a.composer.draft = Draft::new("/");
        let all = a.popup().unwrap();
        let labels: Vec<&str> = all.items.iter().map(|i| i.label.as_str()).collect();
        for want in ["/engineering:code-review", "/simplify", "/loop", "/mcp", "/plugins", "/skills"] {
            assert!(labels.contains(&want), "{want} in {labels:?}");
        }
        assert_eq!(labels.iter().filter(|l| **l == "/mcp").count(), 1, "the CLI's /mcp is the window's");
        let groups: Vec<_> = all.items.iter().map(|i| i.group).collect();
        assert!(groups.windows(2).all(|w| w[0] <= w[1]), "by groups: {groups:?}");
        a.composer.draft = Draft::new("/recurring");
        assert_eq!(a.popup().unwrap().items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["/loop"], "found by what it does");
        a.composer.draft = Draft::new("/review");
        let found = a.popup().unwrap();
        assert_eq!(found.items[0].tag, "engineering", "a plugin's skill says whose");
        assert_eq!(found.items[0].detail, "Review code changes for security");
        a.composer.draft = Draft::new("/mcp");
        assert_eq!(a.complete_key(ListKey::Take), Some(Some(Cmd::Mcp)));
        a.composer.draft = Draft::new("/plugin");
        assert_eq!(a.complete_key(ListKey::Take), Some(Some(Cmd::Plugins)), "`/plugin` as Claude Code types it");
    }

    #[test]
    fn at_lists_chats_and_projects_and_tells_the_agent_of_them() {
        let mut a = app();
        let chat = |id: u64, title: &str, updated: i64| {
            let mut s: crate::SessionInfo =
                serde_json::from_value(serde_json::json!({ "id": id, "provider": "claude", "cwd": "/w", "title": title, "state": "idle" })).unwrap();
            s.updated = updated;
            s
        };
        a.sessions = vec![chat(3, "Сборка падает", 1), chat(4, "Почта", 2), chat(5, "Этот чат", 3)];
        a.current = Some(5);
        a.projects.list = vec![serde_json::from_value(serde_json::json!({ "id": "p", "name": "NovaOS", "folders": ["/w"], "roles": {} })).unwrap()];
        a.composer.draft = Draft::new("глянь @");
        let labels: Vec<_> = a.popup().unwrap().items.into_iter().filter(|i| matches!(i.pick, Pick::Mention(..))).map(|i| i.label).collect();
        assert_eq!(labels, ["NovaOS", "Почта", "Сборка падает"], "projects, then chats latest first, not the shown one");
        a.composer.draft = Draft::new("глянь @сбор");
        let p = a.popup().unwrap();
        assert_eq!(p.items[0].pick, Pick::Mention(mention::Target::Chat(3), "@чат «Сборка падает»".into()));
        assert_eq!(a.take(0), None);
        assert_eq!(a.composer.draft.text(), "глянь @чат «Сборка падает» ");
        let told = a.mentioned(a.composer.draft.text());
        assert!(told.contains("chat #3 «Сборка падает»") && told.contains("3.jsonl"), "{told}");
        assert_eq!(a.mentioned("глянь сам"), "", "a token taken out of the draft is not told");
    }

    #[test]
    fn at_lists_files_and_puts_the_path_in_the_draft() {
        let dir = std::env::temp_dir().join(format!("nova-brain-at-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        let mut a = app();
        a.new_chat.cwd = dir.to_string_lossy().into_owned();
        a.composer.draft = Draft::new("глянь @mai");
        let first = a.popup();
        assert!(first.as_ref().is_some_and(|p| p.loading || !p.items.is_empty()), "walking the folder");
        nova_jobs::rest(&a.wake);
        assert!(a.composer.complete.files.pump(), "the walk ends");
        let p = a.popup().unwrap();
        assert_eq!((p.items[0].label.as_str(), p.items[0].detail.as_str()), ("main.rs", "src"));
        assert_eq!(a.take(0), None);
        assert_eq!(a.composer.draft.text(), "глянь @src/main.rs ");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ревью-2: поиск по описанию команд включается с трёх букв и у
    /// русского запроса, как у латинского (`len()` считает байты).
    #[test]
    fn review2_two_russian_letters_search_names_only_as_two_latin_ones_do() {
        let mut a = app();
        for query in ["на", "по", "из"] {
            a.composer.draft = Draft::new(&format!("/{query}"));
            let items = a.popup().map(|p| p.items).unwrap_or_default();
            let by_about: Vec<String> = items
                .iter()
                .filter_map(|i| match i.pick {
                    Pick::Cmd(c) => {
                        let (en, ru) = c.names();
                        (!en.starts_with(query) && !ru.starts_with(query)).then(|| i.label.clone())
                    }
                    _ => None,
                })
                .collect();
            assert!(by_about.is_empty(), "«/{query}» (two letters) lists by description: {by_about:?}");
        }
    }
}

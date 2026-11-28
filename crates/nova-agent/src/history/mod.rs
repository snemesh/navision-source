// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sessions the agent CLIs keep of their own — started in a terminal, in
//! Claude Desktop, in an editor, by Codex — read so the Помощник can show and
//! continue them.
//!
//! Each CLI keeps its sessions its own way, in a format that is internal and
//! changes (Anthropic says so of `~/.claude/projects/*/*.jsonl`; the only
//! official list is the SDK's `listSessions`, and there is no Rust SDK). So
//! every CLI is an adapter behind [`HistorySource`] that reads the least it
//! needs — id, folder, time, a title, the branch, where it was started — and
//! takes anything it does not understand as «no session here»: a file it
//! cannot read is skipped, never an error. [`History`] keeps what was read
//! by each file's size and time and reads again only the files that
//! changed, so a look after a change costs a `stat` per session.
//!
//! Nothing here watches or waits: the service reads on a thread of its own
//! and looks again when the kernel says a folder changed (`nova-agentd`,
//! `hub/history`). Reading blocks on the disk.

mod claude;
mod codex;
pub mod desktop;
mod mention;
pub mod past;
mod read;
pub mod shelve;
pub(crate) mod time;

pub use claude::ClaudeHistory;
pub use codex::CodexHistory;
pub use desktop::{ClaudeDesktop, Filed, SessionApp};

use crate::words::labels as w;
use crate::Provider;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// A session a CLI keeps: what the sidebar shows and what continues it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    pub provider: Provider,
    /// The CLI's own session id: `--resume` of Claude Code, the thread of Codex.
    pub id: String,
    /// The folder it ran in; it continues there.
    pub cwd: String,
    /// Its name as the CLI shows it, else its first message, shortened;
    /// empty when neither is known.
    #[serde(default)]
    pub title: String,
    /// Unix ms: its first entry, and the file's last change.
    #[serde(default)]
    pub started: i64,
    #[serde(default)]
    pub updated: i64,
    /// The git branch it was on, as the CLI wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub origin: Origin,
    /// `title` is a name the user or an app gave it (`custom-title`, Codex's
    /// index), not its first message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named: bool,
    /// Where an app that lists it (Claude Desktop) files it: its project,
    /// the session that started it, archived there ([`desktop`]); its
    /// `title` and `updated` are then the app's. `None`: no app lists it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filed: Option<Filed>,
    /// Its folder is no longer there (a worktree removed): it cannot
    /// continue there, and its group is no place for a new chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// Where a session was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The CLI in a terminal (`claude`, `codex`).
    Terminal,
    /// Claude Desktop, the Codex app.
    Desktop,
    /// An editor's extension (VS Code, JetBrains).
    Editor,
    /// A program on the SDK (`claude -p`, the Agent SDK, Codex's app server).
    Sdk,
    /// NovaOS's own Помощник.
    Nova,
    /// Anything else, or a newer build's kind.
    #[default]
    #[serde(other)]
    Other,
}

impl Origin {
    /// The quiet words the sidebar puts by such a session.
    pub fn label(self) -> &'static str {
        match self {
            Origin::Terminal => w::from_terminal(),
            Origin::Desktop => w::from_app(),
            Origin::Editor => w::from_editor(),
            Origin::Sdk => w::from_sdk(),
            Origin::Nova => w::from_nova(),
            Origin::Other => "",
        }
    }
}

/// Something to watch for a change that means «look again».
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Watched {
    /// A folder: sessions appear, grow or go in it.
    Dir(PathBuf),
    /// A file the titles are kept in.
    File(PathBuf),
}

/// What a source has now: its session files, and what to watch to know
/// when that changes.
#[derive(Debug, Default)]
pub struct Listing {
    pub files: Vec<PathBuf>,
    pub watch: Vec<Watched>,
}

/// One CLI's sessions.
pub trait HistorySource: Send {
    fn provider(&self) -> Provider;
    /// Its session files now and what to watch; blocks on the disk. A
    /// missing folder (the CLI never ran) is an empty listing that still
    /// watches the nearest folder for it to appear.
    fn list(&mut self) -> Listing;
    /// The session in `path`; `None` when it holds none this adapter can
    /// read (another format, empty, a subagent's).
    fn read(&self, path: &Path) -> Option<Past>;
    /// Last touches from what the source knows besides the file (Codex
    /// keeps names in an index of its own); called for every session,
    /// cached or not.
    fn finish(&self, _past: &mut Past) {}
    /// The session in `path` read back whole for the chat ([`past`]);
    /// blocks on the disk for as long as the file is. Empty when this
    /// adapter cannot read it.
    fn transcript(&self, _path: &Path) -> Vec<(i64, crate::wire::Item)> {
        Vec::new()
    }
}

/// A file as last read: its size and time, and the session in it.
struct Seen {
    stamp: (u64, SystemTime),
    past: Option<Past>,
}

/// All the sources, and what was read of each file.
/// A CLI's folder: the one its variable names when set, else `usual` in `home`.
fn cli_folder(home: &Path, set: Option<PathBuf>, usual: &str) -> PathBuf {
    set.unwrap_or_else(|| home.join(usual))
}

pub struct History {
    sources: Vec<Box<dyn HistorySource>>,
    apps: Vec<Box<dyn SessionApp>>,
    seen: HashMap<PathBuf, Seen>,
}

impl History {
    pub fn new(sources: Vec<Box<dyn HistorySource>>) -> History {
        History { sources, apps: Vec::new(), seen: HashMap::new() }
    }

    /// The same, the sessions named and filed as `apps` list them.
    pub fn with_apps(mut self, apps: Vec<Box<dyn SessionApp>>) -> History {
        self.apps = apps;
        self
    }

    /// Claude Code's and Codex's, in this user's folders of theirs: the
    /// ones `CLAUDE_CONFIG_DIR` and `CODEX_HOME` name (a sandbox's own,
    /// `scripts/nova-sandbox`), else `~/.claude` and `~/.codex`.
    pub fn of_user() -> History {
        let home = nova_paths::xdg::home();
        let set = |var: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from);
        let claude = cli_folder(&home, set("CLAUDE_CONFIG_DIR"), ".claude");
        let codex = cli_folder(&home, set("CODEX_HOME"), ".codex");
        let desktop = ClaudeDesktop::in_config(&nova_paths::xdg::config_home());
        History::new(vec![Box::new(ClaudeHistory::new(claude.join("projects"))), Box::new(CodexHistory::new(codex))]).with_apps(vec![Box::new(desktop)])
    }

    /// Every session there is now, the latest first, and what to watch.
    /// Reads only the files that changed since the last look; files gone
    /// are forgotten.
    pub fn scan(&mut self) -> (Vec<Past>, Vec<Watched>) {
        let mut out = Vec::new();
        let mut watch = Vec::new();
        let mut alive = std::collections::HashSet::new();
        for source in &mut self.sources {
            let listing = source.list();
            watch.extend(listing.watch);
            for path in listing.files {
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                let stamp = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
                let fresh = self.seen.get(&path).is_some_and(|s| s.stamp == stamp);
                if !fresh {
                    let past = source.read(&path);
                    self.seen.insert(path.clone(), Seen { stamp, past });
                }
                if let Some(mut past) = self.seen.get(&path).and_then(|s| s.past.clone()) {
                    past.updated = past.updated.max(time::ms(stamp.1));
                    source.finish(&mut past);
                    out.push(past);
                }
                alive.insert(path);
            }
        }
        self.seen.retain(|path, _| alive.contains(path));
        for app in &mut self.apps {
            let listing = app.list();
            watch.extend(listing.watch);
            for past in out.iter_mut().filter(|p| p.provider == app.provider()) {
                let Some(listed) = listing.sessions.get(&past.id) else {
                    past.filed = app.elsewhere(past);
                    continue;
                };
                if !listed.title.is_empty() {
                    (past.title, past.named) = (listed.title.clone(), true);
                }
                // The app's own time orders its list: the file may be touched later (a read, a tool).
                if listed.active > 0 {
                    past.updated = listed.active;
                }
                past.filed = Some(listed.filed.clone());
            }
        }
        out.sort_by_key(|p| std::cmp::Reverse(p.updated));
        // One session may have two files: Claude Code moves its record to
        // the new folder when a session changes it (`/cd`, a worktree) and
        // keeps the old one. The latest stands for it.
        let mut known = std::collections::HashSet::new();
        out.retain(|p| known.insert((p.provider, p.id.clone())));
        // Folders looked at once each: many sessions share one.
        let mut there = std::collections::HashMap::new();
        for p in &mut out {
            p.gone = !*there.entry(p.cwd.clone()).or_insert_with(|| Path::new(&p.cwd).is_dir());
        }
        (out, watch)
    }

    /// CLI session `id` of `provider` read back whole ([`past`]): `None`
    /// when no source keeps it. Of two files of one session (Claude Code
    /// moved it to a new folder) the one changed last.
    pub fn transcript(&mut self, provider: Provider, id: &str) -> Option<Vec<(i64, crate::wire::Item)>> {
        let source = self.sources.iter_mut().find(|s| s.provider() == provider)?;
        let path = source
            .list()
            .files
            .into_iter()
            .filter(|p| p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| names(s, id)))
            .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH))?;
        Some(source.transcript(&path))
    }
}

impl History {
    /// Erase CLI session `id` of `provider` for good, when a program or
    /// the Помощник started it ([`Origin::Sdk`], [`Origin::Nova`]): every
    /// file of it and the folder beside one named like it (Claude Code's
    /// subagents and tool results). A session a person started — in a
    /// terminal, then continued here — stays theirs: it is back in
    /// «История». Returns each path removed and its bytes; blocks on the disk.
    pub fn erase(&mut self, provider: Provider, id: &str) -> Vec<(PathBuf, u64)> {
        let Some(source) = self.sources.iter_mut().find(|s| s.provider() == provider) else { return Vec::new() };
        let files: Vec<PathBuf> = source.list().files.into_iter().filter(|p| p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| names(s, id))).collect();
        let by_program = files.iter().filter_map(|p| source.read(p)).any(|p| matches!(p.origin, Origin::Sdk | Origin::Nova));
        if !by_program {
            return Vec::new();
        }
        let mut gone = Vec::new();
        for file in files {
            let beside = file.with_extension("");
            if beside.is_dir() {
                let bytes = nova_paths::size::dir_size(&beside, usize::MAX, &|| true).unwrap_or(0);
                if std::fs::remove_dir_all(&beside).is_ok() {
                    gone.push((beside, bytes));
                }
            }
            let bytes = std::fs::metadata(&file).map_or(0, |m| m.len());
            if std::fs::remove_file(&file).is_ok() {
                gone.push((file, bytes));
            }
        }
        self.seen.retain(|path, _| gone.iter().all(|(g, _)| g != path));
        gone
    }
}

/// A session file's name `stem` is session `id`'s: the id whole (Claude
/// Code's `<id>.jsonl`) or after a dash (Codex's `rollout-…-<id>.jsonl`), so
/// an empty or short id names no file.
fn names(stem: &str, id: &str) -> bool {
    !id.is_empty() && (stem == id || stem.strip_suffix(id).is_some_and(|front| front.ends_with('-')))
}

/// `text` starts with a note a CLI puts in a user's message:
/// `<command-name>`, `<local-command-stdout>`, `<environment_context>`,
/// `<user_instructions>`, `<task-notification>`. The CLIs name their tags
/// with a dash or an underscore; HTML's tags have neither, so a message that
/// starts with `<div>` or pasted XML stays the user's.
fn cli_note(text: &str) -> bool {
    let Some(rest) = text.trim_start().strip_prefix('<') else { return false };
    let tag: &str = rest.split(|c: char| c == '>' || c.is_whitespace()).next().unwrap_or("");
    tag.contains(['-', '_']) && tag.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// `text`'s first line with something in it, at most [`TITLE_CHARS`]
/// characters: what names a session by its first message.
fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut t: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().count() > TITLE_CHARS {
        t.push('…');
    }
    t
}

/// How long a title from a first message is: a row of the sidebar shows
/// less, the tooltip and a search see this much.
const TITLE_CHARS: usize = 80;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn a_clis_folder_named_by_its_variable_is_read() {
        let home = Path::new("/home/u");
        assert_eq!(cli_folder(home, None, ".claude"), home.join(".claude"));
        assert_eq!(cli_folder(home, Some("/s/claude".into()), ".claude"), PathBuf::from("/s/claude"), "a sandbox's own");
    }

    /// A source over a folder whose every `*.s` file is a session named by
    /// its content; counts its reads.
    struct Fake {
        dir: PathBuf,
        reads: Arc<AtomicUsize>,
    }

    impl HistorySource for Fake {
        fn provider(&self) -> Provider {
            Provider::CLAUDE
        }
        fn list(&mut self) -> Listing {
            let files = std::fs::read_dir(&self.dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "s")).collect()).unwrap_or_default();
            Listing { files, watch: vec![Watched::Dir(self.dir.clone())] }
        }
        fn read(&self, path: &Path) -> Option<Past> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let text = std::fs::read_to_string(path).ok()?;
            let origin = if text.starts_with("sdk") { Origin::Sdk } else { Origin::Terminal };
            // A session `/…` ran in that folder; the rest in `/`.
            let cwd = if text.starts_with('/') { text.clone() } else { "/".into() };
            (!text.is_empty()).then(|| Past { provider: Provider::CLAUDE, id: text.clone(), cwd, title: first_line(&text), started: 0, updated: 0, branch: None, origin, named: false, filed: None, gone: false })
        }
    }

    #[test]
    fn a_session_a_program_started_is_erased_with_its_folder_and_a_persons_stays() {
        let dir = std::env::temp_dir().join(format!("nova-history-erase-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("s1").join("subagents")).unwrap();
        std::fs::write(dir.join("s1").join("subagents").join("a.jsonl"), "12345").unwrap();
        std::fs::write(dir.join("s1.s"), "sdk run").unwrap();
        std::fs::write(dir.join("t1.s"), "typed in a terminal").unwrap();
        let mut h = History::new(vec![Box::new(Fake { dir: dir.clone(), reads: Arc::default() })]);
        let gone = h.erase(Provider::CLAUDE, "s1");
        assert_eq!(gone, [(dir.join("s1"), 5), (dir.join("s1.s"), 7)]);
        assert!(h.erase(Provider::CLAUDE, "t1").is_empty(), "a person's session is theirs");
        assert!(dir.join("t1.s").exists());
        assert!(h.erase(Provider::CODEX, "s1").is_empty() && h.erase(Provider::CLAUDE, "").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_changed_files_are_read_again_and_gone_ones_forgotten() {
        let dir = std::env::temp_dir().join(format!("nova-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.s"), "a").unwrap();
        std::fs::write(dir.join("b.s"), "").unwrap();
        std::fs::write(dir.join("c.txt"), "c").unwrap();
        let reads = Arc::new(AtomicUsize::new(0));
        let mut h = History::new(vec![Box::new(Fake { dir: dir.clone(), reads: reads.clone() })]);
        let (list, watch) = h.scan();
        assert_eq!(list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a"], "an empty file holds no session");
        assert_eq!(watch, [Watched::Dir(dir.clone())]);
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        h.scan();
        assert_eq!(reads.load(Ordering::SeqCst), 2, "nothing changed: nothing read");
        std::fs::write(dir.join("b.s"), "bee").unwrap();
        let (list, _) = h.scan();
        assert_eq!(reads.load(Ordering::SeqCst), 3, "only the file that grew");
        assert_eq!(list.len(), 2);
        std::fs::write(dir.join("again.s"), "bee").unwrap();
        let (list, _) = h.scan();
        assert_eq!(list.len(), 2, "one session in two files is one");
        std::fs::remove_file(dir.join("again.s")).unwrap();
        std::fs::remove_file(dir.join("a.s")).unwrap();
        let (list, _) = h.scan();
        assert_eq!(list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["bee"]);
        assert_eq!(h.seen.len(), 1, "a file gone is forgotten");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_session_whose_folder_is_gone_says_so() {
        let dir = std::env::temp_dir().join(format!("nova-history-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let away = dir.join("removed-worktree");
        std::fs::write(dir.join("here.s"), dir.to_string_lossy().as_bytes()).unwrap();
        std::fs::write(dir.join("away.s"), away.to_string_lossy().as_bytes()).unwrap();
        let mut h = History::new(vec![Box::new(Fake { dir: dir.clone(), reads: Arc::default() })]);
        let gone = |h: &mut History| h.scan().0.into_iter().map(|p| (p.cwd, p.gone)).collect::<std::collections::BTreeMap<_, _>>();
        let list = gone(&mut h);
        assert!(!list[&dir.to_string_lossy().into_owned()]);
        assert!(list[&away.to_string_lossy().into_owned()], "its folder is not there");
        std::fs::create_dir(&away).unwrap();
        assert!(!gone(&mut h)[&away.to_string_lossy().into_owned()], "looked at again on every scan");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An app that lists session `bee` under a name of its own.
    struct App;

    impl SessionApp for App {
        fn provider(&self) -> Provider {
            Provider::CLAUDE
        }
        fn list(&mut self) -> desktop::AppListing {
            let filed = Filed { project: "/p/NovaOS".into(), parent: Some("a".into()), hidden: false, away: false };
            let listed = desktop::Listed { title: "Пчела".into(), active: 9, filed };
            desktop::AppListing { sessions: [("bee".to_string(), listed)].into(), watch: vec![Watched::Dir("/app".into())] }
        }
    }

    #[test]
    fn an_app_names_and_files_the_sessions_it_lists() {
        let dir = std::env::temp_dir().join(format!("nova-history-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.s"), "a").unwrap();
        std::fs::write(dir.join("b.s"), "bee").unwrap();
        let mut h = History::new(vec![Box::new(Fake { dir: dir.clone(), reads: Arc::default() })]).with_apps(vec![Box::new(App)]);
        let (list, watch) = h.scan();
        let bee = list.iter().find(|p| p.id == "bee").unwrap();
        assert_eq!((bee.title.as_str(), bee.filed.as_ref().map(|f| f.project.as_str())), ("Пчела", Some("/p/NovaOS")));
        assert!(bee.updated == 9 && bee.named && list.iter().find(|p| p.id == "a").unwrap().filed.is_none(), "a session no app lists is as the CLI keeps it");
        assert!(watch.contains(&Watched::Dir("/app".into())));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn titles_are_a_first_line_shortened_and_origins_read_forward() {
        assert_eq!(first_line("\n  Почини сборку \nи тесты"), "Почини сборку");
        assert_eq!(first_line(&"я".repeat(100)).chars().count(), TITLE_CHARS + 1);
        let past: Past = serde_json::from_str(r#"{"provider":"claude","id":"x","cwd":"/p","origin":"phone","later":1}"#).unwrap();
        assert_eq!((past.origin, past.title.as_str(), past.branch.as_deref()), (Origin::Other, "", None), "a newer kind of origin and unknown fields");
    }

    #[test]
    fn a_file_is_a_sessions_by_its_whole_id_and_notes_are_the_clis_tags() {
        assert!(names("abc", "abc") && names("rollout-2026-10-27T07-57-48-t1", "t1"));
        assert!(!names("abc", "") && !names("xabc", "abc") && !names("abc", "c"), "#493: an empty or partial id names no file");
        for note in ["<command-name>/clear</command-name>", "  <local-command-caveat>Caveat", "<environment_context>\n", "<user_instructions>", "<task-notification>…"] {
            assert!(cli_note(note), "{note}");
        }
        for words in ["<div>кнопка</div> не работает", "<?xml version=\"1.0\"?>", "<b>жирный</b>", "Почини <command-name>", "<", "<my-tag>"] {
            assert_eq!(cli_note(words), words == "<my-tag>", "{words}");
        }
    }

    /// The user's real sessions, timed: a first look and a look with
    /// nothing changed (`cargo test -p nova-agent real_history -- --ignored --nocapture`).
    #[test]
    #[ignore = "reads this machine's ~/.claude and ~/.codex"]
    fn real_history() {
        let mut h = History::of_user();
        let t = std::time::Instant::now();
        let (list, watch) = h.scan();
        let first = t.elapsed();
        let t = std::time::Instant::now();
        h.scan();
        println!("{} sessions, {} watched, first look {first:?}, again {:?}", list.len(), watch.len(), t.elapsed());
        for p in list.iter().take(12) {
            println!("{:?} {:?} {} | {} | {:?}", p.provider, p.origin, p.cwd, p.title, p.branch);
        }
    }
}

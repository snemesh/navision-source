// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What an app that runs a CLI keeps of the sessions it lists — Claude
//! Desktop's sidebar (its Code tab) — so the Помощник shows them as the app
//! does: under the same name, in the same project, a side session under the
//! session that started it, and none the user archived there.
//!
//! The CLI's own file knows none of it: Claude Desktop names a session
//! («Миниатюры вставленных картинок») and files it under its project (the
//! repository a worktree session was cut from) in a file of its own per
//! session, `~/.config/Claude/claude-code-sessions/<account>/<space>/local_<id>.json`
//! (`cliSessionId`, `title`, `originCwd`, `isArchived`, `lastActivityAt`,
//! `spawnedFrom.sessionId`). Each Claude Desktop profile (`~/.config/Claude-2`,
//! another account) keeps a copy of every session, and one that did not run
//! it rewrites its stale copy at will: the copy with the latest activity
//! stands for it ([`standing`]). The format is the app's internal one: a file it
//! cannot read is no session, never an error.
//!
//! An app is an adapter behind [`SessionApp`]; another one (the Codex app)
//! is another adapter beside [`ClaudeDesktop`]. Reading blocks on the disk:
//! [`super::History`] calls it on the service's reading thread.

use super::{first_line, Origin, Past, Watched};
use crate::Provider;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Where an app files a CLI session in its own list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filed {
    /// The folder of the project it stands under: the repository a
    /// worktree's session was cut from, else the folder it ran in.
    #[serde(default)]
    pub project: String,
    /// The CLI session id of the session that started it there (a side session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The app's sidebar does not show it: the user archived it there, or
    /// it is a session of one of the app's Projects (shown in that project).
    #[serde(default)]
    pub hidden: bool,
    /// It ran on another computer of the user's (the app over SSH from a
    /// Mac): its sidebar shows it whether its folder here is still there or not.
    #[serde(default)]
    pub away: bool,
}

/// A session as the app lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    /// Its name in the app; empty when it has none.
    pub title: String,
    /// Unix ms of its last turn there.
    pub active: i64,
    pub filed: Filed,
}

/// An app's sessions now, by the CLI's session id, and what to watch to
/// know when that changes.
#[derive(Debug, Default)]
pub struct AppListing {
    pub sessions: HashMap<String, Listed>,
    pub watch: Vec<Watched>,
}

/// An app that runs a CLI and lists its sessions its own way.
pub trait SessionApp: Send {
    /// The CLI whose sessions it lists.
    fn provider(&self) -> Provider;
    /// What it lists now; blocks on the disk. An app that never ran is an
    /// empty listing.
    fn list(&mut self) -> AppListing;
    /// Where it files `past`, a session it does not list here but shows from
    /// the user's account: one it ran on another computer of theirs.
    fn elsewhere(&self, past: &Past) -> Option<Filed> {
        let _ = past;
        None
    }
}

/// Claude Desktop's Code tab, in every profile folder of it.
pub struct ClaudeDesktop {
    /// The profiles' folders (`~/.config/Claude`, `~/.config/Claude-2`…).
    profiles: Vec<PathBuf>,
    /// Each file as last read, by its path: its size and time, and the record.
    seen: HashMap<PathBuf, ((u64, SystemTime), Option<Record>)>,
}

/// Where Claude Desktop keeps its Code sessions in a profile.
pub(super) const SESSIONS: &str = "claude-code-sessions";

impl ClaudeDesktop {
    pub fn new(profiles: Vec<PathBuf>) -> ClaudeDesktop {
        ClaudeDesktop { profiles, seen: HashMap::new() }
    }

    /// The profiles in `config` (`~/.config`): `Claude` and `Claude-*`, the
    /// folders Claude Desktop is started with (`--user-data-dir`), one per account.
    pub fn in_config(config: &Path) -> ClaudeDesktop {
        let mut profiles: Vec<PathBuf> = std::fs::read_dir(config)
            .map(|d| d.flatten().filter(|e| e.file_name().to_str().is_some_and(is_profile)).map(|e| e.path()).collect())
            .unwrap_or_default();
        profiles.sort();
        ClaudeDesktop::new(profiles)
    }

    /// Every session file and the folders to watch, two folders down
    /// (account, space).
    pub(super) fn files(&self) -> (Vec<PathBuf>, Vec<Watched>) {
        let (mut files, mut watch) = (Vec::new(), Vec::new());
        for profile in &self.profiles {
            let root = profile.join(SESSIONS);
            if !root.is_dir() {
                continue;
            }
            watch.push(Watched::Dir(root.clone()));
            for account in dirs(&root) {
                watch.push(Watched::Dir(account.clone()));
                for space in dirs(&account) {
                    if let Ok(entries) = std::fs::read_dir(&space) {
                        files.extend(entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")));
                    }
                    watch.push(Watched::Dir(space));
                }
            }
        }
        (files, watch)
    }
}

/// `name` is a Claude Desktop profile folder's.
fn is_profile(name: &str) -> bool {
    name == "Claude" || name.strip_prefix("Claude-").is_some_and(|rest| !rest.is_empty())
}

fn dirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|d| d.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()).unwrap_or_default()
}

impl SessionApp for ClaudeDesktop {
    fn provider(&self) -> Provider {
        Provider::CLAUDE
    }

    fn list(&mut self) -> AppListing {
        let (files, watch) = self.files();
        let mut alive = std::collections::HashSet::new();
        // Every profile's copy of each session, read again only when it changed.
        let mut copies: HashMap<String, Vec<(SystemTime, Record)>> = HashMap::new();
        for path in files {
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(String::from) else { continue };
            let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let stamp = (meta.len(), at);
            if self.seen.get(&path).is_none_or(|(s, _)| *s != stamp) {
                let record = std::fs::File::open(&path).ok().and_then(|f| serde_json::from_reader::<_, Record>(std::io::BufReader::new(f)).ok());
                self.seen.insert(path.clone(), (stamp, record));
            }
            if let Some((_, Some(record))) = self.seen.get(&path) {
                copies.entry(stem).or_default().push((at, record.clone()));
            }
            alive.insert(path);
        }
        // A file gone is forgotten.
        self.seen.retain(|path, _| alive.contains(path));
        let records: Vec<Record> = copies.into_values().filter_map(standing).collect();
        AppListing { sessions: listed(&records), watch }
    }

    /// A session Claude Desktop ran over SSH from another computer (the
    /// Mac): its file is here and the app named it (`custom-title`), but the
    /// sessions it keeps here know nothing of it. Its sidebar shows it all
    /// the same, from the account, in the repository's project.
    fn elsewhere(&self, past: &Past) -> Option<Filed> {
        (past.origin == Origin::Desktop && past.named).then(|| Filed { project: repository(&past.cwd), parent: None, hidden: false, away: true })
    }
}

/// The repository folder of `cwd`: Claude Desktop puts a repository's
/// worktrees over SSH in `<repository>-<16 hex>/<name>`
/// («~/projects/NovaOS-382a17e7dbb51f39/wt» → «~/projects/NovaOS»); any
/// other folder is its own.
fn repository(cwd: &str) -> String {
    let parts: Vec<&str> = cwd.split('/').collect();
    let hashed = |p: &str| p.rsplit_once('-').is_some_and(|(name, hash)| !name.is_empty() && hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    match parts.iter().position(|p| hashed(p)) {
        Some(at) => {
            let mut repo = parts[..at].join("/");
            repo.push('/');
            repo.push_str(parts[at].rsplit_once('-').map_or(parts[at], |(name, _)| name));
            repo
        }
        None => cwd.to_string(),
    }
}

/// A session file of Claude Desktop, the fields we read.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    session_id: String,
    #[serde(default)]
    cli_session_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    title_source: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    origin_cwd: Option<String>,
    #[serde(default)]
    is_archived: bool,
    #[serde(default)]
    last_activity_at: i64,
    #[serde(default)]
    spawned_from: Option<Spawned>,
}

impl Record {
    /// A session started in one of the app's Projects (beta): the app shows
    /// it there, not in the sidebar, and names it with a stand-in till it
    /// has a name of its own — «Local session (from a project)».
    fn of_a_project(&self) -> bool {
        self.title_source == "auto" && self.title.ends_with("(from a project)")
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spawned {
    #[serde(default)]
    session_id: String,
}

/// The copy that stands for a session among the profiles' copies of it.
/// A profile that did not run the session rewrites its own stale copy
/// whenever it likes (a later file, an earlier `lastActivityAt`, not
/// archived), so the file's time says nothing: the copy with the latest
/// activity stands. Archiving changes no `lastActivityAt`, so among copies
/// of the same activity the archived one is the newer state; then the later file.
fn standing(copies: Vec<(SystemTime, Record)>) -> Option<Record> {
    copies.into_iter().max_by_key(|(at, r)| (r.last_activity_at, r.is_archived, *at)).map(|(_, r)| r)
}

/// The records by CLI session id: a parent named by the app's own id is
/// named by its CLI's.
fn listed(records: &[Record]) -> HashMap<String, Listed> {
    let cli: HashMap<&str, &str> = records.iter().map(|r| (r.session_id.as_str(), r.cli_session_id.as_str())).collect();
    records
        .iter()
        .filter(|r| !r.cli_session_id.is_empty())
        .map(|r| {
            let parent = r.spawned_from.as_ref().and_then(|s| cli.get(s.session_id.as_str())).filter(|p| !p.is_empty() && **p != r.cli_session_id);
            let project = r.origin_cwd.clone().filter(|p| !p.is_empty()).unwrap_or_else(|| r.cwd.clone());
            let filed = Filed { project, parent: parent.map(|p| p.to_string()), hidden: r.is_archived || r.of_a_project(), away: false };
            (r.cli_session_id.clone(), Listed { title: first_line(&r.title), active: r.last_activity_at, filed })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, json: serde_json::Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec(&json).unwrap()).unwrap();
    }

    #[test]
    fn sessions_are_named_and_filed_as_the_app_lists_them() {
        let dir = std::env::temp_dir().join(format!("nova-history-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let space = |profile: &str| dir.join(profile).join(SESSIONS).join("acct").join("space");
        write(
            &space("Claude").join("local_a.json"),
            serde_json::json!({ "sessionId": "local_a", "cliSessionId": "cli-a", "title": "Среда и билд сервер", "cwd": "/p/NovaOS/.claude/worktrees/x", "originCwd": "/p/NovaOS", "lastActivityAt": 5, "enabledMcpTools": { "x": false } }),
        );
        write(
            &space("Claude").join("local_b.json"),
            serde_json::json!({ "sessionId": "local_b", "cliSessionId": "cli-b", "title": "старое имя", "cwd": "/p/web", "isArchived": false, "spawnedFrom": { "sessionId": "local_a" } }),
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Another profile's copy, written later, stands for the session.
        write(
            &space("Claude-2").join("local_b.json"),
            serde_json::json!({ "sessionId": "local_b", "cliSessionId": "cli-b", "title": "Миниатюры\nи ещё", "cwd": "/p/web", "isArchived": true, "spawnedFrom": { "sessionId": "local_a" }, "later": 1 }),
        );
        write(&space("Claude").join("local_c.json"), serde_json::json!({ "sessionId": "local_c", "title": "ещё не начата" }));
        write(&space("Claude").join("local_p.json"), serde_json::json!({ "sessionId": "local_p", "cliSessionId": "cli-p", "title": "Local session (from a project)", "titleSource": "auto", "cwd": "/p" }));
        std::fs::write(space("Claude").join("local_d.json"), "{ broken").unwrap();
        std::fs::create_dir_all(dir.join("Claudette").join(SESSIONS)).unwrap();
        let mut app = ClaudeDesktop::in_config(&dir);
        assert_eq!(app.profiles, [dir.join("Claude"), dir.join("Claude-2")], "Claude's profiles only");
        let listing = app.list();
        assert_eq!(listing.sessions.len(), 3, "no CLI session yet, or a file that is not JSON: no session");
        assert!(listing.sessions["cli-p"].filed.hidden, "a session of the app's Projects is not in its sidebar");
        let a = &listing.sessions["cli-a"];
        assert_eq!((a.title.as_str(), a.active, &a.filed), ("Среда и билд сервер", 5, &Filed { project: "/p/NovaOS".into(), parent: None, hidden: false, away: false }));
        let b = &listing.sessions["cli-b"];
        assert_eq!((b.title.as_str(), &b.filed), ("Миниатюры", &Filed { project: "/p/web".into(), parent: Some("cli-a".into()), hidden: true, away: false }), "the archived copy; the parent by its CLI's id");
        assert!(listing.watch.contains(&Watched::Dir(space("Claude-2"))));
        let read = app.seen.len();
        app.list();
        assert_eq!(app.seen.len(), read, "nothing changed: nothing read again");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stale_copy_written_later_does_not_unarchive_a_session() {
        let rec = |activity, archived| Record { cli_session_id: "cli".into(), last_activity_at: activity, is_archived: archived, ..Record::default() };
        let at = |s| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s);
        // Archived where it ran (`Claude-2`); another profile rewrote its old copy a minute later.
        let pick = standing(vec![(at(100), rec(50, true)), (at(160), rec(20, false))]).unwrap();
        assert!(pick.is_archived, "the latest activity stands, not the latest file");
        // Archiving keeps the activity: the same activity, the archived copy.
        assert!(standing(vec![(at(100), rec(50, true)), (at(160), rec(50, false))]).unwrap().is_archived);
        // Worked on again after the archive (the app unarchives it): shown.
        assert!(!standing(vec![(at(100), rec(50, true)), (at(160), rec(70, false))]).unwrap().is_archived);
        assert!(standing(Vec::new()).is_none());
    }

    #[test]
    fn a_session_named_on_another_computer_is_filed_under_its_repository() {
        let app = ClaudeDesktop::new(Vec::new());
        let past = |origin, named, cwd: &str| Past { provider: Provider::CLAUDE, id: "x".into(), cwd: cwd.into(), title: "t".into(), started: 0, updated: 0, branch: None, origin, named, filed: None, gone: false };
        let filed = app.elsewhere(&past(Origin::Desktop, true, "/p/NovaOS-382a17e7dbb51f39/visual-21a2d1"));
        assert_eq!(filed, Some(Filed { project: "/p/NovaOS".into(), parent: None, hidden: false, away: true }));
        assert_eq!(app.elsewhere(&past(Origin::Desktop, true, "/p")).map(|f| f.project), Some("/p".into()));
        assert_eq!(app.elsewhere(&past(Origin::Desktop, false, "/p")), None, "unnamed: the app has no row of it");
        assert_eq!(app.elsewhere(&past(Origin::Terminal, true, "/p")), None, "a terminal's");
        assert_eq!(repository("/p/api-v2/src"), "/p/api-v2/src");
    }

    #[test]
    fn no_app_no_sessions() {
        let mut app = ClaudeDesktop::in_config(Path::new("/nonexistent/nova"));
        let listing = app.list();
        assert!(listing.sessions.is_empty() && listing.watch.is_empty());
        assert!(is_profile("Claude-3") && !is_profile("Claude-") && !is_profile("Claude Code"));
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The watcher of what Claude Code loads: a skill folder appearing in the
//! user's `~/.claude/skills`, a plugin appearing in
//! `plugins/installed_plugins.json`. «Настроить» checks what it installs
//! and records it ([`nova_vet::ledger`]); one found here that the ledger
//! does not know was put there past it — by an agent, most often — and is
//! checked now the same way ([`nova_vet::offline`]) and told to the hub
//! ([`Found`]), which says it in the chat of the agent that worked and as a
//! banner (`hub::installs`).
//!
//! Kernel events only (`nova_watch`): nothing wakes while nothing changes.
//! What was there when the service started is not checked: only what comes.

use crate::actor::Msg;
use nova_vet::{Kind, Package, Report};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

/// How long the folders stay still before what came is looked at: a skill
/// is copied or cloned file by file, and checked half-written it would be
/// checked again once whole. Nothing waits on it; while files keep coming,
/// the look waits on, and a copy that takes longer is looked at when it
/// pauses — what it adds later is a change of a known folder, not checked.
const QUIET: Duration = Duration::from_secs(2);

/// A package found past the window, and its check.
#[derive(Debug)]
pub struct Found {
    pub package: Package,
    pub report: Report,
}

/// What is there: the skill folders and the plugins' install paths.
#[derive(Debug, Default, PartialEq)]
struct Known {
    skills: BTreeSet<String>,
    plugins: BTreeSet<(String, PathBuf)>,
}

impl Known {
    fn read(home: &Path) -> Known {
        let skills = std::fs::read_dir(home.join("skills"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join("SKILL.md").is_file() || e.path().join(".claude-plugin").is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        Known { skills, plugins: plugins(&home.join("plugins/installed_plugins.json")) }
    }

    /// What `now` has that `self` had not, as packages to check.
    fn news(&self, now: &Known, home: &Path) -> Vec<Package> {
        let skills = now.skills.difference(&self.skills).map(|name| {
            let root = home.join("skills").join(name);
            Package { root, kind: Kind::Skill, name: name.clone(), origin: crate::words::chat::installed_past().into() }
        });
        let plugins = now.plugins.difference(&self.plugins).map(|(id, root)| Package {
            root: root.clone(),
            kind: Kind::Plugin,
            name: id.split('@').next().unwrap_or(id).to_string(),
            origin: id.clone(),
        });
        skills.chain(plugins).collect()
    }
}

/// The skill folders with no `SKILL.md` (nor a plugin's manifest) yet.
fn unfinished(home: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(home.join("skills"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !p.join("SKILL.md").is_file() && !p.join(".claude-plugin").is_dir())
        .collect()
}

/// The plugins of `installed_plugins.json`: their ids and install paths
/// (version 2 keeps a list of installs by scope, version 1 one).
fn plugins(file: &Path) -> BTreeSet<(String, PathBuf)> {
    let Ok(bytes) = std::fs::read(file) else { return BTreeSet::new() };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return BTreeSet::new() };
    let mut out = BTreeSet::new();
    for (id, at) in json["plugins"].as_object().into_iter().flatten() {
        let installs = at.as_array().cloned().unwrap_or_else(|| vec![at.clone()]);
        for i in installs {
            if let Some(path) = i["installPath"].as_str() {
                out.insert((id.clone(), PathBuf::from(path)));
            }
        }
    }
    out
}

/// Watch `home` (the user's `~/.claude`) on a thread of its own and tell
/// `inbox` of each package found past the window. A watcher that cannot
/// start is said in the log: installs then go unwatched, nothing else stops.
pub fn watch(home: PathBuf, inbox: Sender<Msg>) {
    let spawned = std::thread::Builder::new().name("nova-agentd-installs".into()).spawn(move || {
        use nova_watch::{Target, Watch};
        let (tx, rx) = mpsc::channel();
        let watcher = match nova_watch::Watcher::new(move |_| {
            let _ = tx.send(());
        }) {
            Ok(w) => w,
            Err(err) => return tracing::warn!(%err, "installs: cannot watch ~/.claude; installs past «Настроить» go unchecked"),
        };
        // The folders, and each skill folder still without its SKILL.md (a
        // clone under way: the file comes inside it, which the folders do not see).
        let targets = |home: &Path| -> Vec<Target> {
            let base = [Target::dir(home.join("skills")), Target::file(home.join("plugins/installed_plugins.json"))];
            base.into_iter().chain(unfinished(home).into_iter().map(Target::dir)).collect()
        };
        watcher.watch(targets(&home));
        let mut known = Known::read(&home);
        while rx.recv().is_ok() {
            // Until the folders are still for a moment ([`QUIET`]).
            loop {
                match rx.recv_timeout(QUIET) {
                    Ok(()) => continue,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            let now = Known::read(&home);
            for package in known.news(&now, &home) {
                if let Some(found) = check(package) {
                    if inbox.send(Msg::Installed(Box::new(found))).is_err() {
                        return;
                    }
                }
            }
            known = now;
            watcher.watch(targets(&home));
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "installs: cannot start the watcher");
    }
}

/// The check of a package found, unless the window let it through.
fn check(package: Package) -> Option<Found> {
    let hash = nova_vet::ledger::hash(&package.root).map_err(|err| tracing::warn!(%err, root = %package.root.display(), "installs: cannot read")).ok()?;
    if nova_vet::ledger::seen(&hash, &package.name, package.kind) {
        tracing::info!(name = %package.name, "installs: let through by «Настроить»");
        return None;
    }
    let report = nova_vet::vet(&package, &nova_vet::offline());
    tracing::info!(name = %package.name, verdict = ?report.verdict, findings = report.findings.len(), "installs: found past «Настроить»");
    Some(Found { package, report })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_is_news_and_what_was_there_is_not() {
        let home = std::env::temp_dir().join(format!("nova-agentd-installs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let skill = |name: &str| {
            std::fs::create_dir_all(home.join("skills").join(name)).unwrap();
            std::fs::write(home.join("skills").join(name).join("SKILL.md"), "---\nname: x\n---\n").unwrap();
        };
        skill("old");
        std::fs::create_dir_all(home.join("skills/not-a-skill")).unwrap();
        std::fs::create_dir_all(home.join("plugins")).unwrap();
        let installed = |ids: &[&str]| {
            let plugins: serde_json::Map<String, serde_json::Value> =
                ids.iter().map(|id| (id.to_string(), serde_json::json!([{ "scope": "user", "installPath": format!("/p/{id}") }]))).collect();
            std::fs::write(home.join("plugins/installed_plugins.json"), serde_json::json!({ "version": 2, "plugins": plugins }).to_string()).unwrap();
        };
        installed(&["review@market"]);
        let before = Known::read(&home);
        assert_eq!(unfinished(&home), [home.join("skills/not-a-skill")], "watched for its SKILL.md");
        assert!(before.news(&Known::read(&home), &home).is_empty(), "nothing came");
        skill("pdf");
        installed(&["review@market", "slack@official"]);
        let news = before.news(&Known::read(&home), &home);
        let seen: Vec<(Kind, &str)> = news.iter().map(|p| (p.kind, p.name.as_str())).collect();
        assert_eq!(seen, [(Kind::Skill, "pdf"), (Kind::Plugin, "slack")]);
        assert_eq!(news[1].root, PathBuf::from("/p/slack@official"));
        let _ = std::fs::remove_dir_all(&home);
    }
}

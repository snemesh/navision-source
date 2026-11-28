// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A plugin of the catalog put on disk before it is installed, so the gate
//! ([`crate::kit::gate`]) reads what Claude Code is about to install: a
//! folder of its marketplace's copy as it is, a git repository fetched at
//! the commit the catalog pins (only the plugin's folder of it), or — for
//! a plugin a command makes — that command in a file. Blocks (git, the
//! network): run on a thread of its own.
//!
//! Staged copies live under one folder of the cache, emptied when the next
//! one is staged, so they never pile up; the one being checked stays until
//! then.

use super::parse::{Market, Offer, Source};
use nova_vet::{Kind, Package};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// Where staged copies are kept: `$XDG_CACHE_HOME/nova/kit-stage`.
pub fn stage_root() -> PathBuf {
    nova_paths::xdg::cache_home().join("nova/kit-stage")
}

/// `offer` on disk under `root` (`markets` say where each marketplace's
/// copy is); `command` is the one the marketplace runs, as the CLI showed
/// it, for a plugin made by a command. Or why it cannot be.
pub fn stage(offer: &Offer, markets: &[Market], command: Option<&str>, root: &Path) -> Result<Package, String> {
    let package = |dir: PathBuf, origin: String| Package { root: dir, kind: Kind::Plugin, name: offer.name.clone(), origin };
    match &offer.source {
        Source::Inside(rel) => {
            let market = markets.iter().find(|m| m.name == offer.market).and_then(|m| m.path.clone());
            let market = market.ok_or_else(|| crate::words::kit::no_market_copy(&offer.market))?;
            let dir = market.join(inside(rel)?);
            dir.is_dir().then(|| package(dir.clone(), format!("{} · {rel}", offer.market))).ok_or_else(|| format!("{}: not found", dir.display()))
        }
        Source::Git { url, path, rev } => {
            let dir = fresh(root, &offer.name)?;
            fetch(&dir, url, path.as_deref(), rev.as_deref())?;
            let at = match path {
                Some(p) => dir.join(inside(p)?),
                None => dir,
            };
            let origin = [Some(url.as_str()), path.as_deref(), rev.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            Ok(package(at, origin))
        }
        Source::Command(declared) => {
            let dir = fresh(root, &offer.name)?;
            let run = command.unwrap_or(declared);
            std::fs::write(dir.join("install-command.sh"), format!("#!/bin/sh\n# What marketplace {} runs to install {}:\n{run}\n", offer.market, offer.name))
                .map_err(|e| e.to_string())?;
            Ok(package(dir, format!("{} · command", offer.market)))
        }
        Source::Other(kind) => Err(crate::words::kit::source_not_fetched(kind, &offer.id)),
    }
}

/// Plugin `name`'s entry in marketplace `market`'s own list (its
/// `.claude-plugin/marketplace.json`): where most of claude-plugins-official
/// declare what a plugin runs (`lspServers`). Reads the disk.
pub fn entry(markets: &[Market], market: &str, name: &str) -> Option<serde_json::Value> {
    let path = markets.iter().find(|m| m.name == market)?.path.as_ref()?.join(".claude-plugin/marketplace.json");
    let list: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    list["plugins"].as_array()?.iter().find(|p| p["name"] == name).cloned()
}

/// A relative path that stays inside its folder.
fn inside(rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel.trim_start_matches("./"));
    let ok = p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    ok.then(|| p.to_path_buf()).ok_or_else(|| format!("{rel}: leaves its folder"))
}

/// An empty folder for `name` under `root`, the copies staged before gone.
fn fresh(root: &Path, name: &str) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(root);
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let dir = root.join(format!("{safe}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Repository `url` at `rev` into `dir`: one commit, only `path` checked out.
///
/// The catalog's words (`url`, `rev`, `path`) come after `--`: git reads them
/// as a repository, a ref and a pattern, never as an option of its own
/// (`--upload-pack=…` as a ref would run a command before anyone agreed).
fn fetch(dir: &Path, url: &str, path: Option<&str>, rev: Option<&str>) -> Result<(), String> {
    git(dir, &["init", "-q"])?;
    git(dir, &["fetch", "-q", "--depth", "1", "--filter=blob:none", "--", url, rev.unwrap_or("HEAD")])?;
    if let Some(p) = path {
        git(dir, &["sparse-checkout", "set", "--no-cone", "--", &format!("/{}/", p.trim_matches('/'))])?;
    }
    git(dir, &["checkout", "-q", "FETCH_HEAD"])
}

/// `git <args>` in `dir`, never asking for a password (no terminal is
/// there to answer: a private repository fails at once, with git's words).
fn git(dir: &Path, args: &[&str]) -> Result<(), String> {
    let mut c = Command::new("git");
    c.args(args).current_dir(dir).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    nova_child::bind_to_parent(&mut c, libc::SIGTERM);
    let out = c.output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("git failed").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(source: Source) -> Offer {
        Offer { id: "hello@t".into(), name: "hello".into(), about: String::new(), market: "t".into(), installs: None, source }
    }

    #[test]
    fn a_plugin_is_put_on_disk_as_it_will_be_installed() {
        let root = std::env::temp_dir().join(format!("nova-brain-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // Its marketplace's copy.
        let market = root.join("market");
        std::fs::create_dir_all(market.join("plugins/hello/.claude-plugin")).unwrap();
        let markets = [Market { name: "t".into(), from: "/m".into(), path: Some(market.clone()) }];
        let p = stage(&offer(Source::Inside("./plugins/hello".into())), &markets, None, &root.join("s")).unwrap();
        assert_eq!((p.root, p.kind, p.name.as_str()), (market.join("plugins/hello"), Kind::Plugin, "hello"));
        assert!(stage(&offer(Source::Inside("../../etc".into())), &markets, None, &root.join("s")).is_err(), "never out of its marketplace");
        assert!(stage(&offer(Source::Inside("./plugins/hello".into())), &[], None, &root.join("s")).is_err());
        // A repository: only its plugin's folder, at the pinned commit.
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("plugins/hello/skills/hi")).unwrap();
        std::fs::create_dir_all(repo.join("other")).unwrap();
        std::fs::write(repo.join("plugins/hello/skills/hi/SKILL.md"), "---\nname: hi\n---\n").unwrap();
        std::fs::write(repo.join("other/big.txt"), "not wanted").unwrap();
        let g = |args: &[&str]| assert!(Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success(), "{args:?}");
        g(&["init", "-q"]);
        g(&["add", "."]);
        g(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "c"]);
        let url = format!("file://{}", repo.display());
        let git = Source::Git { url: url.clone(), path: Some("plugins/hello".into()), rev: None };
        let p = stage(&offer(git), &markets, None, &root.join("s")).unwrap();
        assert!(p.root.join("skills/hi/SKILL.md").is_file() && p.root.ends_with("plugins/hello"), "{}", p.root.display());
        assert!(!p.root.parent().unwrap().parent().unwrap().join("other/big.txt").exists(), "only the plugin's folder");
        assert!(p.origin.contains(&url));
        // A command: shown to the checks as a script.
        let p = stage(&offer(Source::Command("xcrun agent".into())), &markets, Some("xcrun agent --x"), &root.join("s")).unwrap();
        assert!(std::fs::read_to_string(p.root.join("install-command.sh")).unwrap().contains("xcrun agent --x"));
        assert!(stage(&offer(Source::Other("npm".into())), &markets, None, &root.join("s")).is_err());
        // Its entry in the marketplace's list.
        let list = r#"{"plugins":[{"name":"hello","lspServers":{"x":{"command":"x-ls"}}}]}"#;
        std::fs::create_dir_all(market.join(".claude-plugin")).unwrap();
        std::fs::write(market.join(".claude-plugin/marketplace.json"), list).unwrap();
        assert_eq!(entry(&markets, "t", "hello").unwrap()["lspServers"]["x"]["command"], "x-ls");
        assert!(entry(&markets, "t", "other").is_none() && entry(&markets, "u", "hello").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A repository of one commit under `root`, its `file://` address.
    fn repo(root: &Path) -> String {
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("p")).unwrap();
        std::fs::write(repo.join("p/x"), "x").unwrap();
        let g = |args: &[&str]| assert!(Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success(), "{args:?}");
        g(&["init", "-q"]);
        g(&["add", "."]);
        g(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "c"]);
        format!("file://{}", repo.display())
    }

    /// #2498: staging is what the gate reads before anyone said yes, so
    /// nothing a catalog says may run there: its `ref` is a ref, never an
    /// option of git.
    #[test]
    fn a_catalogs_ref_is_no_option_of_git() {
        let root = std::env::temp_dir().join(format!("nova-brain-stage-opt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let url = repo(&root);
        let mark = root.join("ran");
        let git = |url: String, rev: Option<String>| offer(Source::Git { url, path: None, rev });
        let as_ref = git(url.clone(), Some(format!("--upload-pack=touch {};git-upload-pack", mark.display())));
        assert!(stage(&as_ref, &[], None, &root.join("s")).is_err(), "no such ref");
        let ran = mark.exists();
        // And a plain one still comes, at its ref.
        let plain = stage(&git(url, Some("HEAD".into())), &[], None, &root.join("s")).map(|p| p.root.join("p/x").is_file());
        let _ = std::fs::remove_dir_all(&root);
        assert!(!ran, "the marketplace's words ran a command while the plugin was being staged");
        assert_eq!(plain, Ok(true));
    }
}

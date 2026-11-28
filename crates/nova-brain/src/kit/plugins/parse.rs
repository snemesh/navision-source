// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What `claude plugin … --json` prints, read into types: the plugins
//! installed (`list --json`), the marketplaces (`marketplace list --json`),
//! the catalog of every marketplace (`list --available --json`) and the
//! one result line of a change (`install`, `uninstall`, `enable`,
//! `disable`, `marketplace add|remove|update`). Fields the CLI adds later
//! are ignored; one it drops reads as empty.

use serde_json::Value;
use std::path::PathBuf;

/// A plugin installed, as `list --json` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// `name@marketplace`.
    pub id: String,
    pub version: String,
    /// `user`, `project`, `local`, `synced` (from claude.ai), …
    pub scope: String,
    pub on: bool,
    pub path: PathBuf,
}

/// A marketplace added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Market {
    pub name: String,
    /// Where it comes from: `owner/repo`, an address, a folder.
    pub from: String,
    /// Its copy on this machine.
    pub path: Option<PathBuf>,
}

/// Where a plugin of the catalog is fetched from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A folder inside its marketplace's copy (`./plugins/x`).
    Inside(String),
    /// A git repository, at `rev` (a commit or a ref; none: its head), in
    /// its folder `path` (none: the whole of it).
    Git { url: String, path: Option<String>, rev: Option<String> },
    /// Made by running a command the marketplace declares.
    Command(String),
    /// A kind this build does not fetch (`npm`, …), by its name.
    Other(String),
}

/// A plugin a marketplace offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// `name@marketplace`.
    pub id: String,
    pub name: String,
    pub about: String,
    pub market: String,
    /// How many installed it, where the marketplace counts.
    pub installs: Option<u64>,
    pub source: Source,
}

/// What a change came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub ok: bool,
    /// The CLI's own words about it.
    pub message: String,
    /// A command the marketplace runs to install it, shown and waiting to
    /// be accepted (`--accept-command <sha256>`).
    pub command: Option<(String, String)>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// `list --json`; `None` when it is not that.
pub fn installed(out: &str) -> Option<Vec<Installed>> {
    let all: Value = serde_json::from_str(out.trim()).ok()?;
    let list = all.as_array().or_else(|| all["installed"].as_array())?;
    Some(
        list.iter()
            .filter_map(|p| {
                Some(Installed {
                    id: p["id"].as_str()?.to_string(),
                    version: text(&p["version"]),
                    scope: text(&p["scope"]),
                    on: p["enabled"].as_bool().unwrap_or(true),
                    path: PathBuf::from(p["installPath"].as_str().unwrap_or("")),
                })
            })
            .collect(),
    )
}

/// `marketplace list --json`.
pub fn markets(out: &str) -> Option<Vec<Market>> {
    let all: Value = serde_json::from_str(out.trim()).ok()?;
    Some(
        all.as_array()?
            .iter()
            .filter_map(|m| {
                let from = ["repo", "url", "path"].iter().map(|k| text(&m[*k])).find(|t| !t.is_empty()).unwrap_or_else(|| text(&m["source"]));
                let path = m["installLocation"].as_str().map(PathBuf::from);
                Some(Market { name: m["name"].as_str()?.to_string(), from, path })
            })
            .collect(),
    )
}

/// `list --available --json`: the catalog.
pub fn catalog(out: &str) -> Option<Vec<Offer>> {
    let all: Value = serde_json::from_str(out.trim()).ok()?;
    Some(
        all["available"]
            .as_array()?
            .iter()
            .filter_map(|p| {
                Some(Offer {
                    id: p["pluginId"].as_str()?.to_string(),
                    name: text(&p["name"]),
                    about: text(&p["description"]),
                    market: text(&p["marketplaceName"]),
                    installs: p["installCount"].as_u64(),
                    source: source(&p["source"]),
                })
            })
            .collect(),
    )
}

fn source(s: &Value) -> Source {
    if let Some(inside) = s.as_str() {
        return Source::Inside(inside.to_string());
    }
    let some = |k: &str| s[k].as_str().filter(|t| !t.is_empty()).map(str::to_string);
    let rev = some("sha").or_else(|| some("ref"));
    match s["source"].as_str().unwrap_or("") {
        "github" => match some("repo") {
            Some(repo) => Source::Git { url: format!("https://github.com/{repo}.git"), path: some("path"), rev },
            None => Source::Other("github".into()),
        },
        "url" | "git" | "git-subdir" => match some("url") {
            Some(url) => Source::Git { url, path: some("path"), rev },
            None => Source::Other(text(&s["source"])),
        },
        "command" => Source::Command(text(&s["command"])),
        other => Source::Other(other.to_string()),
    }
}

/// The result line of a change (its last JSON line); a run that printed
/// none failed with `why`.
pub fn outcome(out: &str, why: &str) -> Outcome {
    let line = out.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok().filter(Value::is_object));
    let Some(v) = line else { return Outcome { ok: false, message: why.to_string(), command: None } };
    let shown = &v["shownCommand"];
    let command = shown["sha256"].as_str().map(|sha| (text(&shown["command"]), sha.to_string()));
    Outcome { ok: v["outcome"].as_str() == Some("ok"), message: text(&v["message"]), command }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_cli_lists_is_read() {
        let list = r#"[{"id":"engineering@synced","version":"1.2.0","scope":"synced","enabled":true,"installPath":"/p/engineering"},
            {"id":"hello@testmkt","version":"0.1.0","scope":"project","enabled":false,"installPath":"/c/hello","projectEnabled":false}]"#;
        let got = installed(list).unwrap();
        assert_eq!(got[0], Installed { id: "engineering@synced".into(), version: "1.2.0".into(), scope: "synced".into(), on: true, path: "/p/engineering".into() });
        assert_eq!((got[1].scope.as_str(), got[1].on), ("project", false));
        assert_eq!(installed("[]"), Some(vec![]));
        assert_eq!(installed("Error: no"), None);
        let m = r#"[{"name":"official","source":"github","repo":"anthropics/claude-plugins-official","installLocation":"/m/o"},
            {"name":"testmkt","source":"directory","path":"/srv/mkt","installLocation":"/srv/mkt"}]"#;
        let m = markets(m).unwrap();
        assert_eq!((m[0].from.as_str(), m[1].from.as_str(), m[1].path.as_deref()), ("anthropics/claude-plugins-official", "/srv/mkt", Some("/srv/mkt".as_ref())));
    }

    #[test]
    fn the_catalog_says_where_each_comes_from() {
        let all = r#"{"installed":[],"available":[
            {"pluginId":"a@o","name":"a","description":"A","marketplaceName":"o","source":"./plugins/a","installCount":67988},
            {"pluginId":"b@o","name":"b","marketplaceName":"o","source":{"source":"git-subdir","url":"https://g/x.git","path":"plugins/b","ref":"main","sha":"0f48"}},
            {"pluginId":"c@d","name":"c","marketplaceName":"d","source":{"source":"url","url":"https://g/c.git","sha":"8ca2"}},
            {"pluginId":"d@o","name":"d","marketplaceName":"o","source":{"source":"github","repo":"me/d"}},
            {"pluginId":"x@o","name":"x","marketplaceName":"o","source":{"source":"command","command":"xcrun agent plugin path","mode":"link"}},
            {"pluginId":"n@o","name":"n","marketplaceName":"o","source":{"source":"npm","package":"n"}}]}"#;
        let c = catalog(all).unwrap();
        let sources: Vec<&Source> = c.iter().map(|o| &o.source).collect();
        assert_eq!(
            sources,
            [
                &Source::Inside("./plugins/a".into()),
                &Source::Git { url: "https://g/x.git".into(), path: Some("plugins/b".into()), rev: Some("0f48".into()) },
                &Source::Git { url: "https://g/c.git".into(), path: None, rev: Some("8ca2".into()) },
                &Source::Git { url: "https://github.com/me/d.git".into(), path: None, rev: None },
                &Source::Command("xcrun agent plugin path".into()),
                &Source::Other("npm".into()),
            ]
        );
        assert_eq!((c[0].installs, c[1].installs, c[0].about.as_str()), (Some(67988), None, "A"));
    }

    #[test]
    fn a_change_says_how_it_went() {
        let ok = r#"{"command":"install","outcome":"ok","plugin":"hello@t","scope":"user","message":"Successfully installed plugin: hello@t (scope: user)"}"#;
        assert_eq!(outcome(ok, ""), Outcome { ok: true, message: "Successfully installed plugin: hello@t (scope: user)".into(), command: None });
        let refused = concat!(
            "\"cmdp\" is installed by running a command\n",
            r#"{"command":"install","outcome":"failed","message":"not reviewed","failureCode":"command_source_refused","shownCommand":{"command":"echo /tmp/x","sha256":"f942"}}"#,
            "\nmore words\n"
        );
        let o = outcome(refused, "");
        assert_eq!((o.ok, o.command), (false, Some(("echo /tmp/x".into(), "f942".into()))));
        assert_eq!(outcome("✘ crashed", "it crashed"), Outcome { ok: false, message: "it crashed".into(), command: None });
    }
}

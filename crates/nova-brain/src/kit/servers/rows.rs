// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rows of «MCP-серверы»: what the CLI listed (`claude mcp list`,
//! [`super::list`]) — or, until it answers, what the files name
//! ([`crate::kit::read`]) — with how each is in the shown chat when it runs
//! (its CLI's word stands over the list's: it is that chat's), where each
//! is written (so it is removed from there), and what a person can do
//! about it. Pure: tested without a CLI.

use super::list::{Listed, Status};
use crate::kit::read::{From, Server, NOVA};
use crate::McpServer;
use serde_json::Value;
use std::path::Path;

/// Where a server is written, as `claude mcp add|remove -s` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// This folder, only for the user (`.claude.json`'s `projects[folder]`).
    #[default]
    Local,
    /// The project's `.mcp.json`, shared with whoever has the folder.
    Project,
    /// Every folder of the user (`.claude.json`'s `mcpServers`).
    User,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Local, Scope::Project, Scope::User];

    /// The CLI's word.
    pub fn arg(self) -> &'static str {
        match self {
            Scope::Local => "local",
            Scope::Project => "project",
            Scope::User => "user",
        }
    }
}

/// A server of the tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// As the CLI names it (what `login`, `remove`, the chat's controls take).
    pub name: String,
    /// As the row shows it: a plugin's without `plugin:<plugin>:`.
    pub shown: String,
    pub from: From,
    /// Where it is written; `None`: not by the user (a plugin's, claude.ai's, NovaOS's).
    pub scope: Option<Scope>,
    pub how: String,
    /// `None`: nobody said yet.
    pub status: Option<Status>,
    pub issue: String,
}

impl Row {
    /// A plugin's placeholder with no address (knowledge-work-plugins'
    /// `gmail` and `google calendar`, filled in by a connector elsewhere).
    pub fn stub(&self) -> bool {
        matches!(self.from, From::Plugin(_)) && self.status == Some(Status::NotConfigured)
    }

    /// The claude.ai connector a placeholder stands for (`claude.ai Gmail`
    /// for `gmail`), when `rows` have it.
    pub fn connector<'a>(&self, rows: &'a [Row]) -> Option<&'a Row> {
        let want = self.shown.to_lowercase();
        rows.iter().find(|r| r.from == From::Account && r.shown.to_lowercase().trim_start_matches("claude.ai ") == want)
    }
}

/// Which servers of the folder the user wrote, and where: `json` is the
/// profile's `.claude.json` (read), `mcp_json` the folder's `.mcp.json`.
pub fn scopes(json: &Value, mcp_json: &Value, folder: &Path) -> Vec<(String, Scope)> {
    let names = |v: &Value, s: Scope| v.as_object().into_iter().flatten().map(move |(n, _)| (n.clone(), s)).collect::<Vec<_>>();
    let here = folder.to_string_lossy();
    let mut out = names(&json["projects"][here.as_ref()]["mcpServers"], Scope::Local);
    out.extend(names(&mcp_json["mcpServers"], Scope::Project));
    out.extend(names(&json["mcpServers"], Scope::User));
    out
}

/// The rows: `listed` by the CLI (none yet: `files`), with the chat's `live` states over them.
pub fn rows(listed: Option<&[Listed]>, files: &[Server], scopes: &[(String, Scope)], live: Option<&[McpServer]>) -> Vec<Row> {
    let scope = |n: &str| scopes.iter().find(|(s, _)| s == n).map(|(_, s)| *s);
    let mut out: Vec<Row> = vec![row(NOVA, String::new(), None, scope)];
    out[0].from = From::Nova;
    match listed {
        Some(listed) => {
            for l in listed.iter().filter(|l| l.name != NOVA) {
                let mut r = row(&l.name, l.how.clone(), Some(l.status), scope);
                r.issue = l.issue.clone();
                out.push(r);
            }
        }
        None => {
            for s in files.iter().filter(|s| s.from != From::Nova) {
                let name = match &s.from {
                    From::Plugin(p) => format!("plugin:{p}:{}", s.name),
                    _ => s.name.clone(),
                };
                if !out.iter().any(|r| r.name == name) {
                    out.push(Row { from: s.from.clone(), ..row(&name, s.how.clone(), None, scope) });
                }
            }
        }
    }
    for t in live.unwrap_or_default() {
        let told = Status::of(t.state);
        match out.iter_mut().find(|r| r.name == t.name) {
            // A placeholder the chat calls failed is still a placeholder.
            Some(r) if r.status == Some(Status::NotConfigured) => {}
            Some(r) => {
                if r.status != Some(told) {
                    r.issue.clear();
                }
                r.status = Some(told);
            }
            None => out.push(row(&t.name, String::new(), Some(told), scope)),
        }
    }
    out
}

fn row(name: &str, how: String, status: Option<Status>, scope: impl Fn(&str) -> Option<Scope>) -> Row {
    let (from, shown) = match name.strip_prefix("plugin:").and_then(|r| r.split_once(':')) {
        Some((plugin, server)) => (From::Plugin(plugin.to_string()), server.to_string()),
        None if name.starts_with("claude.ai ") => (From::Account, name.to_string()),
        None => match scope(name) {
            Some(Scope::User) => (From::Mine, name.to_string()),
            Some(_) => (From::Project, name.to_string()),
            None => (From::Mine, name.to_string()),
        },
    };
    let scope = matches!(from, From::Mine | From::Project).then(|| scope(name)).flatten();
    Row { name: name.to_string(), shown, from, scope, how: crate::kit::read::hide_secrets(&how), status, issue: String::new() }
}

/// How many rows are in each state, in the tab's order; states no row is in are left out.
pub fn counts(rows: &[Row]) -> Vec<(Status, usize)> {
    use Status::*;
    [Connected, NeedsAuth, Failed, NotConfigured, Approval, Disabled, Connecting]
        .into_iter()
        .map(|s| (s, rows.iter().filter(|r| r.status == Some(s)).count()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::McpState;

    fn listed(name: &str, how: &str, status: Status) -> Listed {
        Listed { name: name.into(), how: how.into(), status, issue: String::new() }
    }

    #[test]
    fn rows_are_what_the_cli_listed_with_the_chats_word_over_them() {
        let json = serde_json::json!({"mcpServers": {"linear": {}}, "projects": {"/w": {"mcpServers": {"db": {}}}}});
        let scopes = scopes(&json, &serde_json::json!({"mcpServers": {"browser": {}}}), Path::new("/w"));
        assert_eq!(scopes, [("db".into(), Scope::Local), ("browser".into(), Scope::Project), ("linear".into(), Scope::User)]);
        let cli = [
            listed("claude.ai Gmail", "https://gmail", Status::Connected),
            listed("plugin:engineering:slack", "https://mcp.slack.com/mcp (HTTP)", Status::NeedsAuth),
            listed("plugin:engineering:gmail", "(HTTP)", Status::NotConfigured),
            listed("linear", "https://mcp.linear.app/mcp?token=abc", Status::Failed),
            listed("db", "pg-mcp", Status::Connected),
        ];
        let live = [
            McpServer { name: NOVA.into(), state: McpState::Connected },
            McpServer { name: "linear".into(), state: McpState::Connected },
            McpServer { name: "plugin:engineering:gmail".into(), state: McpState::Failed },
        ];
        let r = rows(Some(&cli), &[], &scopes, Some(&live));
        let short: Vec<(&str, &From, Option<Scope>, Option<Status>)> = r.iter().map(|r| (r.shown.as_str(), &r.from, r.scope, r.status)).collect();
        assert_eq!(
            short,
            [
                (NOVA, &From::Nova, None, Some(Status::Connected)),
                ("claude.ai Gmail", &From::Account, None, Some(Status::Connected)),
                ("slack", &From::Plugin("engineering".into()), None, Some(Status::NeedsAuth)),
                ("gmail", &From::Plugin("engineering".into()), None, Some(Status::NotConfigured)),
                ("linear", &From::Mine, Some(Scope::User), Some(Status::Connected)),
                ("db", &From::Project, Some(Scope::Local), Some(Status::Connected)),
            ]
        );
        assert_eq!(r[4].how, "https://mcp.linear.app/mcp?token=•••", "no secrets on the page");
        assert!(r[3].stub() && !r[2].stub());
        assert_eq!(r[3].connector(&r).map(|c| c.name.as_str()), Some("claude.ai Gmail"), "the connector it stands for");
        assert_eq!(counts(&r), [(Status::Connected, 4), (Status::NeedsAuth, 1), (Status::NotConfigured, 1)]);
    }

    #[test]
    fn until_the_cli_answers_the_files_say_which_there_are() {
        let files = [Server { name: "gh".into(), from: From::Plugin("review".into()), how: "gh-mcp".into() }, Server { name: "x".into(), from: From::Mine, how: "x".into() }];
        let r = rows(None, &files, &[], None);
        let names: Vec<(&str, Option<Status>)> = r.iter().map(|r| (r.name.as_str(), r.status)).collect();
        assert_eq!(names, [(NOVA, None), ("plugin:review:gh", None), ("x", None)]);
        assert!(counts(&r).is_empty());
    }
}

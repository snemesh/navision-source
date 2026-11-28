// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Claude Code gets in a folder, read from its files as the CLI reads
//! them: the skills and commands of the project (`<folder>/.claude/`) and
//! the user's (`~/.claude/`, or `$CLAUDE_CONFIG_DIR`), the plugins the user
//! installed (`plugins/installed_plugins.json`) and those synced from the
//! claude.ai account, on or off by `enabledPlugins` of the settings, with
//! what each brings, and the MCP
//! servers: the user's and this folder's of `~/.claude.json`, the
//! project's `.mcp.json`, the plugins', and NovaOS's own.
//!
//! Blocking (the disk): run on a thread of its own.

use crate::complete::skills::{self, Skill, Source};
use crate::{McpServer, McpState};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The most bytes of a JSON file read: `~/.claude.json` keeps the CLI's
/// history of every folder and grows to megabytes; past this it is no
/// config to read whole.
const MOST_JSON: u64 = 32 * 1024 * 1024;
/// The name NovaOS's own server has in every chat (`nova-agentd`'s `--mcp-config`).
pub const NOVA: &str = "nova";

/// Where a skill, a server comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum From {
    /// The chat's project.
    Project,
    /// The user's own.
    Mine,
    /// A plugin, by its name.
    Plugin(String),
    /// NovaOS gives it to every chat.
    Nova,
    /// The user's claude.ai account: a skill synced from it, a connector.
    Account,
}

/// A skill or a command, as the page lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub name: String,
    pub about: String,
    pub from: From,
    pub path: Option<PathBuf>,
}

/// An installed plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    /// `name@marketplace`, as `enabledPlugins` names it.
    pub id: String,
    pub name: String,
    pub market: String,
    pub version: String,
    pub about: String,
    pub on: bool,
    /// What it brings: skills and commands, agents, MCP servers.
    pub skills: usize,
    pub agents: usize,
    pub servers: usize,
    pub root: PathBuf,
}

/// An MCP server a chat in the folder gets.
#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    pub name: String,
    pub from: From,
    /// Its command line, or its address.
    pub how: String,
}

/// All of it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub skills: Vec<Item>,
    pub plugins: Vec<Plugin>,
    pub servers: Vec<Server>,
}

/// What a chat in `folder` gets; `home` is the user's `.claude` folder,
/// `json` their `.claude.json`.
pub fn read(folder: &Path, home: Option<&Path>, json: Option<&Path>) -> Found {
    let mut found = Found::default();
    let user = json.and_then(json_of).unwrap_or(Value::Null);
    let item = |s: Skill, from: From| Item { name: s.name, about: s.about, from, path: s.path };
    found.skills.extend(skills::read_dir(&folder.join(".claude"), Source::Project).into_iter().map(|s| item(s, From::Project)));
    if let Some(home) = home.filter(|h| *h != folder.join(".claude")) {
        found.skills.extend(skills::read_dir(home, Source::Mine).into_iter().map(|s| item(s, From::Mine)));
        found.skills.extend(synced(home, &user).into_iter().map(|s| item(s, From::Account)));
        found.plugins = plugins(home, folder, &user);
    }
    for p in found.plugins.iter().filter(|p| p.on) {
        let from = From::Plugin(p.name.clone());
        found.skills.extend(skills::read_dir(&p.root, Source::Mine).into_iter().map(|s| item(s, from.clone())));
    }
    found.servers.push(Server { name: NOVA.into(), from: From::Nova, how: String::new() });
    found.servers.extend(servers_of(&user["mcpServers"], From::Mine));
    let here = folder.to_string_lossy();
    found.servers.extend(servers_of(&user["projects"][here.as_ref()]["mcpServers"], From::Project));
    found.servers.extend(servers_of(&json_of(&folder.join(".mcp.json")).unwrap_or(Value::Null)["mcpServers"], From::Project));
    for p in found.plugins.iter().filter(|p| p.on) {
        found.servers.extend(servers_of(&plugin_servers(&p.root), From::Plugin(p.name.clone())));
    }
    // NovaOS's own is the `nova` the chat gets: a config's of that name is not another.
    found.servers.retain(|s| s.name != NOVA || s.from == From::Nova);
    found
}

/// The skills synced from the claude.ai account signed in now (`user`'s
/// `oauthAccount`): `skills/synced/<organization>_<account>/<skill>/SKILL.md`.
/// Other accounts' folders stay there, and Claude Code does not load them.
fn synced(home: &Path, user: &Value) -> Vec<Skill> {
    let account = &user["oauthAccount"];
    let (Some(org), Some(id)) = (account["organizationUuid"].as_str(), account["accountUuid"].as_str()) else { return Vec::new() };
    let mut out = skills::skills_in(&home.join("skills/synced").join(format!("{org}_{id}")), Source::Mine);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The servers with how each went in the chat (`states`, as the CLI named
/// them): those found first, then what the CLI has that no file names
/// (claude.ai's connectors) as the account's.
pub fn with_states(servers: &[Server], states: Option<&[McpServer]>) -> Vec<(Server, Option<McpState>)> {
    let named = |s: &Server, t: &McpServer| t.name == s.name || matches!(&s.from, From::Plugin(p) if t.name == format!("plugin:{p}:{}", s.name));
    let mut out: Vec<(Server, Option<McpState>)> =
        servers.iter().map(|s| (s.clone(), states.and_then(|all| all.iter().find(|t| named(s, t))).map(|t| t.state))).collect();
    for t in states.unwrap_or_default().iter().filter(|t| !servers.iter().any(|s| named(s, t))) {
        out.push((Server { name: t.name.clone(), from: From::Account, how: String::new() }, Some(t.state)));
    }
    out
}

/// The plugins installed in `home` as Claude Code finds them: those of
/// `installed_plugins.json`, and those synced from the claude.ai account
/// signed in (`user`'s `oauthAccount`: `plugins/synced/<organization>_<account>/<name>/`,
/// named `<name>@synced`); on or off as the project's local and shared and
/// then the user's `settings.json` say (installed is on). What the CLI
/// itself lists replaces these once it answers (`kit::plugins`).
fn plugins(home: &Path, folder: &Path, user: &Value) -> Vec<Plugin> {
    let settings = [folder.join(".claude/settings.local.json"), folder.join(".claude/settings.json"), home.join("settings.json")].map(|p| json_of(&p));
    let on = |id: &str| settings.iter().flatten().find_map(|s| s["enabledPlugins"][id].as_bool()).unwrap_or(true);
    let installed = json_of(&home.join("plugins/installed_plugins.json")).unwrap_or(Value::Null);
    let mut out: Vec<Plugin> = installed["plugins"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, at)| {
            // Version 2 keeps a list of installs (by scope), version 1 one.
            let at = at.as_array().and_then(|a| a.first()).unwrap_or(at);
            Some(plugin_at(id, PathBuf::from(at["installPath"].as_str()?), at["version"].as_str().unwrap_or(""), on(id)))
        })
        .collect();
    let account = &user["oauthAccount"];
    if let (Some(org), Some(acc)) = (account["organizationUuid"].as_str(), account["accountUuid"].as_str()) {
        let synced = home.join("plugins/synced").join(format!("{org}_{acc}"));
        for dir in std::fs::read_dir(&synced).into_iter().flatten().flatten().map(|e| e.path()) {
            let Some(name) = dir.file_name().and_then(|n| n.to_str()).filter(|_| dir.join(".claude-plugin/plugin.json").is_file()) else { continue };
            let id = format!("{name}@{SYNCED}");
            if !out.iter().any(|p| p.id == id) {
                out.push(plugin_at(&id, dir.clone(), "", on(&id)));
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The marketplace name Claude Code gives the plugins synced from claude.ai.
pub const SYNCED: &str = "synced";

/// Plugin `id` (`name@marketplace`) installed at `root`: what its manifest
/// says and what it brings. Reads the disk.
pub(crate) fn plugin_at(id: &str, root: PathBuf, version: &str, on: bool) -> Plugin {
    let manifest = json_of(&root.join(".claude-plugin/plugin.json")).unwrap_or(Value::Null);
    let (name, market) = id.split_once('@').unwrap_or((id, ""));
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    Plugin {
        id: id.to_string(),
        name: manifest["name"].as_str().unwrap_or(name).to_string(),
        market: market.into(),
        version: Some(version.to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| text(&manifest["version"])),
        about: text(&manifest["description"]),
        on,
        skills: skills::read_dir(&root, Source::Mine).len(),
        agents: count(&root.join("agents"), "md"),
        servers: plugin_servers(&root).as_object().map_or(0, |o| o.len()),
        root,
    }
}

/// A plugin's MCP servers: its `.mcp.json`, else its manifest's.
pub(crate) fn plugin_servers(root: &Path) -> Value {
    let file = json_of(&root.join(".mcp.json")).map(|v| v.get("mcpServers").cloned().unwrap_or(v));
    file.or_else(|| json_of(&root.join(".claude-plugin/plugin.json")).map(|m| m["mcpServers"].clone())).unwrap_or(Value::Null)
}

/// The servers of an `mcpServers` object.
fn servers_of(servers: &Value, from: From) -> Vec<Server> {
    let mut out: Vec<Server> = servers
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, s)| {
            let how = match s["url"].as_str() {
                Some(url) => url.to_string(),
                None => {
                    let args = s["args"].as_array().into_iter().flatten().filter_map(Value::as_str);
                    std::iter::once(s["command"].as_str().unwrap_or("")).chain(args).collect::<Vec<_>>().join(" ")
                }
            };
            Server { name: name.clone(), from: from.clone(), how: hide_secrets(&how) }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// A server's command line or address as the page shows it: a password
/// in an address, the value of a key, token or secret (in a query or
/// after its flag, in `NAME=value` as `-e` gives it, or in a header's
/// `Name: value`) is dots, not what it is.
pub fn hide_secrets(how: &str) -> String {
    const DOTS: &str = "•••";
    let secret = |name: &str| ["key", "token", "secret", "password", "passwd", "auth"].iter().any(|w| name.to_lowercase().contains(w));
    // `NAME` of `NAME=…` or `Name:…`: letters, digits, `_` and `-` only (no address).
    let named = |word: &str| {
        let i = word.find(['=', ':'])?;
        let name = &word[..i];
        let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        (plain && secret(name) && !word[i..].starts_with("://")).then_some(i)
    };
    let mut after_flag = false;
    // A header's value is its scheme (`Bearer`) and the token after it.
    let scheme = |word: &str| ["bearer", "basic", "token"].contains(&word.to_lowercase().as_str());
    let mut header_value = 0;
    let words = how.split(' ').map(|word| {
        if std::mem::take(&mut after_flag) && !word.starts_with('-') {
            return DOTS.to_string();
        }
        if header_value > 0 && !word.starts_with('-') {
            header_value -= 1;
            if !scheme(word) {
                header_value = 0;
                return DOTS.to_string();
            }
            return word.to_string();
        }
        header_value = 0;
        if !word.starts_with('-') {
            if let Some(i) = named(word) {
                if i + 1 == word.len() {
                    header_value = 2;
                    return word.to_string();
                }
                // `Authorization:Bearer <token>`: the scheme glued to the name, the token the next word.
                if scheme(&word[i + 1..]) {
                    header_value = 1;
                    return word.to_string();
                }
                return format!("{}{DOTS}", &word[..=i]);
            }
        }
        if word.starts_with('-') {
            match word.split_once('=') {
                Some((flag, _)) if secret(flag) => return format!("{flag}={DOTS}"),
                None if secret(word) => after_flag = true,
                _ => {}
            }
            return word.to_string();
        }
        let mut word = word.to_string();
        // scheme://user:password@host
        if let Some(start) = word.find("://").map(|i| i + 3) {
            let end = word[start..].find(['/', '?', '#']).map_or(word.len(), |i| start + i);
            if let Some(at) = word[start..end].rfind('@').map(|i| start + i) {
                if let Some(colon) = word[start..at].find(':').map(|i| start + i) {
                    word.replace_range(colon + 1..at, DOTS);
                }
            }
        }
        // ?token=…&…
        if let Some(q) = word.find('?') {
            let query = word[q + 1..].split('&').map(|pair| match pair.split_once('=') {
                Some((k, _)) if secret(k) => format!("{k}={DOTS}"),
                _ => pair.to_string(),
            });
            word = format!("{}?{}", &word[..q], query.collect::<Vec<_>>().join("&"));
        }
        word
    });
    words.collect::<Vec<_>>().join(" ")
}

/// Files of `ext` in `dir`.
fn count(dir: &Path, ext: &str) -> usize {
    std::fs::read_dir(dir).map_or(0, |r| r.flatten().filter(|e| e.path().extension().is_some_and(|x| x == ext)).count())
}

/// A JSON file, read whole up to [`MOST_JSON`].
pub(crate) fn json_of(path: &Path) -> Option<Value> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MOST_JSON).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    /// A user with a skill, a plugin on (a skill, an agent, a server) and
    /// one off, a server of their own and one for the folder; a project
    /// with a skill and a server.
    #[test]
    fn what_a_server_is_reached_with_shows_no_secrets() {
        assert_eq!(hide_secrets(concat!("npx -y pg postgresql://me:hun", "ter2@db/limits")), "npx -y pg postgresql://me:•••@db/limits");
        assert_eq!(hide_secrets("https://mcp.x.dev/mcp?api_key=abc&team=7"), "https://mcp.x.dev/mcp?api_key=•••&team=7");
        assert_eq!(hide_secrets("srv --token abc --port 9 --api-key=zz"), "srv --token ••• --port 9 --api-key=•••");
        assert_eq!(hide_secrets("npx @playwright/mcp@latest"), "npx @playwright/mcp@latest", "an @ outside an address stays");
        assert_eq!(hide_secrets("https://user@host/x"), "https://user@host/x", "no password, nothing hidden");
        // A header and an environment variable once showed their tokens (#2271).
        assert_eq!(hide_secrets("npx mcp-remote https://x/mcp --header Authorization:Bearer_abc"), "npx mcp-remote https://x/mcp --header Authorization:•••");
        assert_eq!(hide_secrets("npx mcp-remote https://x/mcp --header Authorization: Bearer abc --debug"), "npx mcp-remote https://x/mcp --header Authorization: Bearer ••• --debug");
        assert_eq!(hide_secrets("docker run -i --rm -e GITHUB_TOKEN=ghp_abc img"), "docker run -i --rm -e GITHUB_TOKEN=••• img");
        assert_eq!(hide_secrets("docker run -e GITHUB_PERSONAL_ACCESS_TOKEN ghcr.io/github/mcp"), "docker run -e GITHUB_PERSONAL_ACCESS_TOKEN ghcr.io/github/mcp", "a name alone, no value");
        assert_eq!(hide_secrets("srv HOST=db:5432 https://x?token=t"), "srv HOST=db:5432 https://x?token=•••", "not a secret's name");
    }

    /// mcp-remote's own README form, `--header "Authorization:${AUTH_HEADER}"`
    /// with `AUTH_HEADER="Bearer <token>"`, once showed the token after the
    /// scheme glued to the header's name (#2510).
    #[test]
    fn a_token_after_a_scheme_glued_to_its_header_is_hidden() {
        let shown = hide_secrets("npx mcp-remote https://x/mcp --header Authorization:Bearer sk-live-123 --debug");
        assert_eq!(shown, "npx mcp-remote https://x/mcp --header Authorization:Bearer ••• --debug");
    }

    pub(crate) fn scene(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let (home, folder) = (root.join("home/.claude"), root.join("work"));
        let write = |p: PathBuf, text: &str| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        };
        write(home.join("skills/deploy/SKILL.md"), "---\nname: deploy\ndescription: Ships the site. Then checks it.\n---\n");
        write(home.join("skills/synced/o1_a1/pdf/SKILL.md"), "---\nname: pdf\ndescription: Reads PDFs\n---\n");
        write(home.join("skills/synced/o2_a2/canvas/SKILL.md"), "---\nname: canvas\ndescription: Another account's\n---\n");
        write(folder.join(".claude/skills/release/SKILL.md"), "---\nname: release\ndescription: Cuts a release\n---\n");
        let on = root.join("plugins/review");
        write(on.join(".claude-plugin/plugin.json"), r#"{"name":"review","description":"Code review helpers","version":"1.2.0"}"#);
        write(on.join("skills/pr-review/SKILL.md"), "---\nname: pr-review\ndescription: Reviews a PR\n---\n");
        write(on.join("agents/critic.md"), "# critic\n");
        write(on.join(".mcp.json"), r#"{"mcpServers":{"gh":{"command":"gh-mcp","args":["--stdio"]}}}"#);
        let off = root.join("plugins/old");
        write(off.join(".claude-plugin/plugin.json"), r#"{"name":"old"}"#);
        let installed = serde_json::json!({"version": 2, "plugins": {
            "review@tools": [{"scope": "user", "installPath": on, "version": "1.2.0"}],
            "old@tools": [{"scope": "user", "installPath": off}]}});
        write(home.join("plugins/installed_plugins.json"), &installed.to_string());
        write(home.join("settings.json"), r#"{"enabledPlugins":{"old@tools":false}}"#);
        let json = root.join("home/.claude.json");
        let user = serde_json::json!({"oauthAccount": {"organizationUuid": "o1", "accountUuid": "a1"}, "mcpServers": {"linear": {"type": "http", "url": "https://mcp.linear.app/mcp"}, "nova": {"command": "nova-mcp"}},
            "projects": {folder.to_string_lossy(): {"mcpServers": {"db": {"command": "pg-mcp"}}}}});
        write(json.clone(), &user.to_string());
        write(folder.join(".mcp.json"), r#"{"mcpServers":{"browser":{"command":"npx","args":["@playwright/mcp"]}}}"#);
        (folder, home, json)
    }

    /// #1268: an account whose plugins all come from claude.ai has no
    /// `installed_plugins.json`; they are in `plugins/synced/<org>_<account>/`.
    #[test]
    fn plugins_synced_from_the_account_are_listed() {
        let root = std::env::temp_dir().join(format!("nova-brain-kit-synced-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (home, folder) = (root.join("profile"), root.join("work"));
        let write = |p: PathBuf, text: &str| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        };
        for name in ["engineering", "design", "productivity", "product-management"] {
            let at = home.join("plugins/synced/o1_a1").join(name);
            write(at.join(".claude-plugin/plugin.json"), &format!(r#"{{"name":"{name}","version":"1.2.0","description":"{name} work"}}"#));
            write(at.join("skills/standup/SKILL.md"), "---\nname: standup\ndescription: Daily\n---\n");
            write(at.join(".mcp.json"), r#"{"mcpServers":{"slack":{"type":"http","url":"https://mcp.slack.com/mcp"},"gmail":{"type":"http","url":""}}}"#);
        }
        write(home.join("plugins/synced/o1_a1/manifest.json"), "{}");
        write(home.join("plugins/synced/o2_a2/other/.claude-plugin/plugin.json"), r#"{"name":"other"}"#);
        write(home.join("settings.json"), r#"{"enabledPlugins":{"design@synced":false}}"#);
        let json = home.join(".claude.json");
        write(json.clone(), r#"{"oauthAccount":{"organizationUuid":"o1","accountUuid":"a1"}}"#);
        let found = read(&folder, Some(&home), Some(&json));
        let plugins: Vec<(&str, &str, bool, usize, usize)> = found.plugins.iter().map(|p| (p.id.as_str(), p.version.as_str(), p.on, p.skills, p.servers)).collect();
        assert_eq!(
            plugins,
            [
                ("design@synced", "1.2.0", false, 1, 2),
                ("engineering@synced", "1.2.0", true, 1, 2),
                ("product-management@synced", "1.2.0", true, 1, 2),
                ("productivity@synced", "1.2.0", true, 1, 2),
            ],
            "another account's folder stays out"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn what_a_chat_of_the_folder_gets_is_read_from_its_files() {
        let root = std::env::temp_dir().join(format!("nova-brain-kit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (folder, home, json) = scene(&root);
        let found = read(&folder, Some(&home), Some(&json));
        let skills: Vec<(&str, &From)> = found.skills.iter().map(|s| (s.name.as_str(), &s.from)).collect();
        assert_eq!(skills, [("release", &From::Project), ("deploy", &From::Mine), ("pdf", &From::Account), ("pr-review", &From::Plugin("review".into()))]);
        assert_eq!(found.skills[1].about, "Ships the site");
        let plugins: Vec<(&str, bool, usize, usize, usize)> = found.plugins.iter().map(|p| (p.name.as_str(), p.on, p.skills, p.agents, p.servers)).collect();
        assert_eq!(plugins, [("old", false, 0, 0, 0), ("review", true, 1, 1, 1)]);
        assert_eq!((found.plugins[1].version.as_str(), found.plugins[1].market.as_str()), ("1.2.0", "tools"));
        let servers: Vec<(&str, &From, &str)> = found.servers.iter().map(|s| (s.name.as_str(), &s.from, s.how.as_str())).collect();
        assert_eq!(
            servers,
            [
                (NOVA, &From::Nova, ""),
                ("linear", &From::Mine, "https://mcp.linear.app/mcp"),
                ("db", &From::Project, "pg-mcp"),
                ("browser", &From::Project, "npx @playwright/mcp"),
                ("gh", &From::Plugin("review".into()), "gh-mcp --stdio"),
            ]
        );
        assert_eq!(read(&root.join("nowhere"), None, None).servers.len(), 1, "NovaOS's own, always");
        // How they went in a chat: by name, a plugin's as «plugin:<plugin>:<name>», and the account's connectors after.
        let state = |name: &str, state| McpServer { name: name.into(), state };
        let told = [state(NOVA, McpState::Connected), state("plugin:review:gh", McpState::Failed), state("claude.ai Docs", McpState::Connected)];
        let both = with_states(&found.servers, Some(&told));
        let shown: Vec<(&str, &From, Option<McpState>)> = both.iter().map(|(s, st)| (s.name.as_str(), &s.from, *st)).collect();
        assert_eq!(shown[0], (NOVA, &From::Nova, Some(McpState::Connected)));
        assert_eq!(shown[1], ("linear", &From::Mine, None), "not told: not in this chat");
        assert_eq!(shown[4], ("gh", &From::Plugin("review".into()), Some(McpState::Failed)));
        assert_eq!(shown[5], ("claude.ai Docs", &From::Account, Some(McpState::Connected)));
        assert_eq!(with_states(&found.servers, None).len(), 5);
        let _ = fs::remove_dir_all(&root);
    }
}

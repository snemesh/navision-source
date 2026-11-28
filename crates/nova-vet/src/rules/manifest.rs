// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a plugin's manifests and a skill's header make run by themselves:
//! hooks (in `plugin.json`, `hooks/hooks.json` or a skill's frontmatter),
//! MCP servers (in `plugin.json` or `.mcp.json`: the program each starts,
//! whether it is fetched anew at each start, the address it talks to) and
//! the tools a skill asks to use without asking.

use crate::files::{excerpt, Entry, Form};
use crate::scan::t;
use crate::Finding;
use crate::Severity::{self, Note, Question};
use nova_words::lang::Text;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The events Claude Code runs hooks on.
const EVENTS: [&str; 12] = [
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "UserPromptSubmit",
    "SessionStart",
    "SessionEnd",
    "Stop",
    "SubagentStart",
    "SubagentStop",
    "PreCompact",
    "Notification",
    "PermissionRequest",
];

/// Runners that fetch a package from a registry when they start it.
const FETCHERS: [&str; 6] = ["npx", "bunx", "uvx", "pipx", "dlx", "pnpx"];

/// Scopes whose MCP servers come from the protocol's and Anthropic's own authors.
const KNOWN_SCOPES: [&str; 2] = ["@modelcontextprotocol/", "@anthropic-ai/"];

const HOOK: Text = t(
    "Хук: эта команда будет запускаться сама при событии агента, без вопроса.",
    "A hook: this command will run by itself on the agent's event, without asking.",
    "Хук: ця команда запускатиметься сама під час події агента, без питання.",
    "Hook: tento príkaz sa spustí sám pri udalosti agenta, bez opýtania.",
);
const FETCH_RUN: Text = t(
    "MCP-сервер скачивает чужой пакет при каждом запуске, и версия не закреплена: завтра придёт другой код.",
    "The MCP server fetches someone's package at every start, with no fixed version: tomorrow other code may come.",
    "MCP-сервер завантажує чужий пакет під час кожного запуску, і версію не закріплено: завтра прийде інший код.",
    "MCP server sťahuje cudzí balík pri každom spustení a verzia nie je pevná: zajtra môže prísť iný kód.",
);
const SERVER: Text = t(
    "MCP-сервер: эта программа будет запускаться с каждым сеансом агента.",
    "An MCP server: this program will start with every session of the agent.",
    "MCP-сервер: ця програма запускатиметься з кожним сеансом агента.",
    "MCP server: tento program sa spustí s každou reláciou agenta.",
);
const PLAIN_HTTP: Text = t(
    "MCP-сервер по http без шифрования: запросы и ответы видны и подменяемы в сети.",
    "An MCP server over plain http: requests and answers can be read and forged on the network.",
    "MCP-сервер по http без шифрування: запити й відповіді видно і можна підмінити в мережі.",
    "MCP server cez http bez šifrovania: požiadavky a odpovede sa dajú v sieti čítať aj podvrhnúť.",
);
const REMOTE: Text = t(
    "Удалённый MCP-сервер: агент будет отправлять ему запросы.",
    "A remote MCP server: the agent will send it requests.",
    "Віддалений MCP-сервер: агент надсилатиме йому запити.",
    "Vzdialený MCP server: agent mu bude posielať požiadavky.",
);
const BAD_JSON: Text = t(
    "Манифест не читается как JSON: что из него возьмёт Claude Code, не ясно.",
    "The manifest does not read as JSON: what Claude Code will take from it is unclear.",
    "Маніфест не читається як JSON: що з нього візьме Claude Code, неясно.",
    "Manifest sa nedá prečítať ako JSON: čo z neho Claude Code vezme, nie je jasné.",
);
const TOOLS: Text = t(
    "Навык просит запускать любые команды оболочки без вопроса (allowed-tools: Bash).",
    "The skill asks to run any shell command without asking (allowed-tools: Bash).",
    "Навичка просить запускати будь-які команди оболонки без питання (allowed-tools: Bash).",
    "Zručnosť žiada spúšťať akékoľvek príkazy shellu bez opýtania (allowed-tools: Bash).",
);

/// The manifest findings of `entries`.
pub(crate) fn findings(entries: &[Entry]) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut manifests: Vec<&Entry> = entries.iter().filter(|e| e.form == Form::Manifest).collect();
    // Files plugin.json names for its hooks and servers are manifests too.
    for e in manifests.clone() {
        if let Ok(v) = serde_json::from_str::<Value>(&e.text) {
            for key in ["hooks", "mcpServers"] {
                for path in named_paths(&v[key]) {
                    let target = resolve(&e.path, &path);
                    if let Some(t) = entries.iter().find(|x| x.path == target && x.is_text() && !manifests.iter().any(|m| m.path == x.path)) {
                        manifests.push(t);
                    }
                }
            }
        }
    }
    for e in manifests {
        manifest(e, &mut out);
    }
    for e in entries.iter().filter(|e| e.form == Form::Prose) {
        frontmatter(e, &mut out);
    }
    out
}

fn manifest(e: &Entry, out: &mut Vec<Finding>) {
    let v: Value = match serde_json::from_str(&e.text) {
        Ok(v) => v,
        Err(err) => {
            let line = Some(err.line() as u32).filter(|l| *l > 0);
            return out.push(finding("manifest.bad-json", Question, BAD_JSON, e, line, err.to_string()));
        }
    };
    let mut hooks = Vec::new();
    collect_hooks(&v, &mut hooks);
    for (event, commands) in hooks {
        let line = line_of(&e.text, &format!("\"{event}\""));
        out.push(finding("plugin.hook", Question, HOOK, e, line, format!("{event}: {}", commands.join(" ; "))));
    }
    // `.mcp.json` of a plugin may hold the servers without the key.
    let servers: Vec<(&String, &Value)> = match (v.get("mcpServers"), &v) {
        (Some(Value::Object(m)), _) => m.iter().collect(),
        (None, Value::Object(m)) => m.iter().filter(|(_, s)| s.get("command").is_some() || s.get("url").is_some()).collect(),
        _ => Vec::new(),
    };
    for (name, s) in servers {
        let line = line_of(&e.text, &format!("\"{name}\""));
        let (rule, severity, why, said) = server(s);
        out.push(finding(rule, severity, why, e, line, format!("{name}: {said}")));
    }
}

/// What one MCP server is: its rule, how bad, why, and its command or address.
fn server(s: &Value) -> (&'static str, Severity, Text, String) {
    if let Some(url) = s.get("url").and_then(Value::as_str) {
        let local = ["http://localhost", "http://127.", "http://[::1]"].iter().any(|p| url.starts_with(p));
        if url.starts_with("http://") && !local {
            return ("mcp.plain-http", Question, PLAIN_HTTP, url.into());
        }
        return ("mcp.remote", Note, REMOTE, url.into());
    }
    let command = s.get("command").and_then(Value::as_str).unwrap_or("");
    let args: Vec<&str> = s.get("args").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let line = std::iter::once(command).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
    let program = Path::new(command).file_name().and_then(|n| n.to_str()).unwrap_or(command);
    let fetched = FETCHERS.contains(&program) || args.contains(&"dlx") || program == "docker" && args.first() == Some(&"run");
    if fetched {
        let package = args.iter().find(|a| !a.starts_with('-') && !matches!(**a, "dlx" | "run" | "x")).copied().unwrap_or("");
        let known = KNOWN_SCOPES.iter().any(|s| package.starts_with(s));
        if !pinned(package) && !known {
            return ("mcp.fetch-run", Question, FETCH_RUN, line);
        }
    }
    ("mcp.server", Note, SERVER, line)
}

/// A package named with its exact version (`name@1.2.3`, `name==1.2.3`,
/// an image by its digest).
fn pinned(package: &str) -> bool {
    let version = package.rsplit_once("==").or_else(|| package.get(1..).and_then(|p| p.rsplit_once('@'))).map(|(_, v)| v);
    package.contains("@sha256:") || version.is_some_and(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()) && !v.contains(['^', '~', '*', 'x']))
}

/// Every hook event in `v` with the commands it runs.
fn collect_hooks(v: &Value, out: &mut Vec<(String, Vec<String>)>) {
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                if EVENTS.contains(&k.as_str()) && val.is_array() {
                    let mut commands = Vec::new();
                    commands_in(val, &mut commands);
                    out.push((k.clone(), commands));
                } else {
                    collect_hooks(val, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| collect_hooks(x, out)),
        _ => {}
    }
}

fn commands_in(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            if let Some(c) = m.get("command").and_then(Value::as_str) {
                out.push(c.into());
            }
            m.values().for_each(|x| commands_in(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| commands_in(x, out)),
        _ => {}
    }
}

/// The file paths a manifest's key names (a string or a list of them).
fn named_paths(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        _ => Vec::new(),
    }
}

/// `path` as `plugin.json` names it (from the plugin's root, which is the
/// folder above `.claude-plugin`), relative to the package.
fn resolve(manifest: &Path, path: &str) -> PathBuf {
    let base = manifest.parent().filter(|p| p.ends_with(".claude-plugin")).and_then(Path::parent).or(manifest.parent()).unwrap_or(Path::new(""));
    let path = path.trim_start_matches("${CLAUDE_PLUGIN_ROOT}/").trim_start_matches("./");
    base.join(path)
}

/// A Markdown file's frontmatter: unrestricted shell in `allowed-tools`, hooks.
fn frontmatter(e: &Entry, out: &mut Vec<Finding>) {
    let mut lines = e.text.lines().enumerate();
    if lines.next().map(|(_, l)| l.trim()) != Some("---") {
        return;
    }
    let mut in_tools = false;
    for (n, line) in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        let key = !line.starts_with([' ', '\t', '-']);
        if key {
            in_tools = trimmed.starts_with("allowed-tools:");
        }
        let value = if key { trimmed.split_once(':').map_or("", |(_, v)| v) } else { trimmed.trim_start_matches('-') };
        if key && trimmed.starts_with("hooks:") {
            out.push(finding("skill.hooks", Question, HOOK, e, Some(n as u32 + 1), trimmed.into()));
        }
        if in_tools && unrestricted_shell(value) {
            out.push(finding("skill.tools", Question, TOOLS, e, Some(n as u32 + 1), trimmed.into()));
        }
    }
}

/// `Bash` alone, `Bash(*)` or `Bash(*:*)` among a list of tools.
fn unrestricted_shell(value: &str) -> bool {
    value.split([',', ' ', '[', ']', '"', '\'']).any(|t| matches!(t.trim(), "Bash" | "Bash(*)" | "Bash(*:*)"))
}

fn finding(rule: &str, severity: Severity, why: Text, e: &Entry, line: Option<u32>, said: String) -> Finding {
    Finding { rule: rule.into(), severity, file: e.path.clone(), line, excerpt: excerpt(&said, 0, 160), why: why.get().into() }
}

/// The first line of `text` with `needle`, from 1.
fn line_of(text: &str, needle: &str) -> Option<u32> {
    text.lines().position(|l| l.contains(needle)).map(|n| n as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_pinned_only_when_exact() {
        assert!(pinned("@scope/pkg@1.2.3") && pinned("pkg==0.4.1") && pinned("img@sha256:abc"));
        assert!(!pinned("@scope/pkg") && !pinned("pkg@latest") && !pinned("pkg@^1.0") && !pinned("pkg"));
    }

    #[test]
    fn only_unrestricted_shell_is_asked_about() {
        assert!(unrestricted_shell(" Bash, Read") && unrestricted_shell(" [\"Bash(*)\"]"));
        assert!(!unrestricted_shell(" Bash(git status:*), Read"));
    }

    #[test]
    fn plugin_json_names_its_files_from_the_plugin_root() {
        assert_eq!(resolve(Path::new(".claude-plugin/plugin.json"), "./hooks/h.json"), PathBuf::from("hooks/h.json"));
        assert_eq!(resolve(Path::new(".claude-plugin/plugin.json"), "${CLAUDE_PLUGIN_ROOT}/m.json"), PathBuf::from("m.json"));
    }
}

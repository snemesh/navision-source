// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the Dispatcher of a folder can reach from outside — MCP servers, claude.ai connectors, Telegram — as the kit reads them.
//! Only statuses: no sign-in is started here. Blocking (the CLI, the disk): worker only.
use crate::kit::claude::{Cli, ClaudeKit, Places, Profile};
use crate::kit::connect::{protocol::Status as TgStatus, tg::Tg, Connector};
use crate::kit::read::{self, From, NOVA};
use crate::kit::servers::{add, list, rows, turn, Scope, Status};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// NovaOS's own tools (`dispatch` and `nova` of `nova-agentd`), always given.
    Builtin,
    /// A server the user wrote: for every folder (`User`), the project's `.mcp.json` (`Project`) or this folder only (`Local`).
    Mcp { scope: Option<Scope> },
    /// A server of an installed plugin, by the plugin's name.
    Plugin(String),
    /// A connector of the claude.ai account (signed in there, not here).
    ClaudeAi,
    /// Telegram through `tg`.
    Telegram,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State { Ready, NeedsLogin, NotSetUp, Approval, Failed(String), Unknown }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub name: String,
    pub kind: Kind,
    /// What it is and how it is, in plain words.
    pub detail: String,
    pub state: State,
    /// On for this folder (`None`: not something to turn here).
    pub here: Option<bool>,
    /// Whether Codex is given it too: its `config.toml` names it (`None`: not known).
    pub codex: Option<bool>,
    /// It looks like a knowledge base (by its name or address): the «Знания» tab points to it.
    pub knowledge_like: bool,
}

/// The CLI, `tg` and the Claude settings folder the Dispatcher runs on (stand-ins in tests).
pub struct Tools {
    pub cli: Arc<dyn ClaudeKit>,
    /// `None`: `tg` is not installed.
    pub tg: Option<Arc<dyn Connector>>,
    pub profile: Profile,
    /// Codex's `config.toml`.
    pub codex: PathBuf,
}

impl Tools {
    /// The real ones; `account`: the Claude subscription the Dispatcher runs on (`None`: the main one), as `nova-agentd` points it.
    pub fn real(account: Option<u32>) -> Tools {
        let codex_home = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
            .unwrap_or_else(|| nova_paths::xdg::home().join(".codex"));
        Tools { cli: Arc::new(Cli), tg: nova_agent::telegram::program().map(|_| Arc::new(Tg) as Arc<dyn Connector>),
            profile: Profile::pick(account, !nova_root::full::on(), &Places::here()), codex: codex_home.join("config.toml") }
    }
}

/// The connections the Dispatcher of `folder` gets (the home's when none): the CLI's own list, else what its files name.
pub fn list(folder: Option<&Path>, tools: &Tools) -> Result<Vec<Connection>, String> {
    let at = folder.map(Path::to_path_buf).unwrap_or_else(nova_paths::xdg::home);
    let json = read::json_of(&tools.profile.json).unwrap_or_default();
    let scopes = rows::scopes(&json, &read::json_of(&at.join(".mcp.json")).unwrap_or_default(), &at);
    let ran = tools.cli.run(&tools.profile, &at, &["mcp", "list"]);
    let listed = ran.ok.then(|| list::parse(&ran.out));
    let found = read::read(&at, Some(&tools.profile.home), Some(&tools.profile.json));
    let off = disabled(&json, &at);
    let codex = codex_servers(&tools.codex);
    let mut out = vec![Connection { name: "NovaOS".into(), kind: Kind::Builtin, state: State::Ready, here: None, codex: Some(true),
        detail: "Встроенные инструменты: задачи, журнал целей, проекты, рабочий стол. Есть всегда.".into(), knowledge_like: false }];
    for row in rows::rows(listed.as_deref(), &found.servers, &scopes, None).into_iter().filter(|r| r.name != NOVA && !r.stub()) {
        out.push(connection(&row, &off, folder.is_some(), codex.as_deref()));
    }
    if listed.is_none() {
        for c in out.iter_mut().filter(|c| c.kind != Kind::Builtin) { c.detail.push_str(" · состояние не проверено: claude не ответил"); }
    }
    if let Some(tg) = &tools.tg {
        let status = tg.status();
        match out.iter_mut().find(|c| is_tg(&c.name)) {
            Some(c) => { c.kind = Kind::Telegram; telegram(c, status); }
            None => {
                let mut c = Connection { name: "Telegram (tg)".into(), kind: Kind::Telegram, state: State::Unknown, here: None, codex: None,
                    detail: String::new(), knowledge_like: false };
                telegram(&mut c, status);
                c.detail.push_str(" · агентам не подключён как MCP-сервер");
                out.push(c);
            }
        }
    }
    Ok(out)
}

fn connection(row: &rows::Row, off: &[String], folder: bool, codex: Option<&[String]>) -> Connection {
    let (kind, what) = match &row.from {
        From::Account => (Kind::ClaudeAi, "Коннектор claude.ai: вход — в настройках claude.ai".to_string()),
        From::Plugin(p) => (Kind::Plugin(p.clone()), format!("Из плагина {p}")),
        _ => {
            let what = match row.scope {
                Some(Scope::User) => "MCP-сервер, ваш: во всех папках",
                Some(Scope::Project) => "MCP-сервер проекта (.mcp.json)",
                Some(Scope::Local) => "MCP-сервер только этой папки",
                None => "MCP-сервер",
            };
            (Kind::Mcp { scope: row.scope }, what.to_string())
        }
    };
    let state = match row.status {
        Some(Status::Connected) => State::Ready,
        Some(Status::NeedsAuth) => State::NeedsLogin,
        Some(Status::NotConfigured) => State::NotSetUp,
        Some(Status::Approval) => State::Approval,
        Some(Status::Failed) => State::Failed(row.issue.clone()),
        _ => State::Unknown,
    };
    let mut detail = what;
    if !row.how.is_empty() { detail = format!("{detail} · {}", row.how); }
    if !row.issue.is_empty() && !matches!(state, State::Failed(_)) { detail = format!("{detail} · {}", row.issue); }
    let disabled = row.status == Some(Status::Disabled) || off.contains(&row.name);
    let codex = codex.map(|names| names.iter().any(|n| n == &row.shown || n == &row.name));
    let codex = if kind == Kind::ClaudeAi { Some(false) } else { codex };
    Connection { name: row.shown.clone(), knowledge_like: knowledge_like(&row.shown, &row.how), kind, detail, state,
        here: folder.then_some(!disabled), codex }
}

fn telegram(c: &mut Connection, status: Result<TgStatus, String>) {
    match status {
        Ok(s) if s.error.is_some() => { c.state = State::Failed(s.error.unwrap_or_default()); c.detail = "Telegram: состояние не узнать".into(); }
        Ok(s) if s.session => {
            c.state = State::Ready;
            let who = s.user.map(|u| if u.username.is_empty() { u.name } else { format!("@{}", u.username) }).unwrap_or_default();
            c.detail = format!("Telegram через tg · вход есть {who} · отправка — только с вашего согласия").replace("  ", " ");
        }
        Ok(_) => { c.state = State::NeedsLogin; c.detail = "Telegram через tg · нет входа: подключите в «Настроить» Помощника".into(); }
        Err(why) => { c.state = State::Failed(why); c.detail = "Telegram через tg · программа не ответила".into(); }
    }
}

fn is_tg(name: &str) -> bool { name == "tg" || name == "telegram" }

/// The servers turned off for `folder` in the profile's `.claude.json` (`/mcp disable`).
fn disabled(json: &serde_json::Value, folder: &Path) -> Vec<String> {
    let project = &json["projects"][folder.to_string_lossy().as_ref()];
    ["disabledMcpServers", "disabledMcpjsonServers"].iter().flat_map(|k| project[*k].as_array().into_iter().flatten())
        .filter_map(|v| v.as_str().map(String::from)).collect()
}

/// The `[mcp_servers.<name>]` tables of Codex's `config.toml`; `None`: it cannot be read.
fn codex_servers(file: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(file).ok()?;
    Some(text.lines().filter_map(|l| {
        let name = l.trim().strip_prefix("[mcp_servers.")?.strip_suffix(']')?;
        let name = name.split('.').next()?.trim_matches('"');
        (!name.is_empty()).then(|| name.to_string())
    }).fold(Vec::new(), |mut all, n| { if !all.contains(&n) { all.push(n); } all }))
}

/// A knowledge base by its words: a guess for a hint only, never a decision.
fn knowledge_like(name: &str, how: &str) -> bool {
    let words = format!("{name} {how}").to_lowercase();
    let tokens: Vec<&str> = words.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).collect();
    tokens.iter().any(|t| matches!(*t, "kb" | "rag" | "wiki" | "docs"))
        || ["knowledge", "notion", "confluence", "obsidian", "база", "знани"].iter().any(|w| words.contains(w))
}

/// Turn server `name` on or off for `folder`, where Claude Code's `/mcp disable` writes it.
pub fn turn(folder: &Path, name: &str, on: bool, tools: &Tools) -> Result<(), String> {
    let mcp_json = read::json_of(&folder.join(".mcp.json")).is_some_and(|v| v["mcpServers"].get(name).is_some());
    turn::turn(&tools.profile.json, &folder.to_string_lossy(), name, on, mcp_json)
}

/// «Добавить MCP-сервер»: as the kit's form, by `claude mcp add`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AddForm {
    pub name: String,
    /// A command line, or an address.
    pub how: String,
    /// Variables (a command) or headers (an address), `KEY=value` each.
    pub env: String,
    pub sse: bool,
    /// `Project`: the folder's `.mcp.json`; `User`: every folder.
    pub scope: Scope,
}

pub fn add(folder: Option<&Path>, form: AddForm, tools: &Tools) -> Result<String, String> {
    let filled = add::Form { name: &form.name, how: &form.how, env: &form.env, sse: form.sse, scope: form.scope };
    let args = add::args(&filled).map_err(|w| crate::words::kit::server_form(w).to_string())?;
    if form.scope != Scope::User && folder.is_none() { return Err("Сервер для проекта добавляется, когда выбран проект.".into()); }
    let at = folder.map(Path::to_path_buf).unwrap_or_else(nova_paths::xdg::home);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = tools.cli.run(&tools.profile, &at, &args);
    if ran.ok { Ok(format!("Сервер «{}» добавлен. Диспетчер получит его при следующем запуске.", form.name.trim())) } else { Err(ran.why()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::claude::tests::Stand;
    use crate::kit::connect::{protocol::{Account, Step}, Flow};

    struct FakeTg(Result<TgStatus, String>);
    impl Connector for FakeTg {
        fn status(&self) -> Result<TgStatus, String> { self.0.clone() }
        fn start(&self, _: Box<dyn Fn(Step) + Send>) -> std::io::Result<Box<dyn Flow>> { Err(std::io::Error::other("never")) }
        fn disconnect(&self) -> Result<(), String> { Err("never".into()) }
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-dispatcher-conn-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn tools(d: &Path, cli: Arc<Stand>, tg: Option<TgStatus>) -> Tools {
        let profile = Profile { dir: Some(d.join("claude")), home: d.join("claude"), json: d.join("claude/.claude.json") };
        Tools { cli, tg: tg.map(|s| Arc::new(FakeTg(Ok(s))) as Arc<dyn Connector>), profile, codex: d.join("codex.toml") }
    }

    #[test]
    fn connections_are_the_clis_list_with_where_each_is_and_whether_it_is_on_here() {
        let d = tmp("list");
        let work = d.join("work");
        std::fs::create_dir_all(d.join("claude")).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let json = serde_json::json!({"mcpServers": {"tg": {"command": "tg", "args": ["mcp"]}},
            "projects": {work.to_string_lossy(): {"mcpServers": {"db": {"command": "pg"}}, "disabledMcpServers": ["db"]}}});
        std::fs::write(d.join("claude/.claude.json"), json.to_string()).unwrap();
        std::fs::write(d.join("codex.toml"), "model = \"x\"\n[mcp_servers.tg]\ncommand = \"tg\"\n[mcp_servers.tg.env]\n").unwrap();
        let cli = Arc::new(Stand::default()).says("mcp list", true, "claude.ai demo-knowledge: https://kb.example/mcp - ✔ Connected\n\
            tg: tg mcp - ✔ Connected\ndb: pg - ⊘ Disabled\nbroken: /x - ✘ Failed to connect — ENOENT\n");
        let status = TgStatus { session: true, user: Some(Account { username: "demo".into(), ..Default::default() }), ..Default::default() };
        let all = list(Some(&work), &tools(&d, cli.clone(), Some(status))).unwrap();
        let of = |n: &str| all.iter().find(|c| c.name == n).unwrap_or_else(|| panic!("{n}: {all:?}"));
        assert_eq!(of("NovaOS").kind, Kind::Builtin);
        let kb = of("claude.ai demo-knowledge");
        assert_eq!((&kb.kind, &kb.state, kb.knowledge_like, kb.codex), (&Kind::ClaudeAi, &State::Ready, true, Some(false)));
        let tg = of("tg");
        assert_eq!((&tg.kind, &tg.state, tg.codex), (&Kind::Telegram, &State::Ready, Some(true)));
        assert!(tg.detail.contains("@demo"), "{}", tg.detail);
        let db = of("db");
        assert_eq!((&db.kind, db.here, db.codex), (&Kind::Mcp { scope: Some(Scope::Local) }, Some(false), Some(false)));
        assert_eq!(of("broken").state, State::Failed("ENOENT".into()));
        assert_eq!(cli.asked(), ["mcp list"], "only a status: no sign-in is started");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn without_the_clis_answer_the_files_say_what_there_is_and_tg_without_a_server_is_still_shown() {
        let d = tmp("files");
        std::fs::create_dir_all(d.join("claude")).unwrap();
        std::fs::write(d.join("claude/.claude.json"), r#"{"mcpServers": {"notion": {"url": "https://mcp.notion.com/mcp"}}}"#).unwrap();
        let cli = Arc::new(Stand::default()).says("mcp list", false, "");
        let all = list(None, &tools(&d, cli, Some(TgStatus { app_keys: true, ..Default::default() }))).unwrap();
        let notion = all.iter().find(|c| c.name == "notion").unwrap();
        assert_eq!((&notion.state, notion.here, notion.knowledge_like, notion.codex), (&State::Unknown, None, true, None));
        let tg = all.iter().find(|c| c.kind == Kind::Telegram).unwrap();
        assert_eq!(tg.state, State::NeedsLogin);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_server_is_turned_for_the_folder_and_added_by_the_cli() {
        let d = tmp("turn");
        let work = d.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(d.join("claude")).unwrap();
        std::fs::write(d.join("claude/.claude.json"), "{}").unwrap();
        let cli = Arc::new(Stand::default()).says("mcp add", true, "");
        let t = tools(&d, cli.clone(), None);
        turn(&work, "kb", false, &t).unwrap();
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(d.join("claude/.claude.json")).unwrap()).unwrap();
        assert_eq!(v["projects"][work.to_string_lossy().as_ref()]["disabledMcpServers"], serde_json::json!(["kb"]));
        let form = AddForm { name: "kb".into(), how: "https://kb.example/mcp".into(), scope: Scope::User, ..Default::default() };
        assert!(add(None, form.clone(), &t).unwrap().contains("«kb»"));
        assert_eq!(cli.asked(), ["mcp add -s user -t http kb https://kb.example/mcp"]);
        assert!(add(None, AddForm { scope: Scope::Project, ..form }, &t).is_err(), "a project's server needs the project");
        assert!(add(None, AddForm::default(), &t).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn codex_tables_and_knowledge_words() {
        let d = tmp("codex");
        std::fs::write(d.join("c.toml"), "[mcp_servers.\"kb\"]\n[mcp_servers.kb.env]\n[other]\n").unwrap();
        assert_eq!(codex_servers(&d.join("c.toml")), Some(vec!["kb".to_string()]));
        assert_eq!(codex_servers(&d.join("none.toml")), None);
        assert!(knowledge_like("demo-knowledge", "") && knowledge_like("x", "https://wiki.local") && !knowledge_like("kbd-tool", "gmail"));
        let _ = std::fs::remove_dir_all(&d);
    }
}

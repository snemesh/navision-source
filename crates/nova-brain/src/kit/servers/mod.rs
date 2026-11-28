// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «MCP-серверы» of «Настроить», as Claude Code's `/mcp`: the servers are
//! what `claude mcp list` of the chat's profile lists in its folder (until
//! it answers, what the files name), with how each is in the shown chat
//! when one runs ([`rows`]); and what a person does about each is the
//! CLI's own way — sign in (`claude mcp login`, [`login`]), reconnect and
//! turn on or off in the running chat ([`crate::kit::chat`]) or, with none,
//! where the CLI keeps it ([`turn`]), add and remove (`claude mcp add|remove`,
//! [`add`]).
//!
//! `claude mcp list` connects to every server to say how it is (seconds):
//! it runs when the tab is shown and after a change, on a thread of its
//! own, never while the page is closed.

pub mod add;
pub mod list;
pub mod login;
pub mod rows;
pub(crate) mod turn;

pub use list::Status;
pub use rows::{Row, Scope};

use super::chat::McpControl;
use super::claude::{Cli, ClaudeKit};
use super::form::Field;
use super::plugins::Said;
use crate::BrainApp;
use list::Listed;
use login::{Heard, Login};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// A change to a server going on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Add,
    Remove,
    Turn(bool),
    Reconnect,
}

enum Msg {
    Listed { folder: String, listed: Result<Vec<Listed>, String>, scopes: Vec<(String, Scope)> },
    Login(Result<Login, String>),
    Heard(Heard),
    Done { act: Act, result: Result<(), String> },
}

/// A sign-in going on.
pub struct Signing {
    pub name: String,
    /// Its process, once started.
    login: Option<Login>,
    /// Where the browser was sent, once the CLI said.
    pub address: Option<String>,
    cancelled: bool,
}

/// The tab's state.
pub struct Servers {
    cli: Arc<dyn ClaudeKit>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    listed: Option<(String, Result<Vec<Listed>, String>)>,
    scopes: Vec<(String, Scope)>,
    listing: bool,
    /// The server being changed, and how.
    doing: Option<(String, Act)>,
    /// Asked of the running chat (its id): its answer is an entry of its transcript after this one.
    asked_after: Option<(u64, u64)>,
    signing: Option<Signing>,
    pub said: Option<Said>,
    /// «Добавить сервер» is open: its fields, SSE for an address, where it goes.
    pub adding: bool,
    pub sse: bool,
    pub scope: Scope,
    /// What «Удалить» was pressed on once: a second press removes it.
    pub armed: Option<String>,
    /// The profile to act on in place of the chat's (a test's own).
    pub pinned: Option<super::claude::Profile>,
}

impl Default for Servers {
    fn default() -> Self {
        Servers::with(Arc::new(Cli))
    }
}

impl Servers {
    pub fn with(cli: Arc<dyn ClaudeKit>) -> Self {
        let (tx, rx) = channel();
        let (listed, scopes, doing, signing, said) = (None, Vec::new(), None, None, None);
        let (adding, sse, scope, armed, pinned) = (false, false, Scope::default(), None, None);
        Servers { cli, tx, rx, listed, scopes, listing: false, doing, asked_after: None, signing, said, adding, sse, scope, armed, pinned }
    }

    /// The CLI is checking the servers.
    pub fn checking(&self) -> bool {
        self.listing
    }

    /// Why the CLI could not list them, if it could not.
    pub fn list_failed(&self) -> Option<&str> {
        self.listed.as_ref().and_then(|(_, l)| l.as_ref().err()).map(String::as_str)
    }

    /// The server being changed, and how.
    pub fn doing(&self) -> Option<(&str, Act)> {
        self.doing.as_ref().map(|(n, a)| (n.as_str(), *a))
    }

    /// The sign-in going on.
    pub fn signing(&self) -> Option<&Signing> {
        self.signing.as_ref()
    }

    /// What the CLI listed for `folder`, taken in as if it had just answered.
    pub fn listed_in(&mut self, folder: String, listed: Vec<Listed>) {
        self.listed = Some((folder, Ok(listed)));
    }

    /// The page closed: a sign-in in the browser goes on (its end is said
    /// when the page is back), the rest is read anew.
    pub(crate) fn close(&mut self) {
        self.listed = None;
        self.said = None;
        self.adding = false;
    }
}

impl BrainApp {
    /// The tab's servers, as last listed, with the shown chat's word over them.
    pub fn kit_servers(&self) -> Vec<Row> {
        let s = &self.projects.kit.servers;
        let folder = self.session_folder();
        let listed = s.listed.as_ref().filter(|(f, _)| *f == folder).and_then(|(_, l)| l.as_ref().ok()).map(Vec::as_slice);
        let files = self.kit().map(|f| f.servers.as_slice()).unwrap_or_default();
        rows::rows(listed, files, &s.scopes, self.kit_states())
    }

    /// Ask the CLI how the folder's servers are.
    pub(crate) fn list_servers(&mut self) {
        let (profile, folder) = (self.kit_profile(), self.session_folder());
        let s = &mut self.projects.kit.servers;
        if s.listing {
            return;
        }
        let (cli, tx, wake, profile, folder) = (s.cli.clone(), s.tx.clone(), self.wake.clone(), profile, folder);
        let spawned = nova_jobs::spawn("nova-brain-mcp-list", wake, move || {
            let at = PathBuf::from(&folder);
            let json = super::read::json_of(&profile.json).unwrap_or_default();
            let scopes = rows::scopes(&json, &super::read::json_of(&at.join(".mcp.json")).unwrap_or_default(), &at);
            let ran = cli.run(&profile, &at, &["mcp", "list"]);
            let listed = if ran.ok { Ok(list::parse(&ran.out)) } else { Err(ran.why()) };
            let _ = tx.send(Msg::Listed { folder, listed, scopes });
        });
        match spawned {
            Ok(_) => self.projects.kit.servers.listing = true,
            Err(err) => tracing::warn!(%err, "cannot ask Claude Code for its MCP servers"),
        }
    }

    /// «Проверить»: the CLI checks them all again.
    pub fn kit_servers_check(&mut self) {
        self.projects.kit.servers.said = None;
        self.list_servers();
    }

    /// «Войти»: Claude Code's own sign-in to server `name`, in the browser.
    pub fn server_login(&mut self, name: &str) {
        let (profile, folder) = (self.kit_profile(), self.session_folder());
        let s = &mut self.projects.kit.servers;
        if s.signing.is_some() {
            return;
        }
        let (tx, wake, profile, folder) = (s.tx.clone(), self.wake.clone(), profile, folder);
        s.signing = Some(Signing { name: name.to_string(), login: None, address: None, cancelled: false });
        s.said = None;
        let name = name.to_string();
        // A job until the CLI runs; then what it says is news, and only its
        // first word (the address the browser went to, or its end) is waited
        // for: the person may take as long as they like after it.
        let spawned = nova_jobs::spawn("nova-brain-mcp-login-start", wake.clone(), move || {
            let started = (|| {
                let c = Cli::command(&profile, &PathBuf::from(&folder), &["mcp", "login", &name]);
                let mut c = c.ok_or_else(|| crate::words::kit::no_claude().to_string())?;
                let opener = login::opener().map_err(|e| e.to_string())?;
                let path = std::env::var_os("PATH").unwrap_or_default();
                c.env("PATH", std::env::join_paths(std::iter::once(opener).chain(std::env::split_paths(&path))).map_err(|e| e.to_string())?);
                let (tx, news) = (tx.clone(), wake.clone());
                let heard = nova_jobs::first_word(&wake, move |h| {
                    let _ = tx.send(Msg::Heard(h));
                    news();
                });
                Login::start(&name, c, heard).map_err(|e| e.to_string())
            })();
            let _ = tx.send(Msg::Login(started));
        });
        if let Err(err) = spawned {
            self.projects.kit.servers.signing = None;
            self.projects.kit.servers.said = Some(Said { ok: false, text: err.to_string() });
        }
    }

    /// «Отменить» the sign-in.
    pub fn server_login_cancel(&mut self) {
        let wake = self.wake.clone();
        if let Some(s) = &mut self.projects.kit.servers.signing {
            s.cancelled = true;
            if let Some(l) = &s.login {
                // Its end, which follows, is this press's answer.
                l.cancel(Some(nova_jobs::Job::start(&wake)));
            }
        }
    }

    /// «Переподключить»: in the running chat, else the check again.
    pub fn server_reconnect(&mut self, name: &str) {
        if self.projects.kit.servers.doing.is_some() {
            return;
        }
        if !self.ask_chat(name, McpControl::Reconnect) {
            self.list_servers();
        }
    }

    /// Ask the running chat to do `control` with `name`; false when there is none.
    fn ask_chat(&mut self, name: &str, control: McpControl) -> bool {
        let last = self.transcript.last().map(|e| e.seq);
        let act = match control {
            McpControl::Reconnect => Act::Reconnect,
            McpControl::Turn(on) => Act::Turn(on),
        };
        if !self.mcp_control(name, control) {
            return false;
        }
        let chat = self.current.unwrap_or_default();
        let s = &mut self.projects.kit.servers;
        (s.doing, s.asked_after, s.said) = (Some((name.to_string(), act)), Some((chat, last.unwrap_or(0))), None);
        true
    }

    /// The running chat's answer to what was asked of it: `Some(error)` once it came.
    /// Its answer to what was asked of it: `Some(error)` once it came — its
    /// `McpDone`, else the servers' states it tells after — or once the chat
    /// shown is another (what it says is not this page's to wait for).
    fn chat_answer(&self) -> Option<Option<String>> {
        let (name, (chat, after)) = (&self.projects.kit.servers.doing.as_ref()?.0, self.projects.kit.servers.asked_after?);
        if self.current != Some(chat) {
            return Some(None);
        }
        let mut states = false;
        let done = self.transcript.iter().rev().take_while(|e| e.seq > after).find_map(|e| match &e.item {
            crate::Item::Agent { event: crate::Event::McpDone { server, error, .. } } if server == name => Some(error.clone()),
            crate::Item::Agent { event: crate::Event::Mcp { .. } } => {
                states = true;
                None
            }
            _ => None,
        });
        done.or(states.then_some(None))
    }

    /// Server `name` on or off: in the running chat (which keeps it), else in the profile's file.
    pub fn server_turn(&mut self, name: &str, on: bool) {
        if self.projects.kit.servers.doing.is_some() {
            return;
        }
        if self.ask_chat(name, McpControl::Turn(on)) {
            return;
        }
        self.projects.kit.servers.doing = Some((name.to_string(), Act::Turn(on)));
        let mcp_json = self.kit_servers().iter().any(|r| r.name == name && r.scope == Some(Scope::Project));
        let (json, folder) = (self.kit_profile().json, self.session_folder());
        let name = name.to_string();
        self.server_job(Act::Turn(on), move |_| turn::turn(&json, &folder, &name, on, mcp_json));
    }

    /// «Удалить» a server the user wrote, from where it is written.
    pub fn server_remove(&mut self, name: &str) {
        let Some(scope) = self.kit_servers().into_iter().find(|r| r.name == name).and_then(|r| r.scope) else { return };
        if self.projects.kit.servers.doing.is_some() {
            return;
        }
        self.projects.kit.servers.doing = Some((name.to_string(), Act::Remove));
        let args = add::remove(name, scope);
        self.server_cli(Act::Remove, args);
    }

    /// «Добавить» the server of the form.
    pub fn server_add(&mut self) {
        let form = &self.projects.kit.form;
        let s = &self.projects.kit.servers;
        let (name, how, env) = (form.text(Field::ServerName), form.text(Field::ServerHow), form.text(Field::ServerEnv));
        let filled = add::Form { name, how, env, sse: s.sse, scope: s.scope };
        let args = match add::args(&filled) {
            Ok(args) => args,
            Err(wrong) => {
                self.projects.kit.servers.said = Some(Said { ok: false, text: crate::words::kit::server_form(wrong).into() });
                return;
            }
        };
        if s.doing.is_some() {
            return;
        }
        self.projects.kit.servers.doing = Some((filled.name.trim().to_string(), Act::Add));
        self.server_cli(Act::Add, args);
    }

    fn server_cli(&mut self, act: Act, args: Vec<String>) {
        self.server_job(act, move |(cli, profile, folder): (Arc<dyn ClaudeKit>, _, String)| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let ran = cli.run(&profile, &PathBuf::from(folder), &args);
            if ran.ok { Ok(()) } else { Err(ran.why()) }
        });
    }

    /// Run `job` on a thread; its end is told as `act`'s.
    fn server_job(&mut self, act: Act, job: impl FnOnce((Arc<dyn ClaudeKit>, super::claude::Profile, String)) -> Result<(), String> + Send + 'static) {
        let (profile, folder) = (self.kit_profile(), self.session_folder());
        let s = &mut self.projects.kit.servers;
        let (cli, tx, wake, profile, folder) = (s.cli.clone(), s.tx.clone(), self.wake.clone(), profile, folder);
        s.said = None;
        let spawned = nova_jobs::spawn("nova-brain-mcp-change", wake, move || {
            let _ = tx.send(Msg::Done { act, result: job((cli, profile, folder)) });
        });
        if let Err(err) = spawned {
            self.projects.kit.servers.doing = None;
            self.projects.kit.servers.said = Some(Said { ok: false, text: err.to_string() });
        }
    }

    /// Take in what came; true when something did.
    pub(crate) fn take_servers(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.projects.kit.servers.rx.try_recv() {
            changed = true;
            self.took_servers(msg);
        }
        if let Some(error) = self.chat_answer() {
            let s = &mut self.projects.kit.servers;
            (s.doing, s.asked_after) = (None, None);
            s.said = error.map(|e| Said { ok: false, text: crate::words::kit::chat_refused(&e) });
            changed = true;
        }
        changed
    }

    fn took_servers(&mut self, msg: Msg) {
        let s = &mut self.projects.kit.servers;
        match msg {
            Msg::Listed { folder, listed, scopes } => {
                s.listing = false;
                s.listed = Some((folder, listed));
                s.scopes = scopes;
            }
            Msg::Login(Err(why)) => {
                s.signing = None;
                s.said = Some(Said { ok: false, text: why });
            }
            Msg::Login(Ok(login)) => match &mut s.signing {
                // Cancelled before it started: it ends now.
                Some(signing) if signing.cancelled => {
                    login.cancel(Some(nova_jobs::Job::start(&self.wake)));
                    signing.login = Some(login);
                }
                Some(signing) => signing.login = Some(login),
                None => login.cancel(None),
            },
            Msg::Heard(Heard::Address(at)) => {
                if let Some(signing) = &mut s.signing {
                    signing.address = Some(at);
                }
            }
            Msg::Heard(Heard::End { ok, said }) => {
                let Some(signing) = s.signing.take() else { return };
                let words = crate::words::kit::signed_in(&signing.name, ok, signing.cancelled, &said);
                s.said = Some(Said { ok, text: words });
                if ok {
                    // The running chat connects again with what was signed into.
                    self.ask_chat(&signing.name, McpControl::Reconnect);
                    self.list_servers();
                }
            }
            Msg::Done { act, result } => {
                s.doing = None;
                let ok = result.is_ok();
                s.said = result.err().map(|text| Said { ok: false, text });
                if ok && act == Act::Add {
                    s.adding = false;
                    for f in [Field::ServerName, Field::ServerHow, Field::ServerEnv] {
                        self.projects.kit.form.clear(f);
                    }
                }
                if self.projects.kit.open {
                    self.list_servers();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

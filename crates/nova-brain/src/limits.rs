// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The subscription limits the header meters: one per account, as the
//! service last heard them from any of its chats ([`AccountLimits`]), so
//! every chat — a new one too — shows the limits of the account it runs
//! on, not only a chat whose agent happened to tell them. The account is
//! the one of the chat's login ([`BrainApp::who_login`]): a CLI with
//! subscriptions of its own is on several accounts at once, each current.
//! Limits whose window has started over are not shown: what they say is
//! no longer so. A chat on an LLM profile has no subscription to meter.
//!
//! What a chat's CLI tells in a turn is one window of them; every window is
//! read from the provider through the service ([`Refresh`]) when the
//! limits popover opens or «Обновить» is pressed, and when a chat is
//! opened on limits read over [`FRESH_MS`] ago — on a thread of its own,
//! the answer waking the window. Nothing reads them by itself.

use crate::{BrainApp, Limits, Provider};
use nova_agent::{
    client::Client,
    wire::{AccountLimits, Message, Request},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{channel, Receiver, TryRecvError},
};

impl BrainApp {
    /// The limits of the account the shown chat (or the new one) runs on,
    /// unless they are stale; `now`: Unix seconds.
    pub fn limit(&self, now: i64) -> Option<&AccountLimits> {
        if self.on_profile() {
            return None;
        }
        self.accounts_now().find(|l| !l.stale(now))
    }

    /// The accounts the shown chat (or the new one) runs on, as the
    /// service told them: its login's (any current one of its CLI from an
    /// older service).
    pub(crate) fn accounts_now(&self) -> impl Iterator<Item = &AccountLimits> {
        let provider = self.menu_provider();
        let login = self.who_login();
        self.limits.iter().filter(move |l| l.runs(provider, login))
    }

    /// The shown chat's agent told its limits: news of the account its
    /// login is on, until the service's next list says the same. Older
    /// news (a journal read back) does not undo newer.
    pub(crate) fn heard_limits(&mut self, limits: &Limits, now_ms: i64) {
        if self.on_profile() {
            return;
        }
        let provider = self.menu_provider();
        let login = self.who_login();
        match self.limits.iter_mut().find(|l| l.runs(provider, login)) {
            Some(known) if known.seen > now_ms => {}
            Some(known) => known.hear(limits.clone(), now_ms),
            None => {
                let mut told = AccountLimits { current: true, logins: vec![login], ..AccountLimits::new(provider, String::new()) };
                told.hear(limits.clone(), now_ms);
                self.limits.push(told);
            }
        }
    }

    /// The limits of the account the shown chat (or the new one) runs on,
    /// their windows started over or not (the menu shows each).
    pub fn account_limits(&self) -> Option<&AccountLimits> {
        if self.on_profile() {
            return None;
        }
        self.accounts_now().next()
    }

    /// The login the shown chat (or the new one) runs on; `None` on an LLM profile.
    fn limits_login(&self) -> Option<Login> {
        let provider = self.menu_provider();
        (!self.on_profile()).then(|| (provider, self.who_login()))
    }

    /// Read the limits of the shown chat's login from its provider now
    /// (the popover opened, «Обновить»); a read of it under way is waited for.
    pub fn refresh_limits(&mut self) {
        let Some(login) = self.limits_login() else { return };
        let r = &mut self.refresh;
        if r.asking.as_ref().is_some_and(|(l, _)| *l == login) {
            return;
        }
        let (tx, rx) = channel();
        let (socket, wake) = (r.socket.clone(), self.wake.clone());
        let request = Request::RefreshLimits { provider: login.0, account: login.1 };
        let spawned = nova_jobs::spawn("nova-brain-limits", wake, move || {
            // The service's error comes as the request's (`Client::request`).
            let answer = Client::connect(&socket, None).and_then(|(mut client, _)| client.request(&request));
            let read = answer.map_err(|e| refused(e.to_string())).and_then(|m| match m {
                Message::Usage { limits } => Ok(*limits),
                other => Err(format!("unexpected reply: {other:?}")),
            });
            let _ = tx.send(read);
        });
        match spawned {
            Ok(_) => (r.asking, r.error) = (Some((login, rx)), None),
            Err(err) => r.error = Some((login, err.to_string())),
        }
    }

    /// A chat was opened, or the window got the list: limits of its
    /// login read longer than [`FRESH_MS`] ago (or never) are read again,
    /// once in that time even when the read fails. Never by a timer.
    pub(crate) fn freshen_limits(&mut self, now_ms: i64) {
        let Some(login) = self.limits_login() else { return };
        let read = self.accounts_now().map(|l| l.fetched).max().unwrap_or(0);
        let tried = self.refresh.tried.get(&login).copied().unwrap_or(0);
        if now_ms - read.max(tried) >= FRESH_MS {
            self.refresh.tried.insert(login, now_ms);
            self.refresh_limits();
        }
    }

    /// The read of the shown chat's limits is under way.
    pub fn limits_reading(&self) -> bool {
        self.limits_login().is_some_and(|login| self.refresh.asking.as_ref().is_some_and(|(l, _)| *l == login))
    }

    /// Why the last read of the shown chat's limits gave nothing.
    pub fn limits_error(&self) -> Option<&str> {
        let login = self.limits_login()?;
        self.refresh.error.as_ref().filter(|(l, _)| *l == login).map(|(_, e)| e.as_str())
    }

    /// The read's answer, if it came; true when one did.
    pub(crate) fn take_refresh(&mut self) -> bool {
        let Some((login, rx)) = &self.refresh.asking else { return false };
        let read = match rx.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(crate::words::chat::link_lost().into()),
        };
        let login = *login;
        self.refresh.asking = None;
        match read {
            Ok(told) => match self.limits.iter_mut().find(|l| l.provider == told.provider && l.account == told.account) {
                Some(known) => *known = told,
                None => self.limits.push(told),
            },
            Err(err) => self.refresh.error = Some((login, err)),
        }
        true
    }
}

/// How old read limits may be when a chat is opened before they are read
/// again: a few turns' worth of use. Only an event (a chat opened, the
/// list come) checks it: nothing ticks for it.
pub const FRESH_MS: i64 = 10 * 60 * 1000;

pub use nova_agent::usage::window::{minutes, order};

/// Why the service did not read the limits, as the menu says it: an older
/// service does not know the request, and restarting is what helps.
/// Past [`SAID_CHARS`] it is cut: the menu has room for a few lines.
fn refused(message: String) -> String {
    if message.contains("unknown variant") {
        return crate::words::tidy::old_service().into();
    }
    match message.char_indices().nth(SAID_CHARS) {
        Some((at, _)) => format!("{}…", &message[..at]),
        None => message,
    }
}

/// The most of an error the menu says: three lines of it.
const SAID_CHARS: usize = 160;

/// The wall clock in Unix ms, as [`AccountLimits::fetched`] counts it.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// A CLI's login: its CLI and its subscription of its own (`None`: the user's).
type Login = (Provider, Option<u32>);

/// The reads of the limits from the providers ([`Request::RefreshLimits`]).
#[derive(Debug, Default)]
pub struct Refresh {
    socket: PathBuf,
    /// The read under way: whose, and where its answer comes.
    asking: Option<(Login, Receiver<Result<AccountLimits, String>>)>,
    /// Why the last read gave nothing, and of whose limits.
    error: Option<(Login, String)>,
    /// When each login was last read by itself ([`BrainApp::freshen_limits`]).
    tried: HashMap<Login, i64>,
}

impl Refresh {
    pub fn new(socket: PathBuf) -> Self {
        Refresh { socket, ..Refresh::default() }
    }
}

/// The account as the header names it: the name of its e-mail
/// («max · account@example.org» → «account»), else as told.
pub fn short(account: &str) -> &str {
    let last = account.rsplit(" · ").next().unwrap_or(account);
    last.split('@').next().unwrap_or(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat, Provider};

    fn told(provider: Provider, account: &str, used: f32, resets_at: Option<i64>, current: bool) -> AccountLimits {
        AccountLimits { provider, account: account.into(), limits: Limits { used_percent: used, resets_at, window: "seven_day".into() }, seen: 0, current, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 }
    }

    #[test]
    fn a_chat_shows_its_accounts_limits_until_they_start_over() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-limits-test.sock".into(), chat, std::sync::Arc::new(|| {}));
        a.limits = vec![
            told(Provider::CLAUDE, "max · old@x.org", 99.0, None, false),
            told(Provider::CLAUDE, "max · me@x.org", 37.0, Some(2_000), true),
            told(Provider::CODEX, "ChatGPT", 10.0, None, true),
        ];
        assert_eq!(a.limit(1_000).map(|l| l.account.as_str()), Some("max · me@x.org"), "the account signed in now, in a new chat too");
        assert_eq!(a.limit(2_000), None, "its window started over: the number is no longer so");
        let fresh = Limits { used_percent: 5.0, resets_at: Some(9_000), window: "seven_day:Fable".into() };
        a.heard_limits(&fresh, 7);
        assert_eq!(a.limit(2_000).map(|l| (l.shown(2_000).unwrap().used_percent, l.seen)), Some((5.0, 7)), "news from the chat counts at once");
        assert_eq!((short("max · account@example.org"), short("ChatGPT")), ("account", "ChatGPT"));
        a.heard_limits(&Limits { used_percent: 99.0, ..fresh }, 3);
        assert_eq!(a.limit(2_000).and_then(|l| l.shown(2_000)).map(|l| l.used_percent), Some(5.0), "older news, read back from the journal, does not undo newer");
    }

    #[test]
    fn an_older_service_is_told_apart_from_a_failed_read() {
        let old = "bad request: unknown variant `refresh_limits`, expected one of `list`";
        assert!(refused(old.into()).starts_with("Служба старше окна"));
        assert_eq!(refused("Claude не сообщил лимиты".into()), "Claude не сообщил лимиты");
        assert_eq!(refused("я".repeat(500)).chars().count(), SAID_CHARS + 1, "a long one is cut");
    }

    /// The service's refusal comes as the request's error: it is said in
    /// the menu's words, not the service's (a stand showed the whole list
    /// of an older service's requests, and the menu lost «Обновить»).
    #[test]
    fn a_refused_read_is_said_in_words() {
        use std::io::{BufRead, Write};
        let dir = std::env::temp_dir().join(format!("nova-brain-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let _ = std::fs::remove_file(&socket);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut asked = String::new();
            std::io::BufReader::new(stream.try_clone().unwrap()).read_line(&mut asked).unwrap();
            let refusal = r#"{"kind":"error","message":"bad request: unknown variant `refresh_limits`, expected one of `list`, `create`"}"#;
            writeln!(&stream, "{refusal}").unwrap();
            asked
        });
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-limits-refused.sock".into(), chat, std::sync::Arc::new(|| {}));
        a.refresh = Refresh::new(socket);
        a.refresh_limits();
        assert!(a.limits_reading());
        let asked = server.join().unwrap();
        assert!(asked.contains(r#""op":"refresh_limits""#), "{asked}");
        nova_jobs::rest(&a.wake);
        assert!(a.take_refresh(), "no answer taken");
        assert!(!a.limits_reading());
        assert!(a.limits_error().is_some_and(|e| e.starts_with("Служба старше окна")), "{:?}", a.limits_error());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Two subscriptions of Claude signed in at once, each on its own
    /// account: a chat shows its login's, and its news stay there.
    #[test]
    fn a_chat_shows_the_limits_of_its_logins_account() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-limits-login.sock".into(), chat, std::sync::Arc::new(|| {}));
        let on = |account, used, login| AccountLimits { logins: vec![login], ..told(Provider::CLAUDE, account, used, None, true) };
        a.limits = vec![on("max · own@x.org", 64.0, None), on("max · work@x.org", 0.0, Some(1))];
        a.new_login = Some(Some(1));
        assert_eq!(a.limit(0).map(|l| l.account.as_str()), Some("max · work@x.org"), "a new chat on subscription 1");
        let session = |id, account| crate::SessionInfo { goal: None, talk: false, remote: None, account, id, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None,
            profile: None, title: String::new(), state: crate::State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None,
            project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![session(1, Some(1)), session(2, None)];
        a.current = Some(1);
        assert_eq!(a.limit(0).map(|l| l.limits.used_percent), Some(0.0), "the chat on subscription 1: its account's, not the first current one");
        a.heard_limits(&Limits { used_percent: 3.0, resets_at: None, window: "seven_day".into() }, 5);
        a.current = Some(2);
        assert_eq!(a.limit(0).map(|l| (l.account.as_str(), l.limits.used_percent)), Some(("max · own@x.org", 64.0)), "the other login's untouched");
        a.heard_limits(&Limits { used_percent: 65.0, resets_at: None, window: "seven_day".into() }, 6);
        a.current = Some(1);
        assert_eq!(a.limit(0).map(|l| l.limits.used_percent), Some(3.0), "and the other way round");
    }
}

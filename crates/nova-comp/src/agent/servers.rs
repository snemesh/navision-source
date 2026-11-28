// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Settings → Помощник shows of the user's own model servers (LLM
//! profiles): each one's name, address and model, and how it is doing —
//! the same look «Серверы моделей» in the Помощник window takes
//! ([`nova_agent::probe::saved`]). Reading the profiles, the keyring
//! (`secret-tool`) and asking each server happen on a thread when the
//! section is shown; the list comes back first, then how each is doing.
//! While it is shown, the profiles' file is followed (inotify,
//! [`nova_watch`]): a server saved in the Помощник window is looked at
//! again at once. Nothing runs while the section is not shown.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_agent::{probe, profiles::Profiles};
use nova_settings::ServerRow;
use smithay::reexports::calloop::RegistrationToken;
use std::sync::mpsc;

#[derive(Default)]
pub struct Servers {
    rows: Vec<ServerRow>,
    rx: Option<mpsc::Receiver<Vec<ServerRow>>>,
    token: Option<RegistrationToken>,
    /// The profiles' file followed while the section is shown.
    follow: Option<Follow>,
    /// The file changed while a look was under way: look again after it.
    again: bool,
}

struct Follow {
    _watcher: nova_watch::Watcher,
    rx: mpsc::Receiver<()>,
    token: Option<RegistrationToken>,
}

/// «192.0.2.29:8080 · deepseek-v4.1-flash»: the address without its
/// scheme, and the model.
fn sub(base_url: &str, model: Option<&str>) -> String {
    let address = base_url.split_once("://").map_or(base_url, |(_, rest)| rest).trim_end_matches('/');
    match model {
        Some(m) if !m.is_empty() => format!("{address} · {m}"),
        _ => address.to_string(),
    }
}

/// The rows of `profiles`, each looked at through `fetch`; `first` gets
/// the list before anything is asked.
fn read(profiles: &Profiles, fetch: &dyn probe::Fetch, first: &dyn Fn(Vec<ServerRow>)) -> Vec<ServerRow> {
    let list = match profiles.list() {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(%err, "the model servers are not read");
            return Vec::new();
        }
    };
    let row = |p: &nova_agent::profiles::Profile| {
        let (sub, cli) = (sub(&p.base_url, p.model.as_deref()), p.kind.provider().as_str().into());
        ServerRow { aliases: p.aliases.clone(), name: p.name.clone(), sub, ok: None, word: "Проверяю…".into(), cli, window: None, set: p.window }
    };
    let mut rows: Vec<ServerRow> = list.iter().map(row).collect();
    first(rows.clone());
    // One after another: a server may take one request at a time.
    for row in &mut rows {
        // The key is read once: the look and the window ask with it ([`probe::saved`] reads it the same way).
        let endpoint = match profiles.endpoint(&row.name) {
            Ok(e) => Ok(e),
            Err(err) => match (profiles.key_len(&row.name), list.iter().find(|p| p.name == row.name)) {
                (Ok(None), Some(p)) => {
                    Ok(nova_agent::Endpoint { window: p.window, kind: p.kind, base_url: p.base_url.clone(), model: p.model.clone(), key: None })
                }
                _ => Err(err),
            },
        };
        let Ok(endpoint) = endpoint else {
            (row.ok, row.word) = (Some(false), "Не проверить".into());
            continue;
        };
        let p = probe::probe(&endpoint, fetch);
        (row.ok, row.word) = (Some(p.ok()), p.word().into());
        // The window its model holds, for Контекст ([`nova_agent::window::server`]).
        if p.ok() {
            row.window = nova_agent::window::server::served(&endpoint, fetch).map(|s| s.tokens);
        }
    }
    rows
}

impl Servers {
    pub fn rows(&self) -> &[ServerRow] {
        &self.rows
    }
}

impl NovaState {
    /// Settings → Помощник shown: look at the servers and follow the
    /// profiles' file until [`Self::leave_servers`].
    pub fn show_servers(&mut self) {
        self.look_servers();
        if self.servers.follow.is_some() {
            return;
        }
        let (wake, token) = self.loop_waker("servers file");
        let (tx, rx) = mpsc::channel();
        let watcher = nova_watch::Watcher::new(move |_| {
            let _ = tx.send(());
            wake();
        });
        match watcher {
            Ok(w) => {
                use nova_watch::Watch;
                w.watch(vec![nova_watch::Target::file(nova_agent::profiles::default_path())]);
                self.servers.follow = Some(Follow { _watcher: w, rx, token });
            }
            Err(err) => {
                tracing::warn!(%err, "the model servers' file is not followed: a change shows when the section is shown again");
                if let Some(token) = token {
                    self.loop_handle.remove(token);
                }
            }
        }
    }

    /// Settings → Помощник gone: the file is no longer followed.
    pub fn leave_servers(&mut self) {
        if let Some(f) = self.servers.follow.take() {
            if let Some(token) = f.token {
                self.loop_handle.remove(token);
            }
        }
        self.servers.again = false;
    }

    /// Look at the model servers again.
    fn look_servers(&mut self) {
        if self.servers.rx.is_some() {
            self.servers.again = true;
            return;
        }
        let (wake, token) = self.loop_waker("servers");
        let (tx, rx) = mpsc::channel();
        let spawned = nova_panic::spawn("nova-servers", move || {
            let first = |rows| {
                let _ = tx.send(rows);
                wake();
            };
            let rows = read(&Profiles::user(), &probe::Curl, &first);
            first(rows);
        });
        if spawned.is_err() {
            if let Some(token) = token {
                self.loop_handle.remove(token);
            }
            return;
        }
        self.servers.rx = Some(rx);
        self.servers.token = token;
    }

    /// Take in what the thread found, and look again when the file changed.
    pub fn servers_tick(&mut self) {
        if self.servers.follow.as_ref().is_some_and(|f| f.rx.try_iter().count() > 0) {
            self.look_servers();
        }
        let Some(rx) = &self.servers.rx else { return };
        let (mut done, mut got) = (false, false);
        loop {
            match rx.try_recv() {
                Ok(rows) => {
                    self.servers.rows = rows;
                    got = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if done {
            self.servers.rx = None;
            if let Some(token) = self.servers.token.take() {
                self.loop_handle.remove(token);
            }
            if std::mem::take(&mut self.servers.again) && self.servers.follow.is_some() {
                self.look_servers();
            }
        }
        if got {
            self.frame.redraw(Redraw::Agents);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{
        probe::Reply,
        profiles::{MemoryKeyring, Profile, Runner},
        ApiKind,
    };
    use std::{cell::RefCell, sync::Arc, time::Duration};

    struct Server;
    impl probe::Fetch for Server {
        fn get(&self, _: &str, _: ApiKind, key: Option<&str>) -> Reply {
            let status = if key == Some("good") { 200 } else { 401 };
            Reply { status: Some(status), body: r#"{"data":[{"id":"m"}]}"#.into(), error: None, took: Duration::ZERO }
        }
    }

    #[test]
    fn the_list_comes_first_then_how_each_server_is_doing() {
        let dir = std::env::temp_dir().join(format!("nova-comp-servers-{}", std::process::id()));
        let profiles = Profiles::new(dir.join("p.json"), Arc::new(MemoryKeyring::default()));
        let p = |name: &str| Profile { aliases: Vec::new(), window: None, name: name.into(), kind: ApiKind::Anthropic, base_url: "http://192.0.2.29:8080/".into(), model: Some("m".into()), runner: Runner::default() };
        profiles.save(p("Local agent"), Some("test"), None).unwrap();
        profiles.save(p("Работает"), Some("good"), None).unwrap();
        let firsts = RefCell::new(Vec::new());
        let rows = read(&profiles, &Server, &|rows| firsts.borrow_mut().push(rows));
        assert_eq!(firsts.borrow()[0][0].word, "Проверяю…", "names before answers");
        assert_eq!(rows[0].sub, "192.0.2.29:8080 · m");
        assert_eq!((rows[0].ok, rows[0].word.as_str()), (Some(false), "Ключ не принят"));
        assert_eq!((rows[1].ok, rows[1].word.as_str()), (Some(true), "Работает"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

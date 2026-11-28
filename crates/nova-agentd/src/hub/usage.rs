// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The limits of a login read from its provider when the window asks
//! ([`Request::RefreshLimits`]: the limits popover opened, «Обновить»,
//! a chat opened on limits read long ago). The provider is asked on a
//! thread of its own ([`nova_agent::usage::UsageSource`], over the network
//! or through the CLI), never on the actor; what it said comes back as
//! [`Msg::Usage`] and is kept with the limits heard from chats
//! ([`super::limits`]), so the followers hear it and `limits.json` keeps it.
//! A login already being read is not asked twice: the second window waits
//! for the same answer. Nothing is read unless a window asks.
//!
//! [`Request::RefreshLimits`]: nova_agent::wire::Request::RefreshLimits

use super::{limits::account_key, Hub, Login};
use crate::actor::Msg;
use nova_agent::{
    usage::{Fetched, Live, UsageSource},
    wire::Message,
};
use std::{
    collections::HashMap,
    sync::{mpsc::Sender, Arc},
    time::{SystemTime, UNIX_EPOCH},
};

/// Who reads the limits, and the windows waiting for each login's.
pub struct Refresh {
    source: Arc<dyn UsageSource>,
    waiting: HashMap<Login, Vec<Sender<Message>>>,
}

impl Default for Refresh {
    fn default() -> Self {
        Refresh { source: Arc::new(Live), waiting: HashMap::new() }
    }
}

impl Hub {
    /// Another reader of the limits: a test's never goes to the network.
    #[cfg(test)]
    pub fn set_usage_source(&mut self, source: Arc<dyn UsageSource>) {
        self.usage.source = source;
    }

    /// Request::RefreshLimits: read `login`'s limits; the reply comes when they do.
    pub(super) fn refresh_limits(&mut self, login: Login, reply: Sender<Message>) -> Result<Option<Message>, String> {
        if let Some(waiting) = self.usage.waiting.get_mut(&login) {
            waiting.push(reply);
            return Ok(None);
        }
        let (source, logins, inbox) = (self.usage.source.clone(), self.logins.clone(), self.inbox.clone());
        let known = self.accounts.get(&login).cloned();
        let spawned = std::thread::Builder::new().name("nova-agentd-usage".into()).spawn(move || {
            let (provider, id) = login;
            // A reader that panics is a read that failed: its answer must still come, or every later «Обновить» of
            // this login would wait behind it for good.
            let read = nova_panic::catch(|| {
                nova_agent::usage::folder_of(&logins, provider, id).and_then(|folder| {
                    let account = match known {
                        Some(account) => account,
                        None => account_key(&source.account(provider, &folder)?),
                    };
                    Ok((account, source.fetch(provider, &folder)?))
                })
            })
            .unwrap_or_else(|| Err("the limits reader failed (panicked)".into()));
            if let Err(err) = &read {
                tracing::info!(provider = provider.label(), login = ?id, %err, "usage: the limits were not read");
            }
            let _ = inbox.send(Msg::Usage(login, read));
        });
        spawned.map_err(|e| crate::words::tree::thread_failed(&e))?;
        self.usage.waiting.insert(login, vec![reply]);
        Ok(None)
    }

    /// `login`'s limits came from its provider, or why not
    /// ([`Msg::Usage`]): kept, and told to whoever asked and follows.
    pub fn on_usage(&mut self, login: Login, read: Result<(String, Fetched), String>) {
        let waiting = self.usage.waiting.remove(&login).unwrap_or_default();
        let answer = match read {
            Ok((account, fetched)) => {
                let account = self.accounts.entry(login).or_insert(account).clone();
                let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
                self.limits_of(login.0, account.clone()).take(fetched, at);
                self.store.save_limits(&self.limits);
                let told = self.account_limits().into_iter().find(|l| l.provider == login.0 && l.account == account);
                told.map_or_else(|| Message::Error { message: "no limits".into() }, |l| Message::Usage { limits: Box::new(l) })
            }
            Err(message) => Message::Error { message },
        };
        for reply in waiting {
            let _ = reply.send(answer.clone());
        }
        self.tell_watchers();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request},
        Limits, Provider,
    };
    use std::{path::Path, sync::Mutex};

    /// A provider that says `windows`, or refuses, and counts how often it is asked.
    struct Said(Result<Vec<Limits>, String>, Mutex<u32>);

    impl UsageSource for Said {
        fn fetch(&self, _: Provider, _: &Path) -> Result<Fetched, String> {
            *self.1.lock().unwrap() += 1;
            self.0.clone().map(|windows| Fetched { plan: "max".into(), windows })
        }

        fn account(&self, _: Provider, _: &Path) -> Result<String, String> {
            Ok("max · new@x.org".into())
        }
    }

    fn window(name: &str, used: f32) -> Limits {
        Limits { used_percent: used, resets_at: Some(4_000_000_000), window: name.into() }
    }

    #[test]
    fn read_limits_are_kept_with_every_window_and_told_back() {
        let mut w = World::new(scratch());
        let said = Arc::new(Said(Ok(vec![window("five_hour", 12.0), window("seven_day", 71.0)]), Mutex::new(0)));
        w.hub.set_usage_source(said.clone());
        w.hub.on_accounts(vec![((Provider::CLAUDE, None), "me@x.org".into())]);
        let Message::Usage { limits } = w.ask(Request::RefreshLimits { provider: Provider::CLAUDE, account: None }) else { panic!() };
        assert_eq!((limits.account.as_str(), limits.plan.as_str(), limits.current), ("me@x.org", "max", true));
        assert_eq!(limits.windows.len(), 2);
        assert_eq!(limits.limits.window, "seven_day", "the chip of an older window: the fullest");
        assert!(limits.fetched > 0);
        let Message::Sessions { limits: listed, .. } = w.ask(Request::List) else { panic!() };
        assert_eq!(listed, [*limits], "kept for every window");
        assert_eq!(*said.1.lock().unwrap(), 1);
    }

    #[test]
    fn a_login_not_known_yet_is_asked_who_it_is() {
        let mut w = World::new(scratch());
        w.hub.set_usage_source(Arc::new(Said(Ok(vec![window("seven_day", 3.0)]), Mutex::new(0))));
        let Message::Usage { limits } = w.ask(Request::RefreshLimits { provider: Provider::CLAUDE, account: None }) else { panic!() };
        assert_eq!(limits.account, "new@x.org", "the e-mail, not the plan");
    }

    #[test]
    fn a_refusal_comes_back_in_words_and_keeps_what_was_known() {
        let mut w = World::new(scratch());
        w.hub.set_usage_source(Arc::new(Said(Err("вход в Claude истёк".into()), Mutex::new(0))));
        w.hub.on_accounts(vec![((Provider::CLAUDE, None), "me@x.org".into())]);
        let Message::Error { message } = w.ask(Request::RefreshLimits { provider: Provider::CLAUDE, account: None }) else { panic!() };
        assert_eq!(message, "вход в Claude истёк");
        let Message::Sessions { limits, .. } = w.ask(Request::List) else { panic!() };
        assert!(limits.is_empty());
    }

    #[test]
    fn two_windows_asking_at_once_share_one_read() {
        let mut w = World::new(scratch());
        let said = Arc::new(Said(Ok(vec![window("seven_day", 3.0)]), Mutex::new(0)));
        w.hub.set_usage_source(said.clone());
        let (first, first_rx) = std::sync::mpsc::channel();
        w.hub.handle(&w.client.clone(), Request::RefreshLimits { provider: Provider::CLAUDE, account: None }, first, w.now);
        let second = w.ask(Request::RefreshLimits { provider: Provider::CLAUDE, account: None });
        assert!(matches!(second, Message::Usage { .. }));
        assert!(matches!(first_rx.try_recv(), Ok(Message::Usage { .. })), "the first heard the same answer");
        assert_eq!(*said.1.lock().unwrap(), 1, "asked once");
    }

    /// A reader that panics (an answer its parser did not expect).
    struct Panics;

    impl UsageSource for Panics {
        fn fetch(&self, _: Provider, _: &Path) -> Result<Fetched, String> {
            panic!("an answer the parser did not expect");
        }

        fn account(&self, _: Provider, _: &Path) -> Result<String, String> {
            Ok("max · me@x.org".into())
        }
    }

    #[test]
    fn a_reader_that_panics_is_a_refusal_and_the_next_refresh_asks_anew() {
        let mut w = World::new(scratch());
        w.hub.set_usage_source(Arc::new(Panics));
        w.hub.on_accounts(vec![((Provider::CLAUDE, None), "me@x.org".into())]);
        let first = w.ask(Request::RefreshLimits { provider: Provider::CLAUDE, account: None });
        assert!(matches!(first, Message::Error { .. }), "the window hears back: {first:?}");
        // «Обновить» again is a read of its own, not parked behind the dead one.
        let second = w.ask(Request::RefreshLimits { provider: Provider::CLAUDE, account: None });
        assert!(matches!(second, Message::Error { .. }), "{second:?}");
    }
}

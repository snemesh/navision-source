// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sessions on the user's own model server (an LLM profile): the profile
//! and its key are read when the CLI is about to start, on a thread of its
//! own, since the keyring is a subprocess that may wait for the user to
//! unlock it. The actor never waits: messages said meanwhile are journaled
//! and queued, and [`Hub::on_resolved`] starts the CLI with them, or tells
//! the chat what is wrong.
//!
//! Reading can be dropped: «Стоп» while it runs ends the turn before the
//! agent starts, and a keyring that does not answer in [`RESOLVE_WAIT`]
//! ends it with a word why. The messages stay in the journal; a late
//! answer is ignored (it carries the generation it was read for).

use super::{Hub, Said, Slot};
use crate::actor::Msg;
use nova_agent::{
    wire::Item,
    Endpoint, Event,
};
use std::{
    sync::{mpsc::Sender, Arc},
    time::{Duration, Instant},
};

/// Reads profile `name` with its key ([`nova_agent::profiles::Profiles::endpoint`];
/// a stand-in in tests). Runs off the actor; errors are for the chat.
pub type Resolver = Arc<dyn Fn(&str) -> Result<Endpoint, String> + Send + Sync>;

/// Asks a profile's server what window its model holds
/// ([`nova_agent::window::server::served`]; none in tests unless given).
/// Runs on the profile's thread, after its key is read: the CLI starts
/// with the window the server holds ([`super::context`]).
pub type Serve = Arc<dyn Fn(&Endpoint) -> Option<u64> + Send + Sync>;

/// The real one: through `curl`. Each request is bounded by
/// [`nova_agent::probe::ANSWER_WAIT`], and a server that does not answer
/// the first is not asked more: a silent server costs one wait, and its
/// CLI would not run anyway.
pub fn serve_by_curl() -> Serve {
    Arc::new(|endpoint: &Endpoint| {
        let served = nova_agent::window::server::served(endpoint, &nova_agent::probe::Curl);
        tracing::info!(model = ?endpoint.model, ?served, "a profile's server told its window");
        served.map(|s| s.tokens)
    })
}

/// How long the hub waits for a profile at most. `secret-tool` itself is
/// stopped after [`nova_agent::profiles::LOOKUP_WAIT`] (the user may be
/// typing the keyring's password); this is the hub's own limit, a little
/// later, whatever the resolver does.
pub const RESOLVE_WAIT: Duration = Duration::from_secs(nova_agent::profiles::LOOKUP_WAIT.as_secs() + 10);

/// Why a turn ended whose profile was not read in [`RESOLVE_WAIT`].
fn late() -> String {
    crate::words::chat::profile_late(RESOLVE_WAIT.as_secs().div_ceil(60))
}

impl Slot {
    /// Whether the agent can start only once its profile is read.
    pub(super) fn needs_profile(&self) -> bool {
        self.agent.is_none() && self.info.profile.is_some() && self.endpoint.is_none()
    }

    /// When reading the profile is given up, if it is under way.
    pub(super) fn resolve_deadline(&self) -> Option<Instant> {
        self.resolving.map(|_| self.resolving_since + RESOLVE_WAIT)
    }

    /// Give up reading the profile, if that is under way: a late answer is
    /// ignored, the messages said meanwhile are not sent (they stay in the
    /// journal), and the turn ends with `why`. Returns whether it was.
    pub(super) fn drop_resolving(&mut self, why: &str) -> bool {
        if self.resolving.is_none() {
            return false;
        }
        self.stop();
        self.record(Item::Agent { event: Event::TurnFinished { ok: false, error: Some(why.into()) } });
        true
    }

    /// The keyring took too long: the turn ends ([`RESOLVE_WAIT`]).
    pub(super) fn resolve_too_late(&mut self) {
        tracing::warn!(id = self.info.id, "the session's profile was not read in time");
        self.drop_resolving(&late());
    }

    /// Read the profile on a thread (unless that is under way) and keep
    /// what was said for the agent it starts. An error: no thread, nothing
    /// kept (the message is refused, not sent later with the next one).
    pub(super) fn resolve(&mut self, said: Said, resolver: &Resolver, serve: &Serve, inbox: &Sender<Msg>, now: Instant) -> Result<(), String> {
        self.queued.push(said);
        self.read_profile(resolver, serve, inbox, now)
    }

    /// Read the profile on a thread for the messages kept (unless that is
    /// under way). An error: no thread, nothing kept.
    pub(super) fn read_profile(&mut self, resolver: &Resolver, serve: &Serve, inbox: &Sender<Msg>, now: Instant) -> Result<(), String> {
        if self.resolving.is_some() {
            return Ok(());
        }
        let Some(name) = self.info.profile.clone() else { return Ok(()) };
        self.generation += 1;
        self.resolving = Some(self.generation);
        self.resolving_since = now;
        let (id, generation, resolver, serve, inbox) = (self.info.id, self.generation, resolver.clone(), serve.clone(), inbox.clone());
        let spawned = std::thread::Builder::new().name(format!("nova-agentd-profile-{id}")).spawn(move || {
            let endpoint = resolver(&name);
            let served = endpoint.as_ref().ok().and_then(|e| serve(e));
            let _ = inbox.send(Msg::Resolved(id, generation, endpoint, served));
        });
        if let Err(err) = spawned {
            tracing::error!(%err, id, "cannot read the profile");
            self.resolving = None;
            self.queued.clear();
            return Err(crate::words::chat::profile_read_failed(&err));
        }
        Ok(())
    }
}

/// Whether a turn's error says the server refused the key: Claude Code
/// says «Failed to authenticate … 401» (or «Not logged in»), OpenAI-style
/// servers «401 Unauthorized» or «invalid api key».
pub(super) fn key_refused(error: &str) -> bool {
    let error = error.to_lowercase();
    // A chat on a profile has no login of its own: «not logged in» is a
    // key the server did not take (Claude Code 2.1, seen 2026-10-31).
    ["401", "403 forbidden", "failed to authenticate", "api key", "not logged in", "/login"].iter().any(|w| error.contains(w))
}

/// What the chat is told when its profile's server refused the key.
fn refused_hint(profile: &str) -> String {
    crate::words::chat::key_refused(profile)
}

impl Slot {
    /// A turn ended with `error`: when the profile's server refused the
    /// key, the agent stops once the turn is over, so the next message
    /// starts it with the key the keyring holds then (the key is read
    /// only at the start, into the CLI's environment), and the chat is
    /// told where the key is changed.
    pub(super) fn key_refused_restarts(&mut self, error: &str) {
        let Some(profile) = self.info.profile.clone() else { return };
        if error.is_empty() || !key_refused(error) {
            return;
        }
        tracing::info!(id = self.info.id, "the server refused the profile's key: the agent restarts with the next message");
        self.record(Item::Agent { event: Event::Error(refused_hint(&profile)) });
        if self.may_stop() {
            self.stop();
        } else {
            self.reconfigure = true;
        }
    }
}

impl Hub {
    /// Profiles' servers are asked their window with `serve` (the daemon:
    /// [`serve_by_curl`]; none by default).
    pub fn set_serve(&mut self, serve: Serve) {
        self.serve = serve;
    }

    /// Session `id`'s profile is read (for the start of `generation`):
    /// start its agent with the messages said meanwhile, or say why not.
    pub fn on_resolved(&mut self, id: u64, generation: u32, endpoint: Result<Endpoint, String>, served: Option<u64>, now: Instant) {
        let settings = self.dispatcher_settings_store();
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.resolving != Some(generation) {
            return;
        }
        slot.resolving = None;
        // The window its server holds now: the agent starts with it ([`super::context`]).
        slot.compact.window.served = served;
        // And the one set on its profile's form.
        slot.compact.window.set = endpoint.as_ref().ok().and_then(|e| e.window);
        let queued = std::mem::take(&mut slot.queued);
        let started = endpoint.and_then(|endpoint| {
            if !slot.info.provider.adapter().is_some_and(|a| a.api() == Some(endpoint.kind)) {
                let name = slot.info.profile.clone().unwrap_or_default();
                return Err(crate::words::chat::profile_moved(&name, endpoint.kind.label()));
            }
            slot.endpoint = Some(endpoint);
            slot.wake(&self.models, &self.inbox, settings.clone(), &self.ready)?;
            queued.iter().try_for_each(|said| slot.say_now(said)).map_err(|e| e.to_string())
        });
        match started {
            Ok(()) => {
                // The watchdog counts from the agent's start, not from the
                // first message: the keyring may have taken minutes.
                slot.works(now);
            }
            Err(message) => {
                tracing::warn!(id, "the session's profile: {message}");
                slot.stop();
                slot.record(Item::Agent { event: Event::TurnFinished { ok: false, error: Some(message) } });
                self.store.save(&slot.info, false);
                slot.cool();
            }
        }
        self.tell_watchers();
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Message, Request, State},
        ApiKind, Event, Provider, Secret,
    };

    #[test]
    fn a_profile_session_starts_its_cli_with_the_server_once_the_key_is_read() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        assert_eq!(w.hub.list()[0].profile.as_deref(), Some("Шлюз"));
        w.ask(Request::Attach { id, after: 0 });
        assert_eq!(w.ask(Request::say(id, "hi")), Message::Ok, "the reply does not wait for the keyring");
        assert_eq!(w.ask(Request::say(id, "and more")), Message::Ok);
        assert!(w.fakes.lock().unwrap().configs.is_empty(), "not started before the profile is read");
        assert_eq!(w.hub.list()[0].state, State::Working);
        w.resolved();
        let fakes = w.fakes.lock().unwrap();
        let endpoint = fakes.configs[0].endpoint.clone().expect("the profile's server");
        assert_eq!((endpoint.kind, endpoint.base_url.as_str(), endpoint.key), (ApiKind::Anthropic, "http://gw:4000", Some(Secret::new("sk-test"))));
        assert_eq!(fakes.said, ["hi", "and more"], "what was said meanwhile, in order");
        drop(fakes);
        // Asleep and woken again: the profile is read anew.
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(super::super::agents::IDLE_SLEEP);
        w.ask(Request::say(id, "again"));
        w.resolved();
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 2);
    }

    #[test]
    fn a_missing_profile_or_one_for_another_cli_ends_the_turn_with_a_word_why() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("нет такого"));
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.resolved();
        let said: Vec<Item> = w.seen().into_iter().map(|e| e.item).collect();
        let Some(Item::Agent { event: Event::TurnFinished { ok: false, error: Some(error) } }) = said.last() else { panic!("{said:?}") };
        assert!(error.contains("не найден"), "{error}");
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        assert!(w.fakes.lock().unwrap().configs.is_empty());

        let id = w.create_on(Provider::CODEX, Some("Шлюз"));
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.resolved();
        let error = w.seen().into_iter().find_map(|e| match e.item {
            Item::Agent { event: Event::TurnFinished { error, .. } } => error,
            _ => None,
        });
        assert!(error.is_some_and(|e| e.contains("другого агента")));
    }

    #[test]
    fn a_refused_key_is_read_anew_with_the_next_message() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.resolved();
        w.agent(Event::TurnFinished { ok: false, error: Some("Failed to authenticate. API Error: 401 missing or wrong API key".into()) });
        assert_eq!(w.hub.list()[0].state, State::Asleep, "the CLI with the old key is gone");
        let told = w.seen().into_iter().any(|e| matches!(e.item, Item::Agent { event: Event::Error(ref m) } if m.contains("не принял ключ") && m.contains("Шлюз")));
        assert!(told, "the chat says where the key is changed");
        w.ask(Request::say(id, "again"));
        w.resolved();
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 2, "started anew, the key read again");
    }

    #[test]
    fn other_errors_and_subscription_chats_keep_their_agent() {
        assert!(super::key_refused("API Error: 401 Unauthorized") && super::key_refused("Invalid API key"));
        assert!(super::key_refused("Not logged in · Please run /login"));
        assert!(!super::key_refused("Overloaded (529)"));
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        w.ask(Request::say(id, "hi"));
        w.resolved();
        w.agent(Event::TurnFinished { ok: false, error: Some("Overloaded (529)".into()) });
        assert_eq!(w.hub.list()[0].state, State::Idle);
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(Event::TurnFinished { ok: false, error: Some("401".into()) });
        assert_eq!(w.hub.list()[0].state, State::Idle, "the subscription's login is not a profile's key");
    }

    fn finished(w: &World) -> Vec<String> {
        w.seen().into_iter().filter_map(|e| match e.item {
            Item::Agent { event: Event::TurnFinished { error, .. } } => error,
            _ => None,
        }).collect()
    }

    #[test]
    fn stop_while_the_profile_is_read_ends_the_turn_and_the_late_answer_starts_nothing() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        assert_eq!(finished(&w), [crate::words::chat::stopped_before_start()]);
        assert_eq!(w.hub.next_deadline(), None, "nothing to wait for");
        w.resolved();
        let fakes = w.fakes.lock().unwrap();
        assert!(fakes.configs.is_empty() && fakes.said.is_empty(), "the late answer is ignored");
        drop(fakes);
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        // The message stays in the chat; the next one reads the profile anew.
        assert_eq!(w.hub.sessions[&id].journal.entries()[0].item, Item::user("hi"));
        w.ask(Request::say(id, "again"));
        w.resolved();
        assert_eq!(w.fakes.lock().unwrap().said, ["again"]);
    }

    #[test]
    fn a_keyring_that_does_not_answer_ends_the_turn_with_a_word_why() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        assert_eq!(w.hub.next_deadline(), Some(w.now + super::RESOLVE_WAIT));
        w.later(super::RESOLVE_WAIT);
        let said = finished(&w);
        assert!(said.len() == 1 && said[0].contains("связка ключей не ответила"), "{said:?}");
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        w.resolved();
        assert!(w.fakes.lock().unwrap().configs.is_empty());
    }

    #[test]
    fn the_watchdog_counts_from_the_agents_start_not_the_message() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        w.ask(Request::say(id, "hi"));
        w.now += super::RESOLVE_WAIT / 2;
        w.resolved();
        assert_eq!(w.hub.next_deadline(), Some(w.now + crate::hub::agents::WATCHDOG));
    }

    #[test]
    fn closing_a_session_while_its_profile_is_read_drops_the_answer() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        w.ask(Request::say(id, "hi"));
        w.ask(Request::CloseTree { id, with_work: true });
        w.resolved();
        assert!(w.fakes.lock().unwrap().configs.is_empty());
    }
}

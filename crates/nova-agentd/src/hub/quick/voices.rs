// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What says a talk's quick phrases ([`Voices`]: the CLI «Роли» chose,
//! [`CliVoices`]) and the thread that asks it for one ([`Worker`]): one per
//! talk, started with its first phrase, asleep on its channel between them,
//! gone with the talk (and the CLI it kept warm with it).

use crate::actor::Msg;
use nova_agent::{
    accounts::Accounts,
    quick::{prompt, tidy, Context, Event, QuickVoice, Spec},
    role_agents::AgentRef,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{mpsc, Arc},
    time::Instant,
};

/// Where a talk's quick voice runs, as «Роли» chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub agent: AgentRef,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Where it runs when nothing can at `agent` (its CLI is not there).
    pub instead: Option<Box<Place>>,
}

/// Opens quick voices (tests give a stand-in) and keeps their log.
pub trait Voices: Send + Sync {
    /// A voice at `place`; `Err`: why there is none (for the log).
    fn open(&self, place: &Place) -> Result<Box<dyn QuickVoice>, String>;
    /// The judge of whom a phrase was said to ([`nova_agent::whom`]), run
    /// at `place` as the quick voice is, with its own instructions; `Err`:
    /// none, and phrases go to the agent unjudged.
    fn open_judge(&self, place: &Place) -> Result<Box<dyn QuickVoice>, String> {
        let _ = place;
        Err("no judge here".into())
    }
    /// One phrase asked, as a line of the log.
    fn log(&self, line: &serde_json::Value) {
        let _ = line;
    }
}

/// No quick voice at all (the hub's own until the service gives it one).
pub struct Silent;

impl Voices for Silent {
    fn open(&self, _: &Place) -> Result<Box<dyn QuickVoice>, String> {
        Err("no quick voice here".into())
    }
}

/// The user's CLIs, logins and model servers.
pub struct CliVoices {
    pub resolver: super::super::profile::Resolver,
    pub logins: Accounts,
    /// The log of phrases; `None`: none kept.
    pub log: Option<super::log::Log>,
}

impl CliVoices {
    /// `$XDG_STATE_HOME/nova/quick.jsonl`.
    pub fn log_path() -> PathBuf {
        nova_paths::xdg::state_home().join("nova").join("quick.jsonl")
    }
}

impl CliVoices {
    /// A voice at `place` that runs with `system` and waits `wait` for an
    /// answer (`None`: the quick voice's own); `fresh`: each answer from a
    /// conversation of its own ([`Spec::fresh`]).
    fn open_as(&self, place: &Place, system: Option<&'static str>, wait: Option<std::time::Duration>, fresh: bool) -> Result<Box<dyn QuickVoice>, String> {
        let a = &place.agent;
        let adapter = a.provider.adapter().ok_or_else(|| format!("no CLI «{}»", a.provider))?;
        let program = nova_agent::detect::find(a.provider).ok_or_else(|| format!("{} is not installed", adapter.label()))?;
        let endpoint = a.profile.as_deref().map(|p| (self.resolver)(p)).transpose()?;
        let login = crate::account::get(&self.logins, a.provider, a.account)?
            .as_ref().map(nova_agent::accounts::Account::env).transpose()?;
        let spec = Spec { program, model: place.model.clone(), effort: place.effort.clone(), endpoint, login, system, wait, fresh };
        adapter.quick_voice(spec).ok_or_else(|| format!("{} has no quick voice", adapter.label()))
    }
}

impl Voices for CliVoices {
    fn open(&self, place: &Place) -> Result<Box<dyn QuickVoice>, String> {
        self.open_as(place, None, None, false)
    }

    fn open_judge(&self, place: &Place) -> Result<Box<dyn QuickVoice>, String> {
        // Each phrase judged on its own: earlier verdicts must not lean on it.
        self.open_as(place, Some(nova_agent::whom::SYSTEM), Some(nova_agent::whom::WAIT), true)
    }

    fn log(&self, line: &serde_json::Value) {
        if let Some(log) = &self.log {
            log.write(line);
        }
    }
}

/// A phrase to say for `turn`.
pub(super) struct Ask {
    pub turn: u64,
    pub ctx: Context,
}

/// A talk's thread of its quick voice.
pub(super) struct Worker {
    pub place: Place,
    tx: mpsc::Sender<Ask>,
}

impl Worker {
    /// The thread for session `id`'s talk; its phrases come back to the
    /// hub as [`Msg::Quick`]. `None`: no thread could start.
    pub fn start(id: u64, place: Place, voices: Arc<dyn Voices>, inbox: mpsc::Sender<Msg>) -> Option<Worker> {
        let (tx, rx) = mpsc::channel();
        let at = place.clone();
        match nova_panic::spawn("nova-quick", move || run(id, &at, voices.as_ref(), &rx, &inbox)) {
            Ok(_) => Some(Worker { place, tx }),
            Err(err) => {
                tracing::warn!(id, %err, "quick: no thread for the quick voice");
                None
            }
        }
    }

    /// Ask the phrase of `ask`; false: the thread is gone.
    pub fn ask(&self, ask: Ask) -> bool {
        self.tx.send(ask).is_ok()
    }
}

/// The log's line of the phrase asked by `ask`: what is needed to ask it again as it was
/// ([`prompt`] of the same [`Context`]); the log keeps the manner once a file ([`super::log`]).
fn line(id: u64, ask: &Ask, place: &Place, ms: u64, answer: &Result<String, String>, phrase: Option<&str>) -> Value {
    let ctx = &ask.ctx;
    json!({
        "at": super::super::now_ms(), "id": id, "turn": ask.turn, "ms": ms,
        "provider": place.agent.provider, "model": place.model, "effort": place.effort,
        "kind": kind(&ctx.event), "event": ctx.event_text(),
        "cause": ctx.cause.as_ref().map(|c| json!({"kind": kind(c), "text": c.text()})),
        "lines": ctx.lines, "said_before": ctx.said, "known": ctx.known, "manner": ctx.manner,
        "answer": answer.as_ref().ok(), "error": answer.as_ref().err(), "phrase": phrase,
    })
}

fn kind(event: &Event) -> &'static str {
    match event {
        Event::Said(_) => "said",
        Event::News(_) => "news",
        Event::Act(_) => "act",
    }
}

/// The voice at `place`, else at the place [`Place::instead`].
fn open(voices: &dyn Voices, place: &Place) -> Result<Box<dyn QuickVoice>, String> {
    voices.open(place).or_else(|err| match &place.instead {
        Some(instead) => {
            tracing::info!(%err, provider = %instead.agent.provider, "quick: the voice runs elsewhere");
            open(voices, instead)
        }
        None => Err(err),
    })
}

/// Asks the voice at `place` a phrase at a time, until the talk drops its
/// end of the channel; the voice (and the CLI it keeps) goes with it.
fn run(id: u64, place: &Place, voices: &dyn Voices, rx: &mpsc::Receiver<Ask>, inbox: &mpsc::Sender<Msg>) {
    let mut voice: Option<Box<dyn QuickVoice>> = None;
    while let Ok(mut ask) = rx.recv() {
        // Asked again meanwhile: only the latest turn is worth a phrase.
        while let Ok(newer) = rx.try_recv() {
            ask = newer;
        }
        let started = Instant::now();
        let asked = prompt(&ask.ctx);
        let answer = match &mut voice {
            Some(v) => v.phrase(&asked),
            None => open(voices, place).and_then(|v| voice.insert(v).phrase(&asked)),
        };
        let phrase = answer.as_ref().ok().and_then(|a| tidy(a, &ask.ctx.event));
        let ms = started.elapsed().as_millis() as u64;
        match &answer {
            Ok(a) => tracing::info!(id, turn = ask.turn, ms, answer = %a, said = phrase.is_some(), "quick: a phrase"),
            Err(err) => tracing::info!(id, turn = ask.turn, ms, %err, "quick: no phrase"),
        }
        voices.log(&line(id, &ask, place, ms, &answer, phrase.as_deref()));
        if inbox.send(Msg::Quick(id, ask.turn, phrase)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A case of the log is asked again as it was: what NovaOS knew, the manner, and for a
    /// phrase on what was started, the words it answers.
    #[test]
    fn the_log_holds_what_the_phrase_was_asked_with() {
        let place = Place { agent: AgentRef::login(nova_agent::Provider::CLAUDE, None), model: None, effort: Some("low".into()), instead: None };
        let known = vec!["Задача «Почта» ждёт ответа".to_string()];
        let ctx = Context { event: Event::Said("а что с почтой?".into()), known, manner: "Характер.".into(), ..Context::default() };
        let first = line(1, &Ask { turn: 1, ctx: ctx.clone() }, &place, 900, &Ok("[молчу]".into()), None);
        assert_eq!((first["kind"].as_str(), first["known"][0].as_str(), first["manner"].as_str()), (Some("said"), Some("Задача «Почта» ждёт ответа"), Some("Характер.")));
        assert_eq!(first["effort"], "low");
        let acted = line(1, &Ask { turn: 2, ctx: ctx.acted("dispatch · tasks".into()) }, &place, 900, &Ok("Смотрю.".into()), Some("Смотрю."));
        assert_eq!((acted["kind"].as_str(), acted["cause"]["kind"].as_str(), acted["cause"]["text"].as_str()), (Some("act"), Some("said"), Some("а что с почтой?")));
    }
}

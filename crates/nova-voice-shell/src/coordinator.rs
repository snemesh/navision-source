// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Course of one dictation, free of Wayland types (`Coordinator<T>`):
//! events and flags in, effects out.
use std::time::{Duration, Instant};
use nova_voice::Event;
use nova_paint::OrbPhase;
use crate::live_text::{chunks, continuation_allowed, needs_lead_space, LastDictation, LivePlan};
use crate::SendOutcome;

const BUSY: &str = "Предыдущая запись ещё обрабатывается";
pub const FOCUS_CHANGED: &str = "Фокус изменился — текст в буфере обмена";
const DIVERGED: &str = "Текст в буфере обмена";
const CANCELLED: &str = "Запись отменена";
pub const NO_SPEECH: &str = "Речь не распознана";
const NO_RESULT: &str = "Vox завершился без результата";
const CLIPBOARD_SUFFIX: &str = "текст в буфере обмена";
pub const SILENT: &str = "Служба диктовки замолчала: попробуйте ещё раз";
/// The longest a dictation's session may say nothing before it is given up.
/// Why: `nova-voxd` bounds its own quiet stretches. While it records it
/// sends the microphone's level several times a second (the microphone
/// gives audio in silence too); while it reads the key and connects it
/// gives up by itself within its buffered audio (80 s); after Stop it waits
/// for the last words at most 2 minutes. Three minutes is past all of them,
/// so this never cuts a session at work: it ends one that broke that
/// contract and would otherwise hold the dictation, the orb and every
/// `when_idle` restart for hours (#520). It is a gap between events, so a
/// long dictation does not bring it nearer. What it cuts: the dictation —
/// what was heard goes to the clipboard, the orb says the service went
/// silent; the session is cancelled, and a service that does not
/// acknowledge that is restarted by the link.
pub const SESSION_SILENCE: Duration = Duration::from_secs(180);
/// Longest committed string in one text-input message.
const MAX_SEND: usize = 3000;

/// What the compositor knows about the target at this poll.
pub struct Flags {
    /// The target's client has an enabled text field.
    pub field_enabled: bool,
    /// Keyboard focus is still the target.
    pub focus_same: bool,
    /// Outcome of the `Effect::Send` of the previous poll.
    pub prev_send: Option<SendOutcome>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Through `text_input.send`, at most one per poll.
    Send { commit: String, preedit: String },
    /// Clipboard and Ctrl+V once modifiers are released.
    Paste(String),
    /// Clipboard only.
    Clipboard(String),
    Orb(OrbPhase, String),
    /// Dictation over; the next start is allowed.
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery { Undecided, Live, Paste, Detached }

enum Route { Undecided, Live(LivePlan), Paste, Detached }

enum End {
    Delivered,
    Pasted(String),
    NoSpeech,
    Clipboard(String, &'static str),
    /// The error and the recognised text kept for the clipboard.
    Failed(String, Option<String>),
}

struct Dictation<T> {
    target: T,
    lead: bool,
    stopped: bool,
    route: Route,
    /// Committed text planned but not yet taken by the window.
    unsent: String,
    want_preedit: String,
    shown_preedit: String,
    /// Commit bytes and preedit of the send offered on the previous poll.
    offered: Option<(usize, String)>,
    final_text: Option<String>,
    /// Latest hypothesis, final part and tail, whatever the route.
    heard: (String, String),
    end: Option<End>,
    /// The session's last sign of life (any event of it), or the start.
    alive_at: Instant,
}

impl<T> Dictation<T> {
    fn detach(&mut self, reason: &'static str) {
        tracing::info!(reason, "vox: live delivery detached, text goes to the clipboard");
        self.route = Route::Detached;
        self.unsent.clear();
        self.offered = None;
        if matches!(self.end, Some(End::Delivered)) {
            self.end = Some(End::Clipboard(self.final_text.clone().unwrap_or_default(), FOCUS_CHANGED));
        }
    }

    fn decide(&mut self, flags: &Flags) {
        if !matches!(self.route, Route::Undecided) { return; }
        if flags.field_enabled && flags.focus_same {
            tracing::info!(continuation = self.lead, "vox: live delivery chosen");
            self.route = Route::Live(LivePlan::new(self.lead));
        } else {
            tracing::info!(field_enabled = flags.field_enabled, focus_same = flags.focus_same, "vox: paste delivery chosen");
            self.route = Route::Paste;
        }
    }

    fn hypothesis(&mut self, final_text: &str, tail: &str, flags: &Flags) {
        self.heard = (final_text.to_string(), tail.to_string());
        if matches!(self.route, Route::Undecided) {
            if final_text.trim().is_empty() && tail.trim().is_empty() { return; }
            self.decide(flags);
        }
        if let Route::Live(plan) = &mut self.route {
            if let Some(ops) = plan.hypothesis(final_text, tail) {
                self.unsent.push_str(&ops.commit);
                self.want_preedit = ops.preedit;
            }
        }
    }

    fn finish(&mut self, text: String, flags: &Flags, out: &mut Vec<Effect>) {
        self.final_text = Some(text.clone());
        if text.trim().is_empty() {
            self.want_preedit.clear();
            self.end = Some(End::NoSpeech);
            return;
        }
        self.decide(flags);
        self.end = Some(match &mut self.route {
            Route::Live(plan) => {
                self.want_preedit.clear();
                match plan.finish(&text) {
                    Ok(ops) => { self.unsent.push_str(&ops.commit); End::Delivered }
                    Err(_) => {
                        tracing::warn!(final_bytes = text.len(), "vox: final text diverged from delivered text, using the clipboard");
                        self.unsent.clear();
                        End::Clipboard(text, DIVERGED)
                    }
                }
            }
            Route::Paste => {
                let text = text.trim_start().to_string();
                let text = if text.chars().next().is_some_and(|c| needs_lead_space(self.lead, c)) { format!(" {text}") } else { text };
                out.push(Effect::Paste(text.clone()));
                End::Pasted(text)
            }
            Route::Detached => End::Clipboard(text, FOCUS_CHANGED),
            Route::Undecided => unreachable!("decide() always picks a route"),
        });
    }

    fn fail(&mut self, text: String) {
        // Recognised text the window never got is kept: committed text stays
        // in the field, only the rest goes to the clipboard.
        let kept = match self.route {
            Route::Live(_) => format!("{}{}", self.unsent, self.want_preedit),
            Route::Undecided | Route::Paste | Route::Detached => format!("{}{}", self.heard.0, self.heard.1),
        };
        let kept = kept.trim().to_string();
        tracing::info!(kept_bytes = kept.len(), "vox: dictation ended with a session error");
        if let Route::Live(plan) = &mut self.route { plan.clear(); }
        self.want_preedit.clear();
        self.unsent.clear();
        self.end = Some(End::Failed(text, (!kept.is_empty()).then_some(kept)));
    }
}

fn route_of(route: &Route) -> Delivery {
    match route {
        Route::Undecided => Delivery::Undecided,
        Route::Live(_) => Delivery::Live,
        Route::Paste => Delivery::Paste,
        Route::Detached => Delivery::Detached,
    }
}

/// Course of one dictation, free of Wayland types: events and flags in,
/// effects out. At most one dictation at a time.
pub struct Coordinator<T> {
    current: Option<Dictation<T>>,
    last: Option<LastDictation<T>>,
    failed: bool,
    /// Target whose preedit a cancel left behind.
    pub withdraw: Option<T>,
}

impl<T: PartialEq + Clone> Default for Coordinator<T> {
    fn default() -> Self { Self::new() }
}

impl<T: PartialEq + Clone> Coordinator<T> {
    pub fn new() -> Self { Self { current: None, last: None, failed: false, withdraw: None } }

    /// Err carries the refusal orb.
    pub fn start(&mut self, target: T, now: Instant) -> Result<(), Effect> {
        if self.current.is_some() {
            tracing::info!("vox: start refused, previous dictation still in progress");
            return Err(Effect::Orb(OrbPhase::Notice, BUSY.into()));
        }
        let lead = continuation_allowed(self.last.as_ref(), &target, now);
        self.failed = false;
        self.current = Some(Dictation {
            target, lead, stopped: false, route: Route::Undecided, unsent: String::new(),
            want_preedit: String::new(), shown_preedit: String::new(), offered: None, final_text: None,
            heard: Default::default(), end: None, alive_at: now,
        });
        Ok(())
    }

    /// Recording ends; the dictation finishes on its own.
    pub fn stop(&mut self) {
        if let Some(d) = &mut self.current { d.stopped = true; }
    }

    /// The session said something (its level included): it is alive at `now`.
    pub fn alive(&mut self, now: Instant) {
        if let Some(d) = &mut self.current { d.alive_at = now; }
    }

    /// When a session that still owes its end and says nothing is given up
    /// ([`SESSION_SILENCE`]); `None` when no session is awaited.
    pub fn silence_deadline(&self) -> Option<Instant> {
        self.current.as_ref().filter(|d| d.end.is_none()).map(|d| d.alive_at + SESSION_SILENCE)
    }

    /// The session awaited has said nothing for [`SESSION_SILENCE`]: the next
    /// `poll` ends the dictation with [`SILENT`].
    pub fn silent(&self, now: Instant) -> bool {
        self.silence_deadline().is_some_and(|at| now >= at)
    }

    /// A dictation is recording (not yet stopped).
    pub fn recording(&self) -> bool { self.current.as_ref().is_some_and(|d| !d.stopped) }

    pub fn cancel(&mut self, silent: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        let Some(d) = self.current.take() else { return out };
        let preedit_out = !d.shown_preedit.is_empty() || d.offered.as_ref().is_some_and(|(_, p)| !p.is_empty());
        if matches!(d.route, Route::Live(_)) && preedit_out {
            out.push(Effect::Send { commit: String::new(), preedit: String::new() });
            self.withdraw = Some(d.target);
        }
        out.push(if silent { Effect::Orb(OrbPhase::Hidden, String::new()) } else { Effect::Orb(OrbPhase::Notice, CANCELLED.into()) });
        out
    }

    pub fn poll(&mut self, events: Vec<Event>, flags: Flags, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        let Some(d) = self.current.as_mut() else { return out };
        // The window's answer to the previous send.
        if let Some((bytes, preedit)) = d.offered.take() {
            match flags.prev_send {
                Some(SendOutcome::Sent) => { d.unsent.drain(..bytes); d.shown_preedit = preedit; }
                Some(SendOutcome::Nobody) => d.detach("window gone"),
                Some(SendOutcome::GateClosed) | None => {}
            }
        }
        if matches!(d.route, Route::Live(_)) {
            if !flags.focus_same { d.detach("focus moved"); }
            else if !flags.field_enabled { d.detach("field disabled"); }
        }
        let mut failed = false;
        if d.end.is_none() {
            if !events.is_empty() { d.alive_at = now; }
            let silent = now >= d.alive_at + SESSION_SILENCE;
            let mut latest = None;
            let mut end = None;
            for event in events {
                match event {
                    Event::Hypothesis { final_text, tail } => latest = Some((final_text, tail)),
                    Event::Final(text) => { end = Some(Ok(text)); break; }
                    Event::Error(text) => { end = Some(Err(text)); break; }
                    Event::Exited => { end = Some(Err(NO_RESULT.to_string())); break; }
                    _ => {}
                }
            }
            if silent && end.is_none() {
                tracing::warn!(silence_s = SESSION_SILENCE.as_secs(), stopped = d.stopped, delivery = ?route_of(&d.route), "vox: the dictation's session went silent, giving it up");
                end = Some(Err(SILENT.to_string()));
            }
            match end {
                Some(Ok(text)) => d.finish(text, &flags, &mut out),
                Some(Err(text)) => {
                    if let Some((final_text, tail)) = latest { d.hypothesis(&final_text, &tail, &flags); }
                    d.fail(text);
                    failed = true;
                }
                None => if let Some((final_text, tail)) = latest { d.hypothesis(&final_text, &tail, &flags); },
            }
        }
        if matches!(d.route, Route::Live(_)) && (!d.unsent.is_empty() || d.want_preedit != d.shown_preedit) {
            let chunk = chunks(&d.unsent, MAX_SEND).next().unwrap_or("");
            let preedit = if chunk.len() == d.unsent.len() { d.want_preedit.clone() } else { String::new() };
            out.push(Effect::Send { commit: chunk.to_string(), preedit: preedit.clone() });
            d.offered = Some((chunk.len(), preedit));
        }
        if failed { self.failed = true; }
        if self.current.as_ref().is_some_and(|d| d.end.is_some() && d.offered.is_none()) {
            self.complete(now, &mut out);
        }
        out
    }

    fn complete(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let Some(d) = self.current.take() else { return };
        let remember = |text: &str| LastDictation { surface: d.target.clone(), at: now, ended_with_space: text.ends_with(char::is_whitespace) };
        match d.end {
            Some(End::Delivered) => {
                if let Route::Live(plan) = &d.route {
                    if !plan.delivered().is_empty() { self.last = Some(remember(plan.delivered())); }
                }
                out.push(Effect::Orb(OrbPhase::Success, String::new()));
            }
            Some(End::Pasted(text)) => self.last = Some(remember(&text)),
            Some(End::NoSpeech) => out.push(Effect::Orb(OrbPhase::Notice, NO_SPEECH.into())),
            Some(End::Clipboard(text, notice)) => {
                out.push(Effect::Clipboard(text));
                out.push(Effect::Orb(OrbPhase::Notice, notice.into()));
            }
            Some(End::Failed(text, None)) => out.push(Effect::Orb(OrbPhase::Error, text)),
            Some(End::Failed(text, Some(kept))) => {
                out.push(Effect::Clipboard(kept));
                out.push(Effect::Orb(OrbPhase::Error, format!("{text} — {CLIPBOARD_SUFFIX}")));
            }
            None => {}
        }
        out.push(Effect::Done);
    }

    /// A cancelled preedit must be withdrawn: true = send `("", "")` to the
    /// focused target now. `prev` is the outcome of the previous withdrawal send.
    pub fn withdrawal(&mut self, prev: Option<SendOutcome>, focus: Option<&T>) -> bool {
        let Some(target) = &self.withdraw else { return false };
        let settled = matches!(prev, Some(SendOutcome::Sent | SendOutcome::Nobody));
        if settled || focus != Some(target) {
            self.withdraw = None;
            return false;
        }
        true
    }

    /// None = no dictation.
    pub fn delivery(&self) -> Option<Delivery> {
        self.current.as_ref().map(|d| route_of(&d.route))
    }

    /// The focused field can still receive text from this dictation.
    pub fn awaiting_text(&self, focus: Option<&T>) -> bool {
        self.current.as_ref().is_some_and(|d| {
            focus == Some(&d.target) && !matches!(d.route, Route::Detached)
        })
    }

    /// The last session ended with an error; reset by `start`.
    pub fn failed(&self) -> bool { self.failed }
}

#[cfg(test)]
mod tests {
    //! The course of a dictation, without smithay: [`Coordinator`] over a
    //! target surface `T` (`u32` here), driven by events, [`Flags`] and time,
    //! checked by the [`Effect`]s it asks for. The text-input gate comes back
    //! as `Flags::prev_send`: `Sent` delivered, `GateClosed` re-emitted with
    //! newer hypotheses, `Nobody` the window is gone (detached).
    use super::{Coordinator, Delivery, Effect, Flags};
    use crate::SendOutcome;
    use nova_paint::OrbPhase;
    use nova_voice::Event;
    use std::{
        io::Write,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    const BUSY: &str = "Предыдущая запись ещё обрабатывается";
    const FOCUS_CHANGED: &str = "Фокус изменился — текст в буфере обмена";
    const CANCELLED: &str = "Запись отменена";

    #[test]
    fn paste_route_never_sends_partial_terminal_input() {
        let now = Instant::now();
        let mut c = started(now);
        let terminal = || flags(false, true, None);
        let first = c.poll(vec![hyp("Первая часть", " и хвост")], terminal(), now);
        assert!(sends(&first).is_empty());
        assert!(!first.iter().any(|e| matches!(e, Effect::Paste(_))));
        c.stop();
        let late = c.poll(vec![hyp("Первая часть и хвост", ".")], terminal(), now);
        assert!(sends(&late).is_empty());
        assert!(!late.iter().any(|e| matches!(e, Effect::Paste(_))));
        let end = c.poll(vec![Event::Final("Первая часть и хвост.".into())], terminal(), now);
        assert!(sends(&end).is_empty());
        assert_eq!(count(&end, &Effect::Paste("Первая часть и хвост.".into())), 1);
        assert!(c.poll(vec![], terminal(), now).is_empty());
    }

    #[test]
    fn submit_waits_for_final_text_and_delivery_ack() {
        let now = Instant::now();
        let mut c = started(now);
        c.poll(vec![hyp("Первая часть", " и конец")], live(None), now);
        assert!(c.awaiting_text(Some(&1)));
        c.stop();
        assert!(c.awaiting_text(Some(&1)), "release does not finish recognition");
        assert!(!c.awaiting_text(Some(&2)), "another window is not blocked");
        c.poll(vec![Event::Final("Первая часть и конец.".into())], live(Some(SendOutcome::Sent)), now);
        assert!(c.awaiting_text(Some(&1)), "final text still awaits delivery");
        c.poll(vec![], live(Some(SendOutcome::GateClosed)), now);
        assert!(c.awaiting_text(Some(&1)), "a closed text-input gate is not completion");
        c.poll(vec![], live(Some(SendOutcome::Sent)), now);
        assert!(!c.awaiting_text(Some(&1)));
    }

    #[test]
    fn submit_is_available_after_cancel_or_focus_detach() {
        let now = Instant::now();
        let mut c = started(now);
        c.cancel(false);
        assert!(!c.awaiting_text(Some(&1)));
        c.start(1, now).unwrap_or_else(|_| panic!("start"));
        c.poll(vec![hyp("Текст", "")], live(None), now);
        c.poll(vec![], flags(true, false, Some(SendOutcome::Sent)), now);
        assert!(!c.awaiting_text(Some(&1)));
    }

    fn flags(field_enabled: bool, focus_same: bool, prev_send: Option<SendOutcome>) -> Flags {
        Flags { field_enabled, focus_same, prev_send }
    }

    fn live(prev: Option<SendOutcome>) -> Flags {
        flags(true, true, prev)
    }

    fn hyp(final_text: &str, tail: &str) -> Event {
        Event::Hypothesis { final_text: final_text.into(), tail: tail.into() }
    }

    fn sends(effects: &[Effect]) -> Vec<(String, String)> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Send { commit, preedit } => Some((commit.clone(), preedit.clone())),
                _ => None,
            })
            .collect()
    }

    fn has_orb(effects: &[Effect], phase: OrbPhase, text: &str) -> bool {
        effects.iter().any(|e| matches!(e, Effect::Orb(p, t) if *p == phase && t == text))
    }

    fn count(effects: &[Effect], wanted: &Effect) -> usize {
        effects.iter().filter(|e| *e == wanted).count()
    }

    fn started(t0: Instant) -> Coordinator<u32> {
        let mut c = Coordinator::new();
        assert!(c.start(1, t0).is_ok());
        c
    }

    /// Live dictation that already delivered `first` as committed text.
    fn live_with(t0: Instant, first: &str) -> Coordinator<u32> {
        let mut c = started(t0);
        let e = c.poll(vec![hyp(first, "")], live(None), t0);
        assert_eq!(sends(&e), vec![(first.to_string(), String::new())]);
        assert_eq!(c.delivery(), Some(Delivery::Live));
        c
    }

    #[test]
    fn first_hypothesis_picks_live_when_field_enabled() {
        let t0 = Instant::now();
        let mut c = started(t0);
        assert_eq!(c.delivery(), Some(Delivery::Undecided));
        let e = c.poll(vec![hyp("Привет", "")], live(None), t0);
        assert_eq!(c.delivery(), Some(Delivery::Live));
        assert_eq!(sends(&e), vec![("Привет".to_string(), String::new())]);
        assert!(!e.iter().any(|x| matches!(x, Effect::Paste(_) | Effect::Clipboard(_))));
    }

    #[test]
    fn first_hypothesis_picks_paste_without_field() {
        let t0 = Instant::now();
        let mut c = started(t0);
        let e = c.poll(vec![hyp("Привет", "")], flags(false, true, None), t0);
        assert_eq!(c.delivery(), Some(Delivery::Paste));
        assert!(sends(&e).is_empty());
        // The field turning on later does not switch a decided dictation to live.
        let e = c.poll(vec![hyp("Привет мир", "")], live(None), t0);
        assert!(sends(&e).is_empty());
        assert_eq!(c.delivery(), Some(Delivery::Paste));
        let e = c.poll(vec![Event::Final("Привет мир".into())], live(None), t0);
        assert!(e.contains(&Effect::Paste("Привет мир".into())), "{e:?}");
        assert!(sends(&e).is_empty());
        assert_eq!(count(&e, &Effect::Done), 1);
    }

    #[test]
    fn empty_hypothesis_does_not_decide() {
        let t0 = Instant::now();
        let mut c = started(t0);
        let e = c.poll(vec![hyp("", ""), hyp("", "  ")], flags(false, true, None), t0);
        assert_eq!(c.delivery(), Some(Delivery::Undecided));
        assert!(sends(&e).is_empty());
        // Decided by the first non-empty one, with the flags of that moment.
        let e = c.poll(vec![hyp("", "Привет")], live(None), t0);
        assert_eq!(c.delivery(), Some(Delivery::Live));
        assert_eq!(sends(&e), vec![(String::new(), "Привет".to_string())]);
    }

    #[test]
    fn hypotheses_collapse_to_latest_per_poll() {
        let t0 = Instant::now();
        let mut c = started(t0);
        let e = c.poll(
            vec![hyp("Раз", " два"), hyp("Раз два", " три"), hyp("Раз два три", "")],
            live(None),
            t0,
        );
        assert_eq!(sends(&e), vec![("Раз два три".to_string(), String::new())]);
    }

    #[test]
    fn closed_gate_holds_send_and_newer_hypothesis_replaces() {
        let t0 = Instant::now();
        let mut c = started(t0);
        let e = c.poll(vec![hyp("Раз", " два")], live(None), t0);
        assert_eq!(sends(&e), vec![("Раз".to_string(), " два".to_string())]);
        // The window did not take it: nothing counts as delivered, the newer
        // hypothesis is merged in — committed text of both, preedit of the newer.
        let e = c.poll(vec![hyp("Раз два", " три")], live(Some(SendOutcome::GateClosed)), t0);
        assert_eq!(sends(&e), vec![("Раз два".to_string(), " три".to_string())]);
        // Still closed, nothing new: the same message is offered again.
        let e = c.poll(vec![], live(Some(SendOutcome::GateClosed)), t0);
        assert_eq!(sends(&e), vec![("Раз два".to_string(), " три".to_string())]);
        // Delivered: nothing left to send.
        let e = c.poll(vec![], live(Some(SendOutcome::Sent)), t0);
        assert!(sends(&e).is_empty(), "{e:?}");
        // The final commits exactly the remainder, no divergence.
        let e = c.poll(vec![Event::Final("Раз два три".into())], live(None), t0);
        assert_eq!(sends(&e), vec![(" три".to_string(), String::new())]);
        assert!(!e.iter().any(|x| matches!(x, Effect::Clipboard(_))));
        let e = c.poll(vec![], live(Some(SendOutcome::Sent)), t0);
        assert!(has_orb(&e, OrbPhase::Success, ""), "{e:?}");
        assert_eq!(count(&e, &Effect::Done), 1);
    }

    #[test]
    fn final_over_3000_bytes_sent_in_chunks_one_per_opening() {
        let t0 = Instant::now();
        let mut c = live_with(t0, "Начало");
        let big = "слово ".repeat(700); // 7700 bytes, 4200 chars, ends with a space
        let mut all = Vec::new();
        let mut prev = Some(SendOutcome::Sent);
        let mut events = vec![Event::Final(format!("Начало{big}"))];
        let mut chunks: Vec<String> = Vec::new();
        let mut polls = 0;
        loop {
            polls += 1;
            assert!(polls < 50, "no end: {all:?}");
            let e = c.poll(std::mem::take(&mut events), live(prev), t0);
            let s = sends(&e);
            assert!(s.len() <= 1, "more than one send per poll: {s:?}");
            if let Some((commit, _)) = s.first() {
                assert!(commit.len() <= 3000, "chunk of {} bytes", commit.len());
                assert!(!has_orb(&e, OrbPhase::Success, ""), "success before the last chunk went out");
                // The window does not take the second chunk at first: the same
                // chunk must be offered again, not the next one.
                if chunks.len() == 1 {
                    let again = c.poll(vec![], live(Some(SendOutcome::GateClosed)), t0);
                    assert_eq!(sends(&again), vec![s[0].clone()], "closed gate must re-offer the same chunk");
                }
                chunks.push(commit.clone());
                prev = Some(SendOutcome::Sent);
            } else {
                prev = None;
            }
            let done = e.contains(&Effect::Done);
            all.extend(e);
            if done {
                break;
            }
        }
        assert!(chunks.len() >= 3, "{} chunks", chunks.len());
        assert_eq!(chunks.concat(), big);
        assert_eq!(count(&all, &Effect::Done), 1);
        assert!(has_orb(&all, OrbPhase::Success, ""));
    }

    #[test]
    fn hypothesis_after_final_ignored_and_finish_once() {
        let t0 = Instant::now();
        let mut c = live_with(t0, "Раз");
        let mut all = Vec::new();
        let e = c.poll(
            vec![hyp("Раз два", ""), Event::Final("Раз два".into()), hyp("Раз два три", "")],
            live(Some(SendOutcome::Sent)),
            t0,
        );
        assert_eq!(sends(&e), vec![(" два".to_string(), String::new())]);
        all.extend(e);
        let e = c.poll(vec![hyp("Раз два три четыре", "")], live(Some(SendOutcome::Sent)), t0);
        assert!(sends(&e).is_empty(), "{e:?}");
        all.extend(e);
        for _ in 0..3 {
            let e = c.poll(vec![hyp("ещё", ""), Event::Final("ещё".into())], live(None), t0);
            assert!(sends(&e).is_empty(), "{e:?}");
            assert!(!e.iter().any(|x| matches!(x, Effect::Paste(_) | Effect::Clipboard(_))), "{e:?}");
            all.extend(e);
        }
        assert_eq!(count(&all, &Effect::Done), 1);
        assert_eq!(all.iter().filter(|x| matches!(x, Effect::Orb(OrbPhase::Success, _))).count(), 1);
    }

    /// Delivers "Раз два" to the window, then breaks delivery with `breaker`
    /// (flags and outcome of the poll that follows the second send).
    fn detached_by(breaker: Flags) -> (Coordinator<u32>, Vec<Effect>) {
        let t0 = Instant::now();
        let mut c = live_with(t0, "Раз");
        let e = c.poll(vec![hyp("Раз два", "")], live(Some(SendOutcome::Sent)), t0);
        assert_eq!(sends(&e), vec![(" два".to_string(), String::new())]);
        let mut all = c.poll(vec![hyp("Раз два три", "")], breaker, t0);
        assert!(sends(&all).is_empty(), "sent to a window that is gone: {all:?}");
        assert_eq!(c.delivery(), Some(Delivery::Detached));
        // Focus back and field on again: the old window still gets nothing.
        let e = c.poll(vec![hyp("Раз два три четыре", "")], live(None), t0);
        assert!(sends(&e).is_empty(), "{e:?}");
        all.extend(e);
        let e = c.poll(vec![Event::Final("Раз два три четыре".into())], live(None), t0);
        assert!(sends(&e).is_empty(), "{e:?}");
        all.extend(e);
        (c, all)
    }

    #[test]
    fn focus_loss_detaches_and_final_goes_to_clipboard() {
        let cases = [
            ("focus moved", flags(true, false, Some(SendOutcome::Sent))),
            ("field disabled", flags(false, true, Some(SendOutcome::Sent))),
            ("window gone", flags(true, true, Some(SendOutcome::Nobody))),
        ];
        for (name, breaker) in cases {
            let mut out = Vec::new();
            let logs = capture_logs(|| out = detached_by(breaker).1);
            // The whole final, not only the undelivered rest.
            assert!(out.contains(&Effect::Clipboard("Раз два три четыре".into())), "{name}: {out:?}");
            assert!(!out.iter().any(|x| matches!(x, Effect::Paste(_))), "{name}: {out:?}");
            assert!(has_orb(&out, OrbPhase::Notice, FOCUS_CHANGED), "{name}: {out:?}");
            assert_eq!(count(&out, &Effect::Done), 1, "{name}");
            assert!(logs.contains("INFO"), "{name}: reason for the clipboard must be logged, got: {logs}");
        }
    }

    #[test]
    fn divergence_falls_back_to_clipboard() {
        let mut e = Vec::new();
        let logs = capture_logs(|| {
            let t0 = Instant::now();
            let mut c = live_with(t0, "Привет мир");
            e = c.poll(vec![Event::Final("Совсем иначе".into())], live(Some(SendOutcome::Sent)), t0);
            e.extend(c.poll(vec![], live(None), t0));
        });
        assert!(e.contains(&Effect::Clipboard("Совсем иначе".into())), "{e:?}");
        assert!(!sends(&e).iter().any(|(commit, _)| commit.contains("Совсем")), "{e:?}");
        assert_eq!(count(&e, &Effect::Done), 1);
        assert!(logs.contains("WARN"), "divergence must be warned, got: {logs}");
    }

    #[test]
    fn delivery_logs_never_contain_text() {
        let logs = capture_logs(|| {
            let t0 = Instant::now();
            let mut c = live_with(t0, "секретное");
            c.poll(vec![hyp("секретное слово", "")], flags(true, false, Some(SendOutcome::Sent)), t0);
            c.poll(vec![Event::Final("секретное слово".into())], live(None), t0);
            let mut c = live_with(t0, "тайное");
            c.poll(vec![Event::Final("другое тайное".into())], live(Some(SendOutcome::Sent)), t0);
            // The final part shrank below what was already delivered.
            let mut c = live_with(t0, "секретное слово");
            c.poll(vec![hyp("секретное", "")], live(Some(SendOutcome::Sent)), t0);
        });
        assert!(!logs.contains("секрет"), "{logs}");
        assert!(!logs.contains("тайное"), "{logs}");
    }

    #[test]
    fn error_clears_preedit_keeps_committed() {
        let t0 = Instant::now();
        let mut c = started(t0);
        let e = c.poll(vec![hyp("Раз ", "два")], live(None), t0);
        assert_eq!(sends(&e), vec![("Раз ".to_string(), "два".to_string())]);
        assert!(!c.failed());
        let mut all = c.poll(vec![Event::Error("Нет сети".into())], live(Some(SendOutcome::Sent)), t0);
        assert!(c.failed());
        for _ in 0..2 {
            all.extend(c.poll(vec![], live(Some(SendOutcome::Sent)), t0));
        }
        // Only the preedit is withdrawn; committed text stays where it is, the
        // withdrawn part goes to the clipboard.
        assert_eq!(sends(&all), vec![(String::new(), String::new())], "{all:?}");
        assert!(all.iter().any(|x| matches!(x, Effect::Orb(OrbPhase::Error, t) if t.starts_with("Нет сети"))), "{all:?}");
        assert!(!all.iter().any(|x| matches!(x, Effect::Paste(_))), "{all:?}");
        assert_eq!(all.iter().filter(|x| matches!(x, Effect::Clipboard(_))).cloned().collect::<Vec<_>>(), vec![Effect::Clipboard("два".into())]);
        assert_eq!(count(&all, &Effect::Done), 1);
        // The next dictation may start and clears the flag.
        assert!(c.start(1, t0 + Duration::from_secs(1)).is_ok());
        assert!(!c.failed());
    }

    /// Paste dictation into surface 1 at `at` with final `text`; returns its effects.
    fn paste_dictation(c: &mut Coordinator<u32>, target: u32, at: Instant, text: &str) -> Vec<Effect> {
        assert!(c.start(target, at).is_ok());
        let mut e = c.poll(vec![hyp(text, "")], flags(false, true, None), at);
        e.extend(c.poll(vec![Event::Final(text.into())], flags(false, true, None), at));
        assert_eq!(count(&e, &Effect::Done), 1, "{e:?}");
        e
    }

    #[test]
    fn continuation_space_applies_to_paste() {
        let t0 = Instant::now();
        let secs = |s| t0 + Duration::from_secs(s);

        let mut c = Coordinator::new();
        paste_dictation(&mut c, 1, t0, "Привет");
        let e = paste_dictation(&mut c, 1, secs(5), "мир");
        assert!(e.contains(&Effect::Paste(" мир".into())), "same field within 15 s: {e:?}");

        // Punctuation first: no space.
        let e = paste_dictation(&mut c, 1, secs(6), ", и всё");
        assert!(e.contains(&Effect::Paste(", и всё".into())), "{e:?}");

        // Too late.
        let mut c = Coordinator::new();
        paste_dictation(&mut c, 1, t0, "Привет");
        let e = paste_dictation(&mut c, 1, secs(16), "мир");
        assert!(e.contains(&Effect::Paste("мир".into())), "after 15 s: {e:?}");

        // Another field.
        let mut c = Coordinator::new();
        paste_dictation(&mut c, 1, t0, "Привет");
        let e = paste_dictation(&mut c, 2, secs(5), "мир");
        assert!(e.contains(&Effect::Paste("мир".into())), "other field: {e:?}");

        // The previous text ended with a space (Final is not trimmed).
        let mut c = Coordinator::new();
        paste_dictation(&mut c, 1, t0, "Привет ");
        let e = paste_dictation(&mut c, 1, secs(5), "мир");
        assert!(e.contains(&Effect::Paste("мир".into())), "previous ended with a space: {e:?}");
    }

    #[test]
    fn paste_drops_leading_whitespace_of_final() {
        let t0 = Instant::now();
        let mut c = Coordinator::new();
        let e = paste_dictation(&mut c, 1, t0, "  Привет");
        assert!(e.contains(&Effect::Paste("Привет".into())), "no continuation: {e:?}");
        let e = paste_dictation(&mut c, 1, t0 + Duration::from_secs(5), "  мир");
        assert!(e.contains(&Effect::Paste(" мир".into())), "continuation: exactly one space: {e:?}");
    }

    #[test]
    fn cancelled_preedit_withdrawal_waits_for_open_gate() {
        let t0 = Instant::now();
        let mut c = started(t0);
        c.poll(vec![hyp("", "черновик")], live(None), t0);
        let e = c.cancel(true);
        assert!(sends(&e).contains(&(String::new(), String::new())), "{e:?}");
        // Poll after poll: sent while the gate stays closed, done once the window takes it.
        assert!(c.withdrawal(None, Some(&1)), "first try on the next poll");
        assert!(c.withdrawal(Some(SendOutcome::GateClosed), Some(&1)), "closed gate: retry");
        assert!(c.withdrawal(Some(SendOutcome::GateClosed), Some(&1)), "still closed: retry again");
        assert!(!c.withdrawal(Some(SendOutcome::Sent), Some(&1)), "taken: nothing more");
        assert!(!c.withdrawal(None, Some(&1)));

        // The window is gone: settled too.
        assert!(c.start(1, t0).is_ok());
        c.poll(vec![hyp("", "черновик")], live(None), t0);
        c.cancel(false);
        assert!(c.withdrawal(None, Some(&1)));
        assert!(!c.withdrawal(Some(SendOutcome::Nobody), Some(&1)));
        assert!(!c.withdrawal(None, Some(&1)));

        // Focus moved to another window: the withdrawal is dropped, not sent there.
        assert!(c.start(1, t0).is_ok());
        c.poll(vec![hyp("", "черновик")], live(None), t0);
        c.cancel(true);
        assert!(!c.withdrawal(None, Some(&2)));
        assert!(!c.withdrawal(None, Some(&1)), "dropped for good");

        // No preedit was shown: nothing to withdraw.
        assert!(c.start(1, t0).is_ok());
        c.poll(vec![hyp("Раз", "")], live(None), t0);
        c.poll(vec![], live(Some(SendOutcome::Sent)), t0);
        c.cancel(true);
        assert!(!c.withdrawal(None, Some(&1)));
    }

    /// #520: live delivery detached on «field disabled», then the session
    /// said nothing more — the dictation held on for hours.
    #[test]
    fn a_silent_session_is_given_up() {
        use super::{SESSION_SILENCE, SILENT};
        let t0 = Instant::now();
        let mut c = live_with(t0, "Раз");
        c.poll(vec![hyp("Раз два", "")], flags(false, true, Some(SendOutcome::Sent)), t0);
        assert_eq!(c.delivery(), Some(Delivery::Detached));
        assert_eq!(c.silence_deadline(), Some(t0 + SESSION_SILENCE));

        // Any sign of life (the level, not passed to `poll`) moves the deadline.
        let t1 = t0 + Duration::from_secs(100);
        c.alive(t1);
        let almost = t1 + SESSION_SILENCE - Duration::from_millis(1);
        assert!(!c.silent(almost));
        assert!(c.poll(vec![], live(None), almost).is_empty(), "a quiet session at work is not cut");

        let late = t1 + SESSION_SILENCE;
        assert!(c.silent(late));
        let e = c.poll(vec![], live(None), late);
        assert!(e.contains(&Effect::Clipboard("Раз два".into())), "what was heard is kept: {e:?}");
        assert!(e.iter().any(|x| matches!(x, Effect::Orb(OrbPhase::Error, t) if t.starts_with(SILENT))), "{e:?}");
        assert_eq!(count(&e, &Effect::Done), 1);
        assert!(c.failed());
        assert_eq!(c.delivery(), None, "the next dictation may start");
        assert_eq!(c.silence_deadline(), None);

        // Events passed to `poll` count as life too.
        let mut c = started(t0);
        c.poll(vec![hyp("Раз", "")], flags(false, true, None), t0 + SESSION_SILENCE);
        assert_eq!(c.silence_deadline(), Some(t0 + SESSION_SILENCE * 2));

        // The session ended (final text waits for the window's gate): no silence to watch.
        let mut c = started(t0);
        c.poll(vec![hyp("Раз", "")], live(None), t0);
        c.poll(vec![Event::Final("Раз.".into())], live(Some(SendOutcome::GateClosed)), t0);
        assert_eq!(c.silence_deadline(), None);
        assert!(!c.silent(t0 + SESSION_SILENCE * 10));
    }

    #[test]
    fn error_keeps_recognized_text_in_clipboard() {
        let t0 = Instant::now();
        let tagged = |e: &[Effect], text: &str| e.iter().any(|x| matches!(x, Effect::Orb(OrbPhase::Error, t) if t.starts_with(text)));

        // Paste route: everything heard goes to the clipboard.
        let mut c = started(t0);
        c.poll(vec![hyp("Раз два", "")], flags(false, true, None), t0);
        let e = c.poll(vec![Event::Error("Нет сети".into())], flags(false, true, None), t0);
        assert!(e.contains(&Effect::Clipboard("Раз два".into())), "{e:?}");
        assert!(tagged(&e, "Нет сети"), "{e:?}");
        assert!(!e.iter().any(|x| matches!(x, Effect::Paste(_))), "{e:?}");
        assert_eq!(count(&e, &Effect::Done), 1);
        assert!(c.failed());

        // The session ended without a final: the tail counts as well.
        let mut c = started(t0);
        c.poll(vec![hyp("Раз", " два")], flags(false, true, None), t0);
        let e = c.poll(vec![Event::Exited], flags(false, true, None), t0);
        assert!(e.contains(&Effect::Clipboard("Раз два".into())), "{e:?}");
        assert!(tagged(&e, "Vox завершился без результата"), "{e:?}");

        // A hypothesis in the same poll as the error is not lost.
        let mut c = started(t0);
        let e = c.poll(vec![hyp("Раз", ""), Event::Error("Нет сети".into())], flags(false, true, None), t0);
        assert!(e.contains(&Effect::Clipboard("Раз".into())), "{e:?}");

        // Detached: the whole text, the window got none of it after the break.
        let mut c = live_with(t0, "Раз");
        c.poll(vec![hyp("Раз два", "")], flags(true, false, Some(SendOutcome::Sent)), t0);
        assert_eq!(c.delivery(), Some(Delivery::Detached));
        let e = c.poll(vec![Event::Error("Нет сети".into())], live(None), t0);
        assert!(e.contains(&Effect::Clipboard("Раз два".into())), "{e:?}");

        // Live, gate closed: the committed text the window never took goes to the clipboard.
        let mut c = started(t0);
        c.poll(vec![hyp("Раз два", "")], live(None), t0);
        let e = c.poll(vec![Event::Error("Нет сети".into())], live(Some(SendOutcome::GateClosed)), t0);
        assert!(e.contains(&Effect::Clipboard("Раз два".into())), "{e:?}");
        assert!(sends(&e).is_empty(), "nothing more goes to the window: {e:?}");

        // Nothing heard: no clipboard, the plain error.
        let mut c = started(t0);
        let e = c.poll(vec![Event::Error("Нет сети".into())], live(None), t0);
        assert!(!e.iter().any(|x| matches!(x, Effect::Clipboard(_))), "{e:?}");
        assert!(has_orb(&e, OrbPhase::Error, "Нет сети"), "{e:?}");
    }

    #[test]
    fn dead_service_ends_the_dictation_with_its_error() {
        // What the link reports when nova-voxd dies mid-dictation: the error,
        // then Exited. Heard text is kept, the error orb names the cause.
        let t0 = Instant::now();
        let died = nova_voice::link::DIED;
        let mut c = started(t0);
        c.poll(vec![hyp("Раз два", " три")], flags(false, true, None), t0);
        let e = c.poll(vec![Event::Error(died.into()), Event::Exited], flags(false, true, None), t0);
        assert!(e.contains(&Effect::Clipboard("Раз два три".into())), "{e:?}");
        assert!(e.iter().any(|x| matches!(x, Effect::Orb(OrbPhase::Error, t) if t.starts_with(died))), "{e:?}");
        assert_eq!(count(&e, &Effect::Done), 1);
        assert!(c.failed());
        // Nothing heard: the plain error; the next dictation may start.
        let mut c = started(t0);
        let e = c.poll(vec![Event::Error(died.into()), Event::Exited], live(None), t0);
        assert!(has_orb(&e, OrbPhase::Error, died), "{e:?}");
        assert!(c.start(1, t0).is_ok());
    }

    #[test]
    fn continuation_space_applies_to_live() {
        let t0 = Instant::now();
        let mut c = Coordinator::new();
        paste_dictation(&mut c, 1, t0, "Привет");
        assert!(c.start(1, t0 + Duration::from_secs(3)).is_ok());
        let e = c.poll(vec![hyp("мир", "")], live(None), t0 + Duration::from_secs(3));
        assert_eq!(sends(&e), vec![(" мир".to_string(), String::new())]);
    }

    #[test]
    fn start_refused_while_previous_finishing() {
        let t0 = Instant::now();
        let mut c = started(t0);
        c.stop();
        let refused = c.start(1, t0 + Duration::from_secs(1));
        assert_eq!(refused, Err(Effect::Orb(OrbPhase::Notice, BUSY.into())));
        // The refused start did not disturb the finishing dictation.
        let e = c.poll(vec![hyp("Раз", ""), Event::Final("Раз".into())], flags(false, true, None), t0);
        assert!(e.contains(&Effect::Paste("Раз".into())), "{e:?}");
        assert!(e.contains(&Effect::Done));
        assert!(c.start(1, t0 + Duration::from_secs(2)).is_ok());
    }

    #[test]
    fn silent_cancel_hides_orb() {
        let t0 = Instant::now();
        let mut c = started(t0);
        c.poll(vec![hyp("", "черновик")], live(None), t0);
        let e = c.cancel(true);
        assert!(has_orb(&e, OrbPhase::Hidden, ""), "{e:?}");
        assert!(!e.iter().any(|x| matches!(x, Effect::Orb(_, t) if t == CANCELLED)), "{e:?}");
        assert!(sends(&e).contains(&(String::new(), String::new())), "preedit must be withdrawn: {e:?}");
        assert_eq!(c.delivery(), None);

        assert!(c.start(1, t0).is_ok());
        let e = c.cancel(false);
        assert!(has_orb(&e, OrbPhase::Notice, CANCELLED), "{e:?}");
        assert_eq!(c.delivery(), None);
    }

    #[derive(Clone)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn capture_logs(f: impl FnOnce()) -> String {
        let buf = Buf(Arc::new(Mutex::new(Vec::new())));
        let out = buf.clone();
        let sub = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .with_writer(move || out.clone())
            .finish();
        tracing::subscriber::with_default(sub, || {
            // Other test threads may have cached "no interest" for these callsites.
            tracing::callsite::rebuild_interest_cache();
            f()
        });
        let bytes = buf.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

}

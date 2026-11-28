// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Native Vox integration and «Голос NovaOS». Recording, recognition, speech and
//! the keyring run in one `nova-voxd` service ([`nova_voice::Link`]),
//! started on demand and stopped when idle; its messages arrive through a
//! pipe the event loop watches, so nothing here waits for it. Dictation is
//! [`flow`]; the voice of the system — speech for any client of the control
//! socket, the conversation's microphone — is [`service`] over [`speech`],
//! set up by [`settings`]; Settings → Голос is its [`page`]. What of it is
//! free of Wayland lives in `nova-voice-shell`.
pub mod dictionary;
mod flow;
pub(crate) mod page;
mod service;
pub(crate) use nova_voice_shell::{coordinator, release, settings, speech};

use std::time::{Duration, Instant};
use nova_voice::{KeyJob, KeyOf, Link, SttEngine};
use nova_render::OrbPhase;
use smithay::reexports::{calloop::{generic::Generic, Interest, LoopHandle, Mode, PostAction}, wayland_server::protocol::wl_surface::WlSurface};
use crate::state::NovaState;
use crate::keyboard::text_input::SendOutcome;
use coordinator::{Coordinator, Effect};

/// How long `nova-voxd` stays with nothing to do (no dictation, speech or
/// conversation) before it is stopped; the next request starts it again.
/// `NOVA_VOXD_LINGER_MS` shortens it for checks.
const VOXD_LINGER: Duration = Duration::from_secs(120);


fn linger() -> Duration {
    std::env::var("NOVA_VOXD_LINGER_MS").ok().and_then(|ms| ms.parse().ok()).map_or(VOXD_LINGER, Duration::from_millis)
}

/// Who runs the one microphone session of `nova-voxd` now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Dictation,
    Conversation,
}

/// `nova-voxd`, or the program `NOVA_VOXD` names (checks run `nova-voxd --fake`).
fn voxd() -> nova_voice::Program {
    match std::env::var_os("NOVA_VOXD").filter(|p| !p.is_empty()) {
        Some(path) => nova_voice::Program { path: path.into(), args: Vec::new() },
        None => nova_voice::Program::find("nova-voxd"),
    }
}

pub struct Voice {
    hud: crate::dictation::orb::VoiceHud,
    status: String,
    configured: bool,
    /// The service said the engine's key is not stored (not merely that the
    /// keyring did not answer): only then does dictation send the user to add one.
    key_missing: bool,
    editing: bool,
    key: String,
    busy: bool,
    /// Hold / tap / double-tap of the dictation key.
    gesture: crate::dictation::gesture::Gesture,
    /// The pending gesture timer.
    tick_token: Option<smithay::reexports::calloop::RegistrationToken>,
    /// A shortcut made with the dictation key: its press went to the client
    /// (or it acts as a virtual ⌘) until it is released.
    forwarded: crate::input::ForwardedTrigger,
    /// Sessions and key jobs in `nova-voxd`.
    link: Link,
    /// Since when `nova-voxd` runs with nothing to do, and how long it may.
    idle_since: Option<Instant>,
    linger: Duration,
    target: Option<WlSurface>,
    /// Text for Ctrl+V and when it became ready.
    pending: Option<(String, Instant)>,
    coord: Coordinator<WlSurface>,
    prev_send: Option<SendOutcome>,
    /// Outcome of the previous cancelled-preedit withdrawal send.
    prev_withdraw: Option<SendOutcome>,
    /// The voice of the system: speeches, lists of voices, the conversation.
    speech: speech::Speech,
    /// Whose the running session is.
    owner: Owner,
    /// Settings → Голос.
    page: page::Page,
    /// Settings → Голосовой ввод → «Словарь».
    dict: dictionary::DictPage,
    /// Who hears: its key is the one Settings → Голосовой ввод shows.
    engine: SttEngine,
    /// Whose key the key job in flight is about.
    job_of: Option<KeyOf>,
    /// The engine changed while a key job ran: check its key when that ends.
    recheck: bool,
    /// The key job running is one nobody asked for (at start, after another
    /// engine): the keyring not answering then is said in Settings → Голос,
    /// not by the orb over a desktop where nobody dictates.
    quiet: bool,
}

impl Voice {
    /// The text fields of Settings' pages (Голос, the dictionary, the
    /// Помощник's «Агенты»): one of them has the keyboard at a time.
    pub(crate) fn fields(&mut self) -> &mut nova_voice_shell::page::fields::Fields {
        &mut self.page.fields
    }

    /// The fields' text and caret as a page draws one.
    pub(crate) fn field_view(&self, id: nova_settings::FieldId) -> nova_settings::Field {
        self.page.fields.view(id)
    }

    /// Starts `nova-voxd` right away to learn whether a key is stored (it
    /// stops again after [`VOXD_LINGER`] with nothing to do). Each
    /// service's pipe is watched by `handle`: its messages are taken in
    /// during the dispatch and handled by `poll_voice` right after it.
    /// `check_key`: ask `nova-voxd` at once whether `engine`'s key is
    /// stored (the agent desk does not: dictation is the user's desktop's).
    pub fn new(handle: LoopHandle<'static, NovaState>, check_key: bool, engine: SttEngine) -> Self {
        let watch = move |w: nova_voice::Watch| {
            let generation = w.generation;
            let source = Generic::new(w.lines, Interest::READ, Mode::Level);
            handle
                .insert_source(source, move |_, pipe, state| {
                    Ok(if state.voice.link.readable(generation, pipe) { PostAction::Continue } else { PostAction::Remove })
                })
                .map_err(|e| tracing::warn!(error = %e.error, "vox: cannot watch nova-voxd"))
                .is_ok()
        };
        let mut v = Self {
            hud: Default::default(), status: String::new(), configured: false, key_missing: false, editing: false, key: String::new(), busy: false,
            gesture: crate::dictation::gesture::Gesture::new(crate::dictation::gesture::Timing::new(120, true)), tick_token: None, forwarded: Default::default(),
            link: Link::new(voxd(), watch), idle_since: None, linger: linger(), target: None, pending: None,
            coord: Coordinator::new(), prev_send: None, prev_withdraw: None,
            speech: Default::default(), owner: Owner::Dictation, page: Default::default(), dict: Default::default(), engine, job_of: None, recheck: false, quiet: false,
        };
        if check_key {
            v.check_quietly();
        }
        v
    }

    /// A dictation records or is still being delivered (the conversation's
    /// microphone is not a dictation).
    pub fn active(&self) -> bool { self.dictating() || self.coord.delivery().is_some() }

    /// A voice conversation is on, or NovaOS speaks ([`speech::Speech::in_conversation`]).
    pub fn in_conversation(&self) -> bool { self.speech.in_conversation() }

    /// The session running is a dictation's.
    fn dictating(&self) -> bool { self.link.session_active() && self.owner == Owner::Dictation }

    /// `poll_voice` has time-based work at the monitor's pace: the orb
    /// animates or fades, text waits for a field's gate or for modifiers, a
    /// preedit is withdrawn.
    pub fn ticking(&self) -> bool {
        self.hud.phase() != OrbPhase::Hidden || self.active() || self.pending.is_some() || self.coord.withdraw.is_some()
    }

    /// The next moment of `nova-voxd`'s own: an answer it owes is overdue,
    /// a dictation's session has been silent too long, or it has idled long
    /// enough to stop. One deadline, not a tick.
    pub fn next_due(&self) -> Option<Instant> {
        [self.link.ack_deadline(), self.coord.silence_deadline(), self.idle_since.map(|since| since + self.linger)].into_iter().flatten().min()
    }

    /// Stop `nova-voxd` once it has had nothing to do for [`VOXD_LINGER`].
    pub fn release_idle(&mut self, now: Instant) {
        if !self.link.idle() || self.busy {
            self.idle_since = None;
            return;
        }
        let since = *self.idle_since.get_or_insert(now);
        if now >= since + self.linger {
            self.link.release();
            self.idle_since = None;
        }
    }

    pub fn cancel(&mut self) { self.cancel_with(false); }

    fn cancel_with(&mut self, silent: bool) {
        // Events of the cancelled session are no longer delivered.
        // The conversation's microphone is not a dictation to cancel.
        if self.owner == Owner::Dictation { self.link.cancel(); }
        self.prev_send = None;
        self.pending = None;
        self.target = None;
        self.prev_withdraw = None;
        for effect in self.coord.cancel(silent) {
            match effect {
                // Sent by `poll_voice` through `Coordinator::withdrawal`.
                Effect::Send { .. } => {}
                Effect::Orb(phase, text) => { self.hud.show(phase, &text); self.status = text; }
                Effect::Paste(_) | Effect::Clipboard(_) | Effect::Done => {}
            }
        }
    }

    /// The orb of dictation.
    pub fn hud(&self) -> &crate::dictation::orb::VoiceHud { &self.hud }

    pub fn hud_mut(&mut self) -> &mut crate::dictation::orb::VoiceHud { &mut self.hud }

    /// A key for the engine is being typed in Settings: keys go there, not to shortcuts.
    pub fn editing_key(&self) -> bool { self.editing }

    /// A key job runs in `nova-voxd`.
    pub fn busy(&self) -> bool { self.busy }

    /// A key for the engine is stored in `nova-voxd`.
    pub fn configured(&self) -> bool { self.configured }

    /// The engine's key is known to be missing (`MissingKey`), not just unread.
    pub fn key_missing(&self) -> bool { self.key_missing }

    /// What the service answered about the key: stored, or not stored.
    pub fn key_answer(&mut self, stored: bool, text: String) {
        self.configured = stored;
        self.key_missing = !stored;
        self.status = text;
    }

    /// Some of a key is typed.
    pub fn has_typed_key(&self) -> bool { !self.key.is_empty() }

    /// What dictation and the key are doing, in words.
    pub fn status(&self) -> &str { &self.status }

    /// Settings → Голосовой ввод → «Словарь».
    pub fn dict_model(&self) -> nova_shell_ui::settings::DictModel { self.dict.model(&self.page.fields) }

    /// Settings → Голосовой ввод starts typing a key, unless a job or a dictation runs.
    pub fn begin_key(&mut self) {
        if !self.busy && !self.active() {
            self.editing = true;
            self.key.clear();
        }
    }

    /// Store the key typed so far. Returns whether a job started.
    pub fn store_typed_key(&mut self) -> bool {
        if !self.editing || self.key.is_empty() || self.busy { return false; }
        let key = std::mem::take(&mut self.key);
        self.editing = false;
        self.key_job(KeyJob::Store(nova_voice::Secret(key)));
        true
    }

    /// Hold / tap / double-tap of the dictation key.
    pub fn gesture(&self) -> &crate::dictation::gesture::Gesture { &self.gesture }

    pub fn gesture_mut(&mut self) -> &mut crate::dictation::gesture::Gesture { &mut self.gesture }

    /// A shortcut made with the dictation key: its press went to the client
    /// (or it acts as a virtual ⌘) until it is released.
    pub fn forwarded_mut(&mut self) -> &mut crate::input::ForwardedTrigger { &mut self.forwarded }

    /// The pending gesture timer, swapped for `token`; the old one is returned to be removed.
    pub fn swap_tick_token(&mut self, token: Option<smithay::reexports::calloop::RegistrationToken>) -> Option<smithay::reexports::calloop::RegistrationToken> {
        std::mem::replace(&mut self.tick_token, token)
    }

    /// The fields of Settings → Голос (and its dictionary).
    pub fn page_fields(&self) -> &page::fields::Fields { &self.page.fields }

    /// Settings → Голосовой ввод → «Словарь» is open.
    pub fn dict_open(&self) -> bool { self.dict.open }

    pub fn discard_key(&mut self) {
        self.editing = false;
        self.key.clear();
    }

    /// A job on the key of the engine that hears.
    pub fn key_job(&mut self, job: KeyJob) {
        if self.busy || self.active() { return; }
        let Some(of) = self.engine.caps().key else { return };
        self.busy = true;
        self.quiet = false;
        self.job_of = Some(of);
        self.link.key_job_of(job, of);
    }

    /// Whether the key is stored, asked by NovaOS itself: its failure shows
    /// no orb ([`Self::quiet_job`]).
    fn check_quietly(&mut self) {
        self.key_job(KeyJob::Check);
        self.quiet = self.busy;
    }

    /// A key job nobody asked for runs: its error is no news for the orb.
    pub fn quiet_job(&self) -> bool {
        self.busy && self.quiet
    }

    /// A key job's answer is about the key Settings shows now (not the
    /// engine's chosen before it).
    pub fn key_is_current(&self) -> bool {
        self.job_of == self.engine.caps().key
    }

    /// The key job ended: one the engine changed under is checked again.
    pub fn key_job_done(&mut self) {
        self.busy = false;
        if std::mem::take(&mut self.recheck) {
            self.check_quietly();
        }
    }

    pub fn engine(&self) -> SttEngine { self.engine }

    /// Hear with `engine` from the next session on, and learn whether its key is stored.
    pub fn set_engine(&mut self, engine: SttEngine) {
        if engine == self.engine { return; }
        self.engine = engine;
        self.discard_key();
        self.configured = false;
        self.key_missing = false;
        self.status.clear();
        // A job in flight is about the old engine's key: check after it.
        self.recheck = self.busy;
        self.check_quietly();
    }
}

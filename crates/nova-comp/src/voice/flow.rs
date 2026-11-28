// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation flow on `NovaState`: start, stop and cancel, the voxd
//! messages `poll_voice` takes in, and delivery by text-input or clipboard.
//! The conversation's session and speech go on to `super::service`.
use crate::frame::clock::Redraw;
use std::{sync::Arc, time::{Duration, Instant}};
use nova_voice::{Event, SessionOptions};
use nova_render::OrbPhase;
use smithay::{backend::input::KeyState, input::keyboard::{FilterResult, Keycode}, reexports::{wayland_server::{protocol::wl_surface::WlSurface, Resource}}, utils::SERIAL_COUNTER, wayland::selection::data_device::set_data_device_selection};
use crate::state::NovaState;
use crate::keyboard::text_input::SendOutcome;
use super::coordinator::{Effect, Flags, FOCUS_CHANGED, NO_SPEECH};
use super::Owner;
use super::release::{can_deliver, release_wait, Release};

const KEYS_HELD: &str = "Клавиши не отпущены — текст в буфере обмена";

impl NovaState {
    pub fn invalidate_voice_focus(&mut self, focused: Option<&WlSurface>) {
        if self.voice.target.as_ref() != focused { self.voice.target = None; }
    }

    /// Do not submit a partial transcript while the final recognition or paste
    /// is still outstanding. The user presses Enter again after delivery.
    pub fn voice_guards_submit(&mut self, evdev: u32, pressed: bool) -> bool {
        if !pressed || !matches!(evdev, 28 | 96) || self.voice.editing || !self.passwords.is_empty() {
            return false;
        }
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let awaiting = self.voice.coord.awaiting_text(focus.as_ref())
            || (self.voice.pending.is_some() && self.voice.target.is_some() && self.voice.target == focus);
        if !awaiting { return false; }
        self.input.swallowed_keys_mut().press(evdev);
        let text = "Дождитесь готовности текста и нажмите Enter ещё раз";
        self.voice.status = text.into();
        self.voice.hud.show(self.voice.hud.phase(), text);
        self.frame.redraw(Redraw::Voice);
        true
    }

    /// Starts a dictation into the focused surface; false when refused.
    pub fn voice_start(&mut self) -> bool {
        self.frame.redraw(Redraw::Voice);
        if self.voice.pending.is_some() {
            // Keep the original destination until modifiers are released and
            // poll_voice commits the previous result.
            self.voice.status = "Отпустите клавиши для вставки текста".into();
            return false;
        }
        if self.settings.voice_enabled() && !self.voice.configured && !self.voice.key_missing() {
            // The key was never read: at login the keyring may still have been
            // locked and its check failed. Ask again rather than send the user
            // to add a key that is there; the next press dictates.
            self.voice.key_job(nova_voice::KeyJob::Check);
            self.voice.status = "Смотрю ключ в связке ключей — нажмите ещё раз через секунду".into();
            self.voice.hud.show(OrbPhase::Notice, &self.voice.status);
            return false;
        }
        if !self.settings.voice_enabled() || !self.voice.configured {
            self.open_settings_at(nova_shell_ui::settings_section::VOICE);
            self.voice.status = "Включите Vox и добавьте ключ Soniox".into();
            self.voice.hud.show(OrbPhase::Notice, &self.voice.status);
            return false;
        }
        // Never dictate into the password dialog.
        if self.voice.busy || !self.passwords.is_empty() { return false; }
        let Some(target) = self.seat.get_keyboard().and_then(|k| k.current_focus()) else {
            self.voice.status = "Сначала выберите поле в приложении".into();
            self.voice.hud.show(OrbPhase::Notice, &self.voice.status);
            return false;
        };
        if let Err(refusal) = self.voice.coord.start(target.clone(), Instant::now()) {
            self.run_voice_effect(refusal, Instant::now());
            return false;
        }
        let opts = SessionOptions { pause_after: Some(Duration::from_secs(u64::from(self.settings.voice_pause_s()))), engine: self.voice.engine(), ..Default::default() };
        // One microphone: a conversation waits while the user dictates.
        if self.voice.speech.listening() {
            self.conversation_pause();
        }
        // A late Exited of a previous session cannot end this dictation: the
        // link delivers events of the current session only.
        self.voice.link.start(opts);
        self.voice.owner = Owner::Dictation;
        self.voice.target = Some(target);
        self.voice.prev_send = None;
        self.voice.status = "Подключение к Soniox…".into();
        self.voice.hud.show(OrbPhase::Connecting, "");
        true
    }

    /// Ends the recording; the dictation keeps going until its text is delivered.
    pub fn voice_stop(&mut self) {
        if !self.voice.coord.recording() { return; }
        self.voice.link.stop();
        self.voice.coord.stop();
        self.voice.status = "Распознавание…".into();
        self.voice.hud.show(OrbPhase::Processing, "");
        self.frame.redraw(Redraw::Voice);
    }

    /// Esc (`silent = false`) or a short tap (`silent = true`, orb just hides).
    pub fn voice_cancel(&mut self, silent: bool) {
        self.voice.cancel_with(silent);
        self.frame.redraw(Redraw::Voice);
    }

    /// The last dictation ended with a session error.
    pub fn voice_failed(&self) -> bool { self.voice.coord.failed() }

    /// A dictation is recording (not yet stopped).
    pub fn voice_recording(&self) -> bool { self.voice.coord.recording() }

    pub fn paste_voice_key(&mut self) {
        if !self.voice.editing { return; }
        self.read_clipboard_text(4096, |state, text| match text {
            Ok(text) => state.voice_pasted_key(&text),
            Err(crate::keyboard::paste::NoText::TooLong) => {}
            Err(crate::keyboard::paste::NoText::Unavailable) => {
                state.voice.status = "Не удалось прочитать буфер; введите ключ вручную".into();
                state.frame.redraw(Redraw::Voice);
            }
            Err(crate::keyboard::paste::NoText::Slow) => {
                state.voice.status = format!("Буфер обмена не отдал текст за {} с; введите ключ вручную", crate::keyboard::paste::PASTE_WAIT.as_secs());
                state.frame.redraw(Redraw::Voice);
            }
        });
    }

    fn voice_pasted_key(&mut self, text: &str) {
        if self.voice.editing {
            self.voice.key = text.trim().chars().filter(|c| c.is_ascii_graphic()).take(4096).collect();
            self.frame.redraw(Redraw::Voice);
        }
    }

    /// The dictation target, only while it still holds keyboard focus.
    fn voice_target_focused(&self) -> Option<WlSurface> {
        let keyboard = self.seat.get_keyboard()?;
        let target = self.voice.target.as_ref();
        can_deliver(target, keyboard.current_focus().as_ref(), keyboard.is_grabbed()).then(|| target.cloned()).flatten()
    }

    /// Send dictated text to `target`'s client over text-input (Помощник
    /// too: it is a client like any other).
    fn voice_send(&mut self, target: Option<WlSurface>, commit: &str, preedit: &str, now: Instant) -> SendOutcome {
        match target.and_then(|s| s.client()) {
            Some(client) => self.protocols.text_input_mut().send(&client.id(), commit, preedit, now),
            None => SendOutcome::Nobody,
        }
    }

    fn set_voice_clipboard(&mut self, text: String) {
        let clip = crate::handlers::Clip::Text(text);
        set_data_device_selection(&self.dh, &self.seat, clip.mime_types(), Arc::new(clip));
    }

    fn run_voice_effect(&mut self, effect: Effect, now: Instant) {
        match effect {
            Effect::Send { commit, preedit } => {
                // text-input objects belong to the client, not the window: never
                // send unless the target itself still has keyboard focus.
                let target = self.voice_target_focused();
                let outcome = self.voice_send(target, &commit, &preedit, now);
                self.voice.prev_send = Some(outcome);
            }
            Effect::Paste(text) => self.voice.pending = Some((text, now)),
            Effect::Clipboard(text) => self.set_voice_clipboard(text),
            Effect::Orb(phase, text) => {
                self.voice.hud.show(phase, &text);
                self.voice.status = if phase == OrbPhase::Success { "Текст напечатан".into() } else { text };
            }
            Effect::Done => if self.voice.pending.is_none() { self.voice.target = None; },
        }
        self.frame.redraw(Redraw::Voice);
    }

    pub fn poll_voice(&mut self) {
        let now = Instant::now();
        // A service that owes an answer for too long is given up here; its
        // session and key job end with an error below.
        self.voice.link.tick(now);
        let mut dictation = Vec::new();
        let events: Vec<Event> = self.voice.link.events().collect();
        for event in events {
            // The conversation's session is not a dictation (a key job's error comes while busy).
            let key_job = matches!(event, Event::KeyReady(_) | Event::MissingKey(_) | Event::KeyJobDone) || (self.voice.busy && matches!(event, Event::Error(_)));
            if self.voice.owner == Owner::Conversation && !key_job {
                self.conversation_event(event);
                continue;
            }
            // Any word of the session, its level included, shows it alive.
            if !key_job { self.voice.coord.alive(now); }
            match event {
                // An answer about the engine chosen before is not this one's key.
                Event::KeyReady(_) | Event::MissingKey(_) if !self.voice.key_is_current() => {}
                Event::KeyReady(text) => self.voice.key_answer(true, text),
                Event::MissingKey(text) => self.voice.key_answer(false, text),
                Event::KeyJobDone => self.voice.key_job_done(),
                Event::Level(level) => { self.voice.hud.audio_level(level, now); continue; }
                Event::Recording => {
                    if self.voice.coord.recording() {
                        self.voice.status = format!("Говорите · {} — завершить · Esc — отменить", self.settings.voice_trigger().label());
                        self.voice.hud.show(OrbPhase::Recording, "");
                    }
                }
                Event::Finalizing => {
                    if self.voice.coord.delivery().is_some() {
                        self.voice.coord.stop();
                        // Stopped by the pause: a pinned gesture must not wait for a press to stop it.
                        self.reset_gesture();
                        self.voice.status = "Распознавание…".into();
                        self.voice.hud.show(OrbPhase::Processing, "");
                    }
                }
                Event::Exited => dictation.push(Event::Exited),
                // Key jobs report through the same channel.
                // One of NovaOS's own (at start the keyring may still be locked) is said only in Голос.
                Event::Error(text) if self.voice.coord.delivery().is_none() => {
                    if !self.voice.quiet_job() { self.voice.hud.show(OrbPhase::Error, &text); }
                    self.voice.status = text;
                }
                e @ (Event::Hypothesis { .. } | Event::Final(_) | Event::Error(_)) => dictation.push(e),
                // Phrases, speech and echo cancelling are the Помощник window's conversation; dictation never asks for them.
                Event::Utterance(_) | Event::Voice(_) | Event::Near(_) => continue,
                Event::Speaking | Event::Spoken | Event::Failed(_) | Event::Echo(_) | Event::Cut | Event::Heard { .. } => continue,
                Event::Voices(_) => continue,
                // The jobs of Settings → Голос report by their own ids, never here.
                Event::Verified | Event::Recorded { .. } | Event::Clones(_) | Event::Cloning(_) | Event::Cloned(_) | Event::Done => continue,
                // Sound for a client of its own (the phone's), never asked for by the compositor.
                Event::Chunk(_) | Event::Spans(_) | Event::TemporaryKey { .. } => continue,
            }
            self.frame.redraw(Redraw::Voice);
        }
        // Consume microphone events before advancing the visual envelope.
        if self.voice.hud.tick(now, self.settings.motion()) { self.frame.redraw(Redraw::Voice); }
        // Cancelled preedit: withdraw it only from a window that still has focus.
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let prev = self.voice.prev_withdraw.take();
        if self.voice.coord.withdrawal(prev, focus.as_ref()) {
            let outcome = self.voice_send(focus, "", "", now);
            tracing::debug!(?outcome, "vox: cancelled preedit withdrawal");
            self.voice.prev_withdraw = Some(outcome);
        }
        if self.voice.coord.silent(now) {
            // Its session in `nova-voxd` goes too; `poll` below ends the dictation.
            self.voice.link.cancel();
        }
        if self.voice.coord.delivery().is_some() {
            let focused = self.voice_target_focused();
            let flags = Flags {
                // A shell in tmux cannot lay out foot's long preedit overlay.
                // Paste the complete transcript once, with bracketed paste.
                field_enabled: !self.focused_is_terminal() && focused.as_ref().is_some_and(|s| self.protocols.text_input().enabled_on(s)),
                focus_same: focused.is_some(),
                prev_send: self.voice.prev_send.take(),
            };
            let failed_before = self.voice_failed();
            for effect in self.voice.coord.poll(dictation, flags, now) {
                self.run_voice_effect(effect, now);
            }
            if !failed_before && self.voice_failed() {
                // The dictation ends on its own with the error orb: only the gesture resets.
                tracing::info!("vox: session failed, dictation gesture interrupted");
                self.reset_gesture();
            }
        }
        // Speech, lists of voices, the conversation back after a dictation.
        self.speech_tick();
        if let Some(ready) = self.voice.pending.as_ref().map(|(_, ready)| *ready) {
            let Some(keyboard) = self.seat.get_keyboard() else { return };
            let mods = keyboard.modifier_state();
            let release = release_wait(mods.ctrl || mods.alt || mods.shift || mods.logo || self.input.cmd_held(), ready, now);
            if release == Release::Wait { return; }
            let (text, _) = self.voice.pending.take().unwrap();
            if text.trim().is_empty() { self.voice.status = NO_SPEECH.into(); self.voice.hud.show(OrbPhase::Notice, &self.voice.status); }
            else if release == Release::Clipboard {
                // A modifier that never comes up (a lost release) must not hold
                // the text, or block the next dictation, forever.
                tracing::info!("vox: modifiers still held, text left in the clipboard");
                self.set_voice_clipboard(text);
                self.voice.status = KEYS_HELD.into();
                self.voice.hud.show(OrbPhase::Notice, &self.voice.status);
            } else {
                let focus = keyboard.current_focus();
                self.set_voice_clipboard(text);
                if can_deliver(self.voice.target.as_ref(), focus.as_ref(), keyboard.is_grabbed()) {
                    let time = self.start.elapsed().as_millis() as u32;
                    let mut keys = vec![29]; // Ctrl
                    if self.wm.desktop().focused().is_some_and(|id| nova_apps::is_terminal(self.wm.app_id(id))) { keys.push(42); }
                    keys.push(47); // V
                    for k in &keys {
                        keyboard.input::<(), _>(self, Keycode::new(k + 8), KeyState::Pressed, SERIAL_COUNTER.next_serial(), time, |_, _, _| FilterResult::Forward);
                    }
                    for k in keys.iter().rev() {
                        keyboard.input::<(), _>(self, Keycode::new(k + 8), KeyState::Released, SERIAL_COUNTER.next_serial(), time, |_, _, _| FilterResult::Forward);
                    }
                    self.voice.status = "Текст вставлен и скопирован".into();
                    self.voice.hud.show(OrbPhase::Success, "");
                } else { self.voice.status = FOCUS_CHANGED.into(); self.voice.hud.show(OrbPhase::Notice, &self.voice.status); }
            }
            self.voice.target = None;
            self.frame.redraw(Redraw::Voice);
        }
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голосовой ввод: Vox, its key and timing, the dictionary and
//! the Soniox key (`crate::voice`).

use super::Page;
use crate::input::Shortcut;
use crate::state::NovaState;
use crate::dictation::trigger::KeyCapture;
use nova_shell_ui::settings::{DictAction, VoiceAction, VoiceModel};
use nova_settings::SectionModel;

pub(super) struct Voice;

impl Page for Voice {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        let (s, v) = (&state.settings, &state.voice);
        VoiceModel {
            enabled: s.voice_enabled(),
            configured: v.configured(),
            editing: v.editing_key(),
            has_input: v.has_typed_key(),
            busy: v.busy() || v.active(),
            status: v.status().to_owned(),
            trigger_label: nova_words::keys::caption(&s.voice_trigger().label(), state.mac_layout()).into_owned(),
            capturing: state.input.capturing_voice_key(),
            hands_free: s.voice_hands_free(),
            hold_ms: s.voice_hold_ms(),
            pause_s: s.voice_pause_s(),
            engines: nova_voice::SttEngine::ALL.iter().map(|e| e.caps().name.to_owned()).collect(),
            engine: v.engine().index(),
            engine_note: v.engine().caps().note.to_owned(),
            dict: v.dict_model(),
        }
        .into()
    }
    /// A key half typed or a key press awaited goes; the dictionary closes
    /// when another section comes up, and waits when Settings closes.
    fn left(&self, state: &mut NovaState, closing: bool) {
        state.end_voice_capture();
        state.voice.discard_key();
        if !closing && state.voice.dict_open() {
            state.dict_action(DictAction::Close);
        }
    }
}

pub(super) fn act(state: &mut NovaState, a: VoiceAction) {
    match a {
        VoiceAction::EditKey => {
            state.voice.begin_key();
        }
        VoiceAction::SaveKey => state.run_shortcut(Shortcut::VoiceSave),
        VoiceAction::PasteKey => state.paste_voice_key(),
        VoiceAction::DeleteKey => {
            state.voice.discard_key();
            state.voice.key_job(nova_voice::KeyJob::Delete);
        }
        VoiceAction::CaptureTrigger => {
            state.voice.discard_key();
            state.interrupt_gesture();
            if state.voice_recording() {
                state.voice_cancel(true);
            }
            state.input.set_voice_capture(Some(KeyCapture::default()));
            tracing::info!("dictation key capture started");
        }
        VoiceAction::Hold(i) => {
            state.settings.set_voice_hold_step(i);
            state.settings.save();
            state.apply_voice_timing();
        }
        VoiceAction::Pause(i) => {
            state.settings.set_voice_pause_step(i);
            state.settings.save();
        }
        VoiceAction::Engine(i) => state.set_voice_engine(nova_voice::SttEngine::ALL[i.min(nova_voice::SttEngine::ALL.len() - 1)]),
        VoiceAction::Dict(d) => state.dict_action(d),
    }
}

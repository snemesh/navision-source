// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голос: what the voice engines offer and the fields of the
//! page, kept by `crate::voice::page`; its presses go to `speech_action`.

use super::Page;
use crate::state::NovaState;
use nova_settings::SectionModel;

pub(super) struct Speech;

impl Page for Speech {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        state.speech_texts().model(state.voice.page_fields()).into()
    }
    /// The keys are asked about once, and the chosen provider's voices.
    fn shown(&self, state: &mut NovaState) {
        state.speech_page_shown();
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.speech_page_left();
    }
}

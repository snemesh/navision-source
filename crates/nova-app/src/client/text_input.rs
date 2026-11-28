// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! text-input-v3 for the focused field: dictation (VoX) types into it,
//! and the compositor learns where the field is.

use super::Client;
use crate::{Event, TextPurpose};
use nova_anim::RectF;
use smithay_client_toolkit::reexports::{
    client::{Connection, Dispatch, Proxy, QueueHandle},
    protocols::wp::text_input::zv3::client::{
        zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        zwp_text_input_v3::{self, ContentHint, ContentPurpose, ZwpTextInputV3},
    },
};

/// text-input-v3 for the focused field: dictation (VoX) types into it.
pub(super) struct TextInput {
    pub(super) object: ZwpTextInputV3,
    /// The compositor has sent `enter`: our surface has keyboard focus.
    entered: bool,
    /// What the compositor was last told: enabled, with this cursor area,
    /// for this purpose.
    enabled: Option<(i32, i32, i32, i32)>,
    purpose: TextPurpose,
    commit: Option<String>,
    preedit: Option<String>,
}

impl TextInput {
    pub(super) fn new(object: ZwpTextInputV3) -> Self {
        Self { object, entered: false, enabled: None, purpose: TextPurpose::Normal, commit: None, preedit: None }
    }

    /// Enable text input while a field has focus, disable it otherwise.
    pub(super) fn sync(&mut self, field: Option<RectF>, purpose: TextPurpose) {
        let want = field.filter(|_| self.entered).map(|r| (r.x.round() as i32, r.y.round() as i32, r.w.round() as i32, r.h.round() as i32));
        if want == self.enabled && (want.is_none() || purpose == self.purpose) {
            return;
        }
        match want {
            Some((x, y, w, h)) => {
                if self.enabled.is_none() || purpose != self.purpose {
                    if self.enabled.is_none() {
                        self.object.enable();
                    }
                    let purpose = match purpose {
                        TextPurpose::Normal => ContentPurpose::Normal,
                        TextPurpose::Terminal => ContentPurpose::Terminal,
                    };
                    self.object.set_content_type(ContentHint::None, purpose);
                }
                self.purpose = purpose;
                self.object.set_cursor_rectangle(x, y, w, h);
            }
            None => self.object.disable(),
        }
        self.object.commit();
        self.enabled = want;
    }
}

impl Dispatch<ZwpTextInputV3, ()> for Client {
    fn event(c: &mut Self, _: &ZwpTextInputV3, event: zwp_text_input_v3::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(t) = c.text_input.as_mut() else { return };
        match event {
            zwp_text_input_v3::Event::Enter { .. } => t.entered = true,
            zwp_text_input_v3::Event::Leave { .. } => {
                t.entered = false;
                // Leaving disables text input on the compositor's side.
                t.enabled = None;
            }
            zwp_text_input_v3::Event::PreeditString { text, .. } => t.preedit = Some(text.unwrap_or_default()),
            zwp_text_input_v3::Event::CommitString { text } => t.commit = text,
            zwp_text_input_v3::Event::Done { .. } => {
                let (commit, preedit) = (t.commit.take(), t.preedit.take());
                if t.enabled.is_some() {
                    // Our answer to `done`: the input method may go on.
                    t.object.commit();
                }
                if let Some(text) = commit.filter(|s| !s.is_empty()) {
                    c.event(Event::Text(text));
                }
                c.event(Event::Preedit(preedit.unwrap_or_default()));
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for Client {
    fn event(_: &mut Self, _: &ZwpTextInputManagerV3, _: <ZwpTextInputManagerV3 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

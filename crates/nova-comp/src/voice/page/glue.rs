// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голос on `NovaState`: a press in the section, the speed
//! slider, the page shown or left, samples heard through the same speech
//! queue as any voice of NovaOS, and events of the page's jobs. Nothing
//! here waits for `nova-voxd`.

use crate::frame::clock::Redraw;
use super::{fields::Typed, view::fixed_voices, KeyState, Note, PageOut, Preview, Tab};
use crate::state::NovaState;
use nova_voice_shell::speech::Ask;
use nova_settings::{speech::TuneKey, FieldId, SpeechAction, Tone};
use nova_voice::{Event, Provider, VoiceInfo};
use std::path::PathBuf;

/// The client id of speech the compositor asks for itself (samples).
pub const SHELL: u64 = u64::MAX;

/// Where a recorded sample is kept: the user's runtime directory (memory, private).
pub fn sample_path() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    runtime.join("nova").join("voice-sample.wav")
}

impl NovaState {
    fn speech_shown(&self) -> bool {
        self.settings_shows(nova_shell_ui::SectionId::Speech)
    }

    /// The voices of the chosen provider, ordered as the grid shows them.
    fn speech_voices_shown(&self) -> Vec<VoiceInfo> {
        let s = &self.settings.speech();
        let p = s.provider;
        let caps = p.caps();
        let voice = s.voice(None);
        let list = if caps.live_voices { self.voice.speech.known_voices(&voice).map(<[VoiceInfo]>::to_vec).unwrap_or_default() } else { fixed_voices(caps) };
        let filter = if list.iter().any(|v| !v.gender.is_empty()) { self.voice.page.filter } else { 0 };
        super::view::order(&list, &s.language_of(p), filter, &s.model_of(p))
    }

    /// What Settings → Голос shows now (nothing costly while it is not shown).
    pub fn speech_texts(&self) -> super::view::Texts {
        let s = &self.settings.speech();
        let voice = s.voice(None);
        let shown = self.speech_shown();
        let speech = &self.voice.speech;
        let key = crate::voice::speech::list_key(&voice);
        super::view::Texts::of(&super::view::Sources {
            settings: s,
            page: &self.voice.page,
            voices: speech.known_voices(&voice).filter(|_| shown),
            asking: speech.asking(&voice),
            failure: speech.failure.as_ref().filter(|(k, _)| *k == key).map(|(_, why)| why.as_str()),
            sliding: self.shell.sliding() == Some(nova_shell_ui::SliderKey::SpeechSpeed),
            now: std::time::Instant::now(),
        })
    }

    /// Settings shows Голос now: the keys are asked about once, and the
    /// chosen provider's voices (or its own voices) are asked for.
    pub fn speech_page_shown(&mut self) {
        if !self.speech_shown() {
            return;
        }
        let v = &mut self.voice;
        v.page.open(&mut v.link);
        self.speech_phrase_follows();
        self.speech_voices_wanted();
        if self.voice.page.tab == Tab::Mine {
            let p = self.settings.speech().provider;
            let v = &mut self.voice;
            v.page.ask_clones(&mut v.link, p);
        }
    }

    /// Settings closed or went to another section: the fields let go, the
    /// manner is saved, a sample stops, a recording ends.
    pub fn speech_page_left(&mut self) {
        self.speech_blur();
        self.voice.page.fields.clear(FieldId::SpeechKey);
        self.speech_stop_preview();
        let v = &mut self.voice;
        if v.page.wizard.as_ref().is_some_and(|w| w.recording_job().is_some()) {
            v.page.stop_record(&mut v.link);
        }
    }

    /// The phrase follows the language until the user writes their own.
    fn speech_phrase_follows(&mut self) {
        if self.voice.page.phrase_custom {
            return;
        }
        let s = &self.settings.speech();
        let sample = nova_voice::provider::sample(&s.language_of(s.provider));
        self.voice.page.fields.set(FieldId::SpeechPhrase, sample);
    }

    /// The focused field lets go; the manner is kept in `settings.json`.
    /// The text of «Итог чата» is kept the same way.
    fn speech_blur(&mut self) {
        match self.voice.page.fields.blur() {
            Some(FieldId::SpeechManner) => {
                let text = self.voice.page.fields.text(FieldId::SpeechManner).to_string();
                let p = self.settings.speech().provider;
                self.settings.speech_mut().set_instructions(p, &text);
                self.settings.save();
            }
            Some(FieldId::SummaryPrompt) => self.summary_keep(),
            _ => {}
        }
    }

    fn speech_saved(&mut self) {
        let s = &self.settings.speech();
        tracing::info!(provider = s.provider.id(), voice = %s.choice(s.provider).voice, "voice settings changed");
        self.settings.save();
    }

    /// A press in Settings → Голос.
    pub fn speech_action(&mut self, action: SpeechAction) {
        if !matches!(action, SpeechAction::Caret(..)) {
            self.speech_blur();
        }
        let p = self.settings.speech().provider;
        let caps = p.caps();
        match action {
            SpeechAction::Provider(i) => {
                let Some(&next) = Provider::ALL.get(i) else { return };
                if self.settings.speech_mut().set_provider(next) {
                    self.speech_stop_preview();
                    let page = &mut self.voice.page;
                    page.fields.clear(FieldId::SpeechKey);
                    (page.page, page.filter) = (0, 0);
                    page.note = Note::default();
                    self.speech_saved();
                    self.speech_phrase_follows();
                    self.speech_load_manner();
                    self.speech_voices_wanted();
                    if self.voice.page.tab == Tab::Mine {
                        let v = &mut self.voice;
                        v.page.ask_clones(&mut v.link, next);
                    }
                }
            }
            SpeechAction::Tab(i) => {
                let Some(&tab) = Tab::of(caps).get(i) else { return };
                self.voice.page.tab = tab;
                match tab {
                    Tab::Mine => {
                        let v = &mut self.voice;
                        v.page.ask_clones(&mut v.link, p);
                    }
                    Tab::Voices => self.speech_voices_wanted(),
                    Tab::Tune => self.speech_load_manner(),
                    Tab::Key => {}
                }
            }
            SpeechAction::Voice(i) => {
                if let Some(v) = self.speech_voices_shown().get(i) {
                    self.settings.speech_mut().set_voice(p, &v.id);
                    self.speech_saved();
                }
            }
            SpeechAction::Play(i) => {
                if let Some(v) = self.speech_voices_shown().get(i) {
                    let id = v.id.clone();
                    self.speech_hear_voice(id);
                }
            }
            SpeechAction::Filter(i) => (self.voice.page.filter, self.voice.page.page) = (i, 0),
            SpeechAction::Page(i) => self.voice.page.page = i,
            SpeechAction::Refresh => {
                let voice = self.settings.speech().voice(None);
                self.voice.speech.forget_voices(&voice);
                self.speech_voices_wanted();
            }
            SpeechAction::Choice(TuneKey::Language, i) => {
                if let Some(l) = caps.languages.get(i) {
                    self.settings.speech_mut().set_language(p, l.code);
                    self.speech_saved();
                    self.speech_phrase_follows();
                }
            }
            SpeechAction::Choice(TuneKey::Model, i) => {
                if let Some(m) = caps.models.get(i) {
                    let voices = fixed_voices(caps);
                    let reads = |id: &str| voices.iter().find(|v| v.id == id).is_none_or(|v| v.reads_with(m.id));
                    self.settings.speech_mut().set_model(p, m.id, reads);
                    self.speech_saved();
                    self.speech_voices_wanted();
                }
            }
            SpeechAction::Duck(i) => {
                if let Some(&duck) = nova_voice::Duck::ALL.get(i) {
                    self.settings.speech_mut().duck = duck;
                    self.speech_saved();
                }
            }
            SpeechAction::Caret(id, at) => {
                if self.voice.page.fields.focus != Some(id) {
                    self.speech_blur();
                }
                self.voice.page.fields.press(id, at);
            }
            SpeechAction::KeyPaste => {
                self.voice.page.fields.press(FieldId::SpeechKey, usize::MAX);
                self.speech_paste();
            }
            SpeechAction::KeySave => {
                let v = &mut self.voice;
                v.page.store_key(&mut v.link, p);
            }
            SpeechAction::KeyCheck => {
                let voice = self.settings.speech().voice(None);
                let v = &mut self.voice;
                v.page.verify(&mut v.link, voice);
            }
            SpeechAction::KeyDelete => {
                let v = &mut self.voice;
                v.page.delete_key(&mut v.link, p);
            }
            SpeechAction::GoKey => {
                self.voice.page.tab = Tab::Key;
                self.voice.page.fields.press(FieldId::SpeechKey, usize::MAX);
            }
            SpeechAction::Preview => {
                if self.voice.page.preview.as_ref().is_some_and(|pr| pr.voice.is_none()) {
                    self.speech_stop_preview();
                } else {
                    let text = self.voice.page.fields.text(FieldId::SpeechPhrase).trim().to_string();
                    let text = if text.is_empty() { nova_voice::provider::sample(&self.settings.speech().language_of(p)).to_string() } else { text };
                    self.speech_hear(None, text);
                }
            }
            SpeechAction::CloneNew => {
                let v = &mut self.voice;
                v.page.close_wizard(&mut v.link);
                v.page.wizard = Some(Default::default());
            }
            SpeechAction::CloneRecord => {
                let max = caps.cloning.map_or(20_000, |c| c.max_ms);
                let path = sample_path().display().to_string();
                let v = &mut self.voice;
                v.page.record(&mut v.link, &path, u64::from(max), std::time::Instant::now());
            }
            SpeechAction::CloneStop => {
                let v = &mut self.voice;
                v.page.stop_record(&mut v.link);
            }
            SpeechAction::CloneHear => {
                let v = &mut self.voice;
                v.page.hear_take(&mut v.link);
            }
            SpeechAction::CloneFile => self.speech_pick_file(),
            SpeechAction::CloneConsent => {
                if let Some(w) = self.voice.page.wizard.as_mut() {
                    w.consent = !w.consent;
                }
            }
            SpeechAction::CloneUpload => {
                let v = &mut self.voice;
                v.page.upload(&mut v.link, p);
            }
            SpeechAction::CloneCancel => {
                let v = &mut self.voice;
                v.page.close_wizard(&mut v.link);
            }
            SpeechAction::CloneUse(i) => {
                if let Some(c) = self.voice.page.clones(p).list.get(i).filter(|c| c.status == nova_voice::CloneStatus::Ready) {
                    let id = c.id.clone();
                    self.settings.speech_mut().set_voice(p, &id);
                    self.speech_saved();
                }
            }
            SpeechAction::ClonePlay(i) => {
                if let Some(c) = self.voice.page.clones(p).list.get(i) {
                    let id = c.id.clone();
                    self.speech_hear_voice(id);
                }
            }
            SpeechAction::CloneDelete(i) => {
                if let Some(c) = self.voice.page.clones(p).list.get(i) {
                    let id = c.id.clone();
                    if self.settings.speech().choice(p).voice == id {
                        self.settings.speech_mut().set_voice(p, "");
                        self.speech_saved();
                    }
                    let v = &mut self.voice;
                    v.page.unclone(&mut v.link, p, id);
                }
            }
        }
        self.frame.redraw(Redraw::Voice);
    }

    /// «Манера речи» shows what is kept for the provider.
    fn speech_load_manner(&mut self) {
        if self.voice.page.fields.focus != Some(FieldId::SpeechManner) {
            let s = &self.settings.speech();
            let text = s.choice(s.provider).instructions;
            self.voice.page.fields.set(FieldId::SpeechManner, &text);
        }
    }

    /// The speed slider at `value` (0–1 along the provider's range), in steps of 5 %.
    pub fn speech_slide(&mut self, value: f32) {
        let p = self.settings.speech().provider;
        let Some((lo, hi)) = p.caps().speed else { return };
        let raw = f32::from(lo) + value.clamp(0.0, 1.0) * f32::from(hi - lo);
        let percent = ((raw / 5.0).round() * 5.0) as u16;
        if self.settings.speech().speed_of(p) != percent {
            self.settings.speech_mut().set_speed(p, percent);
            self.frame.redraw(Redraw::Voice);
        }
    }

    /// A voice of the chosen provider heard with the sample of its language; again: stopped.
    fn speech_hear_voice(&mut self, id: String) {
        if self.voice.page.preview.as_ref().is_some_and(|pr| pr.voice.as_deref() == Some(id.as_str())) {
            self.speech_stop_preview();
            return;
        }
        let s = &self.settings.speech();
        let text = nova_voice::provider::sample(&s.language_of(s.provider)).to_string();
        self.speech_hear(Some(id), text);
    }

    /// `text` read with the chosen provider (and voice `id`, else its own), as any speech is.
    fn speech_hear(&mut self, id: Option<String>, text: String) {
        self.speech_stop_preview();
        let p = self.settings.speech().provider;
        if *self.voice.page.key(p) == KeyState::Missing {
            // Nothing to ask the service: say at once what is missing.
            self.voice.page.note = Note::new(format!("Чтобы послушать, нужен ключ {}: вкладка «Ключ»", p.caps().name), Tone::Bad);
            return;
        }
        let mut voice = self.settings.speech().voice(None);
        if let Some(id) = &id {
            voice.voice = id.clone();
        }
        let provider = voice.provider;
        let v = &mut self.voice;
        match v.speech.speak(&mut v.link, SHELL, Ask { text, ..Ask::default() }, voice, true) {
            Ok(sid) => {
                v.page.preview = Some(Preview { id: sid, provider, voice: id, sounding: false });
                v.page.note = Note::new("Готовлю образец…", Tone::Muted);
            }
            Err(why) => v.page.note = Note::new(why, Tone::Bad),
        }
    }

    fn speech_stop_preview(&mut self) {
        let v = &mut self.voice;
        if let Some(p) = v.page.preview.take() {
            let _ = v.speech.stop(&mut v.link, Some(p.id));
            v.page.note = Note::default();
        }
    }

    /// An event of speech `id`, if it is the sample: what the bar says.
    pub(crate) fn speech_preview_event(&mut self, id: u64, event: &Event) {
        let page = &mut self.voice.page;
        let Some(pr) = page.preview.as_mut().filter(|p| p.id == id) else { return };
        let provider = pr.provider;
        let who = pr.voice.clone();
        match event {
            Event::Speaking => {
                pr.sounding = true;
                page.note = Note::new(if who.is_some() { "Звучит голос…" } else { "Звучит фраза…" }, Tone::Muted);
                if matches!(page.key(provider), KeyState::Saved | KeyState::Unknown | KeyState::Checking) {
                    page.set_key(provider, KeyState::Works);
                }
            }
            Event::Spoken | Event::Cut => {
                page.preview = None;
                page.note = Note::default();
            }
            Event::Failed(why) => {
                page.preview = None;
                if why.starts_with("Добавьте ключ") {
                    page.set_key(provider, KeyState::Missing);
                } else if why.contains("не принял ключ") || why.contains("доступа к речи") {
                    page.set_key(provider, KeyState::Bad(why.clone()));
                }
                page.note = Note::new(why.clone(), Tone::Bad);
            }
            _ => return,
        }
        self.frame.redraw(Redraw::Voice);
    }

    /// An event of one of the page's jobs; false: not the page's.
    pub(crate) fn speech_page_event(&mut self, id: u64, event: Event) -> bool {
        let Some(out) = self.voice.page.event(id, event) else { return false };
        for o in out {
            match o {
                PageOut::SonioxKey(there) => self.voice.configured = there,
                PageOut::Wanted => self.speech_voices_wanted(),
                PageOut::Verify(p) => {
                    let voice = self.settings.speech().voice_of(p, None);
                    let v = &mut self.voice;
                    v.page.verify(&mut v.link, voice);
                }
                PageOut::Voices(p) => {
                    let voice = self.settings.speech().voice_of(p, None);
                    self.voice.speech.forget_voices(&voice);
                    self.speech_voices_wanted();
                }
                PageOut::Choose(p, voice) => {
                    self.settings.speech_mut().set_voice(p, &voice);
                    self.speech_saved();
                }
            }
        }
        self.frame.redraw(Redraw::Voice);
        true
    }

    /// A key typed into a field of the page: what is left to do after it.
    pub(crate) fn speech_typed(&mut self, typed: Typed) {
        let p = self.settings.speech().provider;
        match typed {
            Typed::Edited(FieldId::SpeechPhrase) => self.voice.page.phrase_custom = true,
            Typed::Edited(FieldId::SpeechManner) => {
                let text = self.voice.page.fields.text(FieldId::SpeechManner).to_string();
                self.settings.speech_mut().set_instructions(p, &text);
            }
            Typed::Enter(FieldId::SpeechKey) => self.speech_action(SpeechAction::KeySave),
            Typed::Enter(FieldId::SpeechPhrase) => self.speech_action(SpeechAction::Preview),
            Typed::Enter(FieldId::CloneName) => self.speech_action(SpeechAction::CloneUpload),
            Typed::Enter(id @ (FieldId::DictWord | FieldId::DictHeard)) => self.dict_enter(id),
            Typed::Enter(id @ (FieldId::AcpName | FieldId::AcpCommand | FieldId::SubName)) => self.agents_enter(id),
            Typed::Enter(id @ (FieldId::BtName | FieldId::BtAddress)) => crate::settings_page::bluetooth::enter(self, id),
            Typed::Enter(FieldId::SpeechManner) | Typed::Left(FieldId::SpeechManner) => {
                self.voice.page.fields.focus = Some(FieldId::SpeechManner);
                self.speech_blur();
            }
            Typed::Edited(FieldId::SummaryPrompt) => self.summary_edited(),
            Typed::Enter(FieldId::SummaryPrompt) | Typed::Left(FieldId::SummaryPrompt) => {
                self.voice.page.fields.focus = None;
                self.summary_keep();
            }
            Typed::Copy(text) => {
                if let Some(id) = read_after_copy(self.voice.page.fields.focus) {
                    self.speech_typed(Typed::Edited(id));
                }
                let clip = crate::handlers::Clip::Text(text);
                smithay::wayland::selection::data_device::set_data_device_selection(&self.dh, &self.seat, clip.mime_types(), std::sync::Arc::new(clip));
            }
            Typed::Paste => self.speech_paste(),
            _ => {}
        }
        self.frame.redraw(Redraw::Voice);
    }

    /// The clipboard's text into the focused field, read on a thread.
    fn speech_paste(&mut self) {
        self.read_clipboard(|state, text| {
            if let Some(id) = state.voice.page.fields.paste(&text) {
                state.speech_typed(Typed::Edited(id));
            }
        });
    }
}

/// A copy (or a cut) in the field `focus`: the field to read again, the
/// manner of speech or the summary's prompt, whose text is kept as typed and
/// a cut may have changed. Only the focused one: the manner field is filled
/// on the «Настройка» tab, elsewhere it is empty and would wipe the manner.
fn read_after_copy(focus: Option<FieldId>) -> Option<FieldId> {
    focus.filter(|id| matches!(id, FieldId::SpeechManner | FieldId::SummaryPrompt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fields::Fields;
    use nova_edit::{Key, Mods};

    const CMD: Mods = Mods { cmd: true, alt: false, shift: false };

    /// `text` typed into `id`, all of it selected, then ⌘`key`.
    fn select_all_and(fields: &mut Fields, id: FieldId, text: &str, key: char) -> Typed {
        fields.focus = Some(id);
        for c in text.chars() {
            fields.key(Key::Char(c), Mods::default(), Some(c));
        }
        fields.key(Key::Char('a'), CMD, Some('a'));
        fields.key(Key::Char(key), CMD, Some(key))
    }

    #[test]
    fn copying_in_another_field_leaves_the_speech_manner_alone() {
        // The manner field is filled on the «Настройка» tab only: in
        // «Словарь» it is empty, and reading it again wiped the provider's manner.
        for (id, key) in [(FieldId::DictWord, 'c'), (FieldId::DictWord, 'x'), (FieldId::AcpCommand, 'c'), (FieldId::SubName, 'x')] {
            let mut fields = Fields::default();
            let typed = select_all_and(&mut fields, id, "Novision", key);
            assert_eq!(typed, Typed::Copy("Novision".into()));
            let read = read_after_copy(fields.focus);
            assert_eq!(read, None, "⌘{key} in {id:?} reads the empty manner field into settings");
        }
    }

    #[test]
    fn a_cut_in_a_kept_field_is_kept() {
        for id in [FieldId::SpeechManner, FieldId::SummaryPrompt] {
            let mut fields = Fields::default();
            select_all_and(&mut fields, id, "Говори медленно", 'x');
            assert_eq!(fields.text(id), "");
            assert_eq!(read_after_copy(fields.focus), Some(id), "a cut in {id:?}");
        }
    }
}

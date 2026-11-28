// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голос: how NovaOS speaks. Providers as cards, the chosen
//! one's panel in the tabs it offers (its voices, voices made from a
//! recording, how it sounds, its key) and a phrase to listen to. The
//! compositor words all of it from the provider's descriptor; this is what
//! it hands the window.

use crate::{Field, FieldId, Tone};
use serde::{Deserialize, Serialize};

/// What Голос shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SpeechModel {
    pub providers: Vec<ProviderCard>,
    /// The chosen provider, by index into `providers`.
    pub provider: usize,
    /// Its tabs by name, and the open one.
    pub tabs: Vec<String>,
    pub tab: usize,
    pub panel: SpeechPanel,
    /// The phrase «Прослушать» reads, and whether it plays.
    pub phrase: Field,
    pub playing: bool,
    /// What the last action did.
    pub note: String,
    pub note_tone: Tone,
}

impl SpeechModel {
    /// Its key as stars ([`Field::redact`]).
    pub(crate) fn redact(&mut self) {
        if let SpeechPanel::Key(k) = &mut self.panel {
            k.field.redact();
        }
    }
}

/// A provider's card.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProviderCard {
    pub name: String,
    pub tagline: String,
    /// The letter on its mark, and the mark's gradient (`0xRRGGBB`).
    pub glyph: String,
    pub colors: [u32; 2],
    /// How its key is doing («Ключ сохранён · работает», «Нужен ключ»).
    pub status: String,
    pub tone: Tone,
}

/// The chosen provider's panel: the tab that is open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SpeechPanel {
    Voices(VoicesPanel),
    Mine(MinePanel),
    Tune(TunePanel),
    Key(KeyPanel),
}

impl Default for SpeechPanel {
    fn default() -> Self {
        SpeechPanel::Voices(VoicesPanel::default())
    }
}

/// A voice to pick.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VoiceTile {
    pub name: String,
    pub line: String,
    pub chosen: bool,
    pub playing: bool,
}

/// The voices tab.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VoicesPanel {
    /// All of them, in order (the page shows its share).
    pub tiles: Vec<VoiceTile>,
    /// Filters over the list (empty: none), and the one on.
    pub filters: Vec<String>,
    pub filter: usize,
    /// The page asked for.
    pub page: usize,
    /// How many and in what order («24 голоса · родные первыми»).
    pub summary: String,
    /// Why there are none, and a button to fix it («Добавить ключ»).
    pub empty: String,
    pub fix: String,
    /// The list is coming; it can be asked for again.
    pub busy: bool,
    pub refresh: bool,
}

/// Which choice a row of «Звучание» makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TuneKey {
    Language,
    Model,
}

/// A row of «Звучание».
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TuneRow {
    Choice { key: TuneKey, title: String, sub: String, items: Vec<String>, chosen: usize },
    /// `value` 0–1 along the provider's range; `shown` as the user reads it.
    Speed { title: String, sub: String, value: f32, shown: String, sliding: bool },
    Manner { title: String, sub: String, field: Field },
}

/// «Звучание».
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TunePanel {
    pub rows: Vec<TuneRow>,
    pub agents: bool,
    /// How much the rest of the sound is lowered: index into its steps.
    pub duck: usize,
    pub hint: String,
}

/// The key tab.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeyPanel {
    /// «Ключ API OpenAI».
    pub title: String,
    pub field: Field,
    /// A key is in the keyring.
    pub stored: bool,
    /// A keyring job or a check runs: the buttons wait.
    pub busy: bool,
    pub status: String,
    pub tone: Tone,
    /// One line about the key, and where to get one.
    pub note: String,
    pub site: String,
}

/// A voice made from a recording, in the list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CloneRow {
    pub name: String,
    /// Its state in words.
    pub line: String,
    pub tone: Tone,
    pub chosen: bool,
    pub playing: bool,
    /// It reads: it can be heard and chosen.
    pub ready: bool,
}

/// Where the making of a new voice is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CloneStep {
    /// Record or pick a file.
    Source { max_s: u32 },
    /// Reading `script` aloud: seconds so far of `max`, the last levels.
    Recording { script: String, elapsed: f32, max: f32, levels: Vec<f32> },
    /// A take to hear, name and agree to.
    Take { what: String, playing: bool, name: Field, consent: bool, ready: bool, warn: String },
    /// Sent off and followed; `done` when it ended (ready or failed).
    Working { title: String, line: String, tone: Tone, done: bool },
}

/// The new voice's steps, and what went wrong.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wizard {
    pub step: CloneStep,
    pub error: String,
}

/// «Мои голоса».
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MinePanel {
    pub list: Vec<CloneRow>,
    pub busy: bool,
    pub error: String,
    pub wizard: Option<Wizard>,
}

/// What a press in the section does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechAction {
    /// A provider, by index into [`SpeechModel::providers`].
    Provider(usize),
    Tab(usize),
    /// A voice, by index into [`VoicesPanel::tiles`]: chosen, or heard.
    Voice(usize),
    Play(usize),
    /// A filter of the voices, a page of them, a fresh list.
    Filter(usize),
    Page(usize),
    Refresh,
    /// A choice of [`TunePanel`].
    Choice(TuneKey, usize),
    /// How much the rest of the sound is lowered, by index into its steps.
    Duck(usize),
    /// A press in a field: the caret at this byte.
    Caret(FieldId, usize),
    KeyPaste,
    KeySave,
    KeyCheck,
    KeyDelete,
    /// To the tab of the key (from a panel that needs it).
    GoKey,
    /// «Прослушать» or its stop.
    Preview,
    /// «Мои голоса»: a new voice, its sample recorded or picked, heard,
    /// named, agreed to and sent; or given up.
    CloneNew,
    CloneRecord,
    CloneStop,
    CloneHear,
    CloneFile,
    CloneConsent,
    CloneUpload,
    CloneCancel,
    /// A voice made from a recording, by index into [`MinePanel::list`]:
    /// chosen, heard, deleted.
    CloneUse(usize),
    ClonePlay(usize),
    CloneDelete(usize),
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Settings → Голос shows, from the settings, the page and the lists
//! of voices: [`Texts`] words it (built once per frame while the section
//! is open) and [`Texts::model`] is the section as the window draws it. Everything a provider offers is read
//! from its descriptor: rows, tabs and lists appear because it says so.

use super::{clone::Step, clone::Source, KeyState, Page, Tab};
use crate::settings::SpeechSettings;
use nova_settings::speech::{CloneRow, CloneStep, KeyPanel, MinePanel, ProviderCard, SpeechPanel, TuneKey, TunePanel, TuneRow, VoiceTile, VoicesPanel, Wizard as WizardSteps};
use nova_settings::{Field, FieldId, SpeechModel, Tone};
use nova_voice::{provider, CloneStatus, Provider, VoiceInfo};
use std::time::Instant;

/// «1 голос», «3 голоса», «200 голосов».
const VOICES: [&str; 3] = ["голос", "голоса", "голосов"];

/// The voices of the chosen provider as the grid shows them: native ones
/// for the language first, then the others; only those of the filter.
pub fn order(voices: &[VoiceInfo], language: &str, filter: usize, model: &str) -> Vec<VoiceInfo> {
    let base = language.split('-').next().unwrap_or("");
    let gender = match filter {
        1 => Some("female"),
        2 => Some("male"),
        _ => None,
    };
    let keep = |v: &&VoiceInfo| gender.is_none_or(|g| v.gender == g) && v.reads_with(model);
    let native = |v: &VoiceInfo| v.languages.iter().any(|l| l == base);
    let mut out: Vec<VoiceInfo> = voices.iter().filter(keep).filter(|v| native(v)).cloned().collect();
    out.extend(voices.iter().filter(keep).filter(|v| !native(v)).cloned());
    out
}

/// A voice's line: gender and the language it sounds native in, or its note.
fn line(v: &VoiceInfo) -> String {
    let gender = match v.gender.as_str() {
        "female" => "Женский",
        "male" => "Мужской",
        _ => "",
    };
    let language = v.languages.first().map_or("", |l| provider::language_name(l));
    let parts: Vec<&str> = [gender, language].into_iter().filter(|p| !p.is_empty()).collect();
    if parts.is_empty() { v.description.clone() } else { parts.join(" · ") }
}

/// The time as «0:07».
fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A row of «Звучание», its words.
enum Tune {
    Choice { key: TuneKey, title: &'static str, sub: String, items: Vec<&'static str>, chosen: usize },
    Speed { value: f32, shown: String, sub: String },
    Manner,
}

/// The new voice's steps, their words.
enum Wizard {
    Source { max_s: u32 },
    Recording { elapsed: f32, max: f32, levels: Vec<f32> },
    Take { what: String, playing: bool, consent: bool, ready: bool, warn: String },
    Working { title: String, line: String, tone: Tone, done: bool },
}

/// The words of the section.
pub struct Texts {
    provider: Provider,
    cards: Vec<(String, Tone)>,
    tabs: Vec<&'static str>,
    tab: Tab,
    tiles: Vec<(String, String, bool, bool)>,
    filters: Vec<&'static str>,
    filter: usize,
    page: usize,
    summary: String,
    empty: String,
    fix: &'static str,
    busy: bool,
    tune: Vec<Tune>,
    agents: bool,
    duck: usize,
    sliding: bool,
    key_title: String,
    key_status: String,
    key_tone: Tone,
    key_stored: bool,
    key_busy: bool,
    clones: Vec<(String, String, Tone, bool, bool, bool)>,
    clones_busy: bool,
    clones_error: String,
    wizard: Option<(Wizard, String)>,
    playing: bool,
    note: String,
    note_tone: Tone,
}

/// What the section is built from.
pub struct Sources<'a> {
    pub settings: &'a SpeechSettings,
    pub page: &'a Page,
    /// The chosen provider's voices: the list, whether it is coming, why it did not.
    pub voices: Option<&'a [VoiceInfo]>,
    pub asking: bool,
    pub failure: Option<&'a str>,
    pub sliding: bool,
    pub now: Instant,
}

impl Texts {
    pub fn of(s: &Sources) -> Self {
        let (settings, page) = (s.settings, s.page);
        let provider = settings.provider;
        let caps = provider.caps();
        let tabs = Tab::of(caps);
        let tab = if tabs.contains(&page.tab) { page.tab } else { Tab::Voices };
        let cards = Provider::ALL.iter().map(|p| {
            let (text, tone) = page.key(*p).card();
            (text.to_string(), tone)
        }).collect();
        let choice = settings.choice(provider);
        let language = settings.language_of(provider);
        let model = settings.model_of(provider);
        let mut t = Texts {
            provider,
            cards,
            tabs: tabs.iter().map(|t| t.label()).collect(),
            tab,
            tiles: Vec::new(),
            filters: Vec::new(),
            filter: page.filter,
            page: page.page,
            summary: String::new(),
            empty: String::new(),
            fix: "",
            busy: false,
            tune: Vec::new(),
            agents: settings.agents,
            duck: nova_voice::Duck::ALL.iter().position(|d| *d == settings.duck).unwrap_or_default(),
            sliding: s.sliding,
            key_title: format!("Ключ API {}", caps.name),
            key_status: String::new(),
            key_tone: Tone::Muted,
            key_stored: page.key(provider).stored(),
            key_busy: page.key_busy(provider),
            clones: Vec::new(),
            clones_busy: false,
            clones_error: String::new(),
            wizard: None,
            playing: page.preview.as_ref().is_some_and(|p| p.voice.is_none()),
            note: page.note.text.clone(),
            note_tone: page.note.tone,
        };
        match tab {
            Tab::Voices => t.voices(s, &choice.voice, &language, &model),
            Tab::Tune => t.tune(settings, &language, &model),
            Tab::Key => t.key(page.key(provider)),
            Tab::Mine => t.mine(s, &choice.voice),
        }
        t
    }

    fn voices(&mut self, s: &Sources, chosen: &str, language: &str, model: &str) {
        let caps = self.provider.caps();
        let fixed;
        let list: &[VoiceInfo] = if caps.live_voices {
            match s.voices {
                Some(list) => list,
                None => {
                    self.busy = s.asking;
                    let key = s.page.key(self.provider);
                    if !key.stored() && *key != KeyState::Unknown {
                        self.empty = format!("Нужен ключ {}, чтобы показать его голоса", caps.name);
                        self.fix = "Добавить ключ";
                    } else if let Some(why) = s.failure {
                        self.empty = why.to_string();
                        self.fix = if why.contains("ключ") { "Открыть ключ" } else { "" };
                    } else {
                        self.busy = true;
                    }
                    &[]
                }
            }
        } else {
            fixed = fixed_voices(caps);
            &fixed
        };
        if list.iter().any(|v| !v.gender.is_empty()) {
            self.filters = vec!["Все", "Женские", "Мужские"];
        } else {
            self.filter = 0;
        }
        let ordered = order(list, language, self.filter, model);
        let playing = s.page.preview.as_ref().and_then(|p| p.voice.clone());
        let own = caps.default_voice(language);
        self.tiles = ordered
            .iter()
            .map(|v| {
                let is_chosen = if chosen.is_empty() { v.id == own } else { v.id == chosen };
                (v.shown().to_string(), line(v), is_chosen, playing.as_deref() == Some(v.id.as_str()))
            })
            .collect();
        let base = language.split('-').next().unwrap_or("");
        let native = list.iter().any(|v| v.languages.iter().any(|l| l == base));
        self.summary = match (caps.languages.is_empty(), native) {
            (false, true) => format!("{} · родные для языка — первыми", nova_words::count(ordered.len(), VOICES)),
            _ => nova_words::count(ordered.len(), VOICES),
        };
        if !caps.live_voices && !s.page.key(self.provider).stored() {
            self.summary = format!("{} · чтобы послушать, нужен ключ", nova_words::count(ordered.len(), VOICES));
        }
    }

    fn tune(&mut self, settings: &SpeechSettings, language: &str, model: &str) {
        let caps = self.provider.caps();
        if !caps.languages.is_empty() {
            let chosen = caps.languages.iter().position(|l| l.code == language).unwrap_or(0);
            self.tune.push(Tune::Choice { key: TuneKey::Language, title: "Язык", sub: "На каком языке читает голос".into(), items: caps.languages.iter().map(|l| l.short).collect(), chosen });
        }
        if caps.models.len() > 1 {
            let chosen = caps.models.iter().position(|m| m.id == model).unwrap_or(0);
            self.tune.push(Tune::Choice { key: TuneKey::Model, title: "Модель", sub: caps.models[chosen].note.into(), items: caps.models.iter().map(|m| m.label).collect(), chosen });
        }
        if let Some((lo, hi)) = caps.speed {
            let speed = settings.speed_of(self.provider);
            let value = f32::from(speed - lo) / f32::from((hi - lo).max(1));
            let how = match speed {
                100 => "обычная",
                s if s < 100 => "медленнее",
                _ => "быстрее",
            };
            self.tune.push(Tune::Speed { value, shown: format!("{speed} %"), sub: format!("{speed} % — {how}") });
        }
        if caps.takes_instructions(model) {
            self.tune.push(Tune::Manner);
        }
    }

    fn key(&mut self, state: &KeyState) {
        let name = self.provider.caps().name;
        (self.key_status, self.key_tone) = match state {
            KeyState::Unknown => ("Смотрю, есть ли ключ…".into(), Tone::Muted),
            KeyState::Missing => (format!("Ключа нет: без него {name} не говорит"), Tone::Warn),
            KeyState::Saved => ("Ключ сохранён — «Проверить» прочитает одно слово".into(), Tone::Good),
            KeyState::Checking => ("Проверяю…".into(), Tone::Muted),
            KeyState::Works => ("Ключ работает".into(), Tone::Good),
            KeyState::Bad(why) => (why.clone(), Tone::Bad),
        };
    }

    fn mine(&mut self, s: &Sources, chosen: &str) {
        let caps = self.provider.caps();
        let clones = s.page.clones(self.provider);
        let playing = s.page.preview.as_ref().and_then(|p| p.voice.clone());
        self.clones_busy = clones.asking && !clones.loaded;
        self.clones_error = clones.error.clone();
        self.clones = clones
            .list
            .iter()
            .map(|v| {
                let (line, tone) = match v.status {
                    CloneStatus::Processing => ("Обрабатывается…".to_string(), Tone::Warn),
                    CloneStatus::Ready if v.id == chosen => ("Готов · NovaOS читает им".to_string(), Tone::Good),
                    CloneStatus::Ready => ("Готов".to_string(), Tone::Good),
                    CloneStatus::Failed => (if v.error.is_empty() { "Не получилось".to_string() } else { v.error.clone() }, Tone::Bad),
                };
                (v.name.clone(), line, tone, v.id == chosen, playing.as_deref() == Some(v.id.as_str()), v.status == CloneStatus::Ready)
            })
            .collect();
        let (Some(w), Some(cloning)) = (s.page.wizard.as_ref(), caps.cloning) else { return };
        let name = s.page.fields.text(FieldId::CloneName).trim().to_string();
        let step = match &w.step {
            Step::Source => Wizard::Source { max_s: cloning.max_ms / 1000 },
            Step::Recording { since, levels, .. } => {
                let max = cloning.max_ms as f32 / 1000.0;
                // Wall time: how long the user has spoken, not motion.
                let spoken = s.now.saturating_duration_since(*since);
                Wizard::Recording { elapsed: spoken.as_secs_f32().min(max), max, levels: levels.clone() }
            }
            Step::Take { source, playing, .. } => {
                let (what, warn) = match source {
                    Source::Recorded { ms } => {
                        let warn = if *ms < u64::from(cloning.min_ms) { format!("Запись короче {} с — лучше записать заново", cloning.min_ms / 1000) } else { String::new() };
                        (format!("Запись · {}", clock(*ms as f32 / 1000.0)), warn)
                    }
                    Source::File { name } => (format!("Файл · {name}"), String::new()),
                };
                Wizard::Take { what, playing: playing.is_some(), consent: w.consent, ready: w.ready(&name, cloning.min_ms), warn }
            }
            Step::Working { voice: None, .. } => Wizard::Working { title: "Отправляю запись…".into(), line: format!("{} делает голос «{name}»", caps.name), tone: Tone::Muted, done: false },
            Step::Working { voice: Some(_), .. } => Wizard::Working { title: format!("{} обрабатывает голос…", caps.name), line: "Обычно это несколько секунд".into(), tone: Tone::Warn, done: false },
            Step::Done { voice } => match voice.status {
                CloneStatus::Ready => Wizard::Working { title: format!("Голос «{}» готов", voice.name), line: "NovaOS теперь читает им".into(), tone: Tone::Good, done: true },
                CloneStatus::Failed => Wizard::Working { title: "Не получилось сделать голос".into(), line: if voice.error.is_empty() { "Попробуйте другую запись".into() } else { voice.error.clone() }, tone: Tone::Bad, done: true },
                CloneStatus::Processing => Wizard::Working { title: "Голос ещё обрабатывается".into(), line: "Он появится в списке, когда будет готов".into(), tone: Tone::Warn, done: true },
            },
        };
        self.wizard = Some((step, w.error.clone()));
    }

    /// The section as the window draws it; `fields` are the page's.
    pub fn model(self, fields: &super::fields::Fields) -> SpeechModel {
        let caps = self.provider.caps();
        let providers = Provider::ALL
            .iter()
            .zip(self.cards)
            .map(|(p, (status, tone))| {
                let c = p.caps();
                ProviderCard { name: c.name.into(), tagline: c.tagline.into(), glyph: c.glyph.into(), colors: c.colors, status, tone }
            })
            .collect();
        let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        let panel = match self.tab {
            Tab::Voices => SpeechPanel::Voices(VoicesPanel {
                tiles: self.tiles.into_iter().map(|(name, line, chosen, playing)| VoiceTile { name, line, chosen, playing }).collect(),
                filters: strings(&self.filters),
                filter: self.filter,
                page: self.page,
                summary: self.summary,
                empty: self.empty,
                fix: self.fix.into(),
                busy: self.busy,
                refresh: caps.live_voices,
            }),
            Tab::Tune => SpeechPanel::Tune(TunePanel {
                rows: self
                    .tune
                    .into_iter()
                    .map(|r| match r {
                        Tune::Choice { key, title, sub, items, chosen } => TuneRow::Choice { key, title: title.into(), sub, items: strings(&items), chosen },
                        Tune::Speed { value, shown, sub } => TuneRow::Speed { title: "Скорость".into(), sub, value, shown, sliding: self.sliding },
                        Tune::Manner => TuneRow::Manner {
                            title: "Манера речи".into(),
                            sub: "Тон, темп и настроение — своими словами".into(),
                            field: Field { placeholder: "Например: говори спокойно и тепло, с лёгкой улыбкой".into(), ..fields.view(FieldId::SpeechManner) },
                        },
                    })
                    .collect(),
                agents: self.agents,
                duck: self.duck,
                hint: caps.hint.into(),
            }),
            Tab::Key => SpeechPanel::Key(KeyPanel {
                title: self.key_title,
                field: fields.view(FieldId::SpeechKey),
                stored: self.key_stored,
                busy: self.key_busy,
                status: self.key_status,
                tone: self.key_tone,
                note: caps.key.note.into(),
                site: caps.key.site.into(),
            }),
            Tab::Mine => SpeechPanel::Mine(MinePanel {
                list: self.clones.into_iter().map(|(name, line, tone, chosen, playing, ready)| CloneRow { name, line, tone, chosen, playing, ready }).collect(),
                busy: self.clones_busy,
                error: self.clones_error,
                wizard: self.wizard.map(|(w, error)| WizardSteps {
                    step: match w {
                        Wizard::Source { max_s } => CloneStep::Source { max_s },
                        Wizard::Recording { elapsed, max, levels } => CloneStep::Recording { script: caps.cloning.map_or("", |c| c.script).into(), elapsed, max, levels },
                        Wizard::Take { what, playing, consent, ready, warn } => CloneStep::Take { what, playing, name: fields.view(FieldId::CloneName), consent, ready, warn },
                        Wizard::Working { title, line, tone, done } => CloneStep::Working { title, line, tone, done },
                    },
                    error,
                }),
            }),
        };
        SpeechModel {
            providers,
            provider: self.provider.index(),
            tab: self.tabs.iter().position(|l| *l == self.tab.label()).unwrap_or(0),
            tabs: strings(&self.tabs),
            panel,
            phrase: Field { placeholder: "Фраза для «Прослушать»".into(), ..fields.view(FieldId::SpeechPhrase) },
            playing: self.playing,
            note: self.note,
            note_tone: self.note_tone,
        }
    }
}

/// The voices of a provider without a list to ask for.
pub fn fixed_voices(caps: &nova_voice::Caps) -> Vec<VoiceInfo> {
    caps.voices
        .iter()
        .map(|v| VoiceInfo { id: v.id.into(), name: v.name.into(), gender: v.gender.into(), description: v.note.into(), languages: Vec::new(), models: v.models.iter().map(|m| m.to_string()).collect() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(id: &str, gender: &str, language: &str) -> VoiceInfo {
        VoiceInfo { id: id.into(), gender: gender.into(), languages: if language.is_empty() { Vec::new() } else { vec![language.into()] }, ..Default::default() }
    }

    #[test]
    fn native_voices_come_first_and_filters_keep_their_gender() {
        let all = [v("Adrian", "male", "en"), v("Nina", "female", "ru"), v("Grace", "female", "en"), v("Andrei", "male", "ru")];
        let ids = |l: Vec<VoiceInfo>| l.into_iter().map(|v| v.id).collect::<Vec<_>>();
        assert_eq!(ids(order(&all, "ru", 0, "")), ["Nina", "Andrei", "Adrian", "Grace"]);
        assert_eq!(ids(order(&all, "ru", 1, "")), ["Nina", "Grace"]);
        assert_eq!(ids(order(&all, "es-ES", 2, "")), ["Adrian", "Andrei"]);
        assert_eq!(line(&all[1]), "Женский · русский");
        assert_eq!(line(&VoiceInfo { id: "marin".into(), description: "Рекомендуется".into(), ..Default::default() }), "Рекомендуется");
        assert_eq!(clock(74.6), "1:14");
    }

    #[test]
    fn the_page_is_drawn_from_what_the_provider_offers() {
        let mut settings = SpeechSettings::default();
        let mut page = Page::default();
        let src = |settings: &SpeechSettings, page: &Page| Texts::of(&Sources { settings, page, voices: None, asking: false, failure: None, sliding: false, now: Instant::now() });
        // OpenAI: its fixed voices without asking, no «Мои голоса», the manner for its model.
        settings.set_provider(Provider::OpenAi);
        page.set_key(Provider::OpenAi, KeyState::Missing);
        let t = src(&settings, &page);
        assert_eq!(t.tabs, ["Голоса", "Звучание", "Ключ"]);
        assert_eq!(t.tiles.len(), 13);
        assert!(t.tiles.iter().any(|(name, _, chosen, _)| name == "Marin" && *chosen), "its own voice is the chosen one");
        assert!(t.summary.contains("нужен ключ"));
        page.tab = Tab::Tune;
        let t = src(&settings, &page);
        assert!(matches!(t.tune.as_slice(), [Tune::Choice { key: TuneKey::Model, .. }, Tune::Speed { .. }, Tune::Manner]), "no language row for OpenAI");
        settings.set_model(Provider::OpenAi, "tts-1", |_| true);
        assert!(!src(&settings, &page).tune.iter().any(|r| matches!(r, Tune::Manner)), "tts-1 takes no manner");
        // Soniox: «Мои голоса», a language and the speed, no model row; the wizard's steps.
        settings.set_provider(Provider::Soniox);
        page.tab = Tab::Mine;
        page.wizard = Some(Default::default());
        let t = src(&settings, &page);
        assert_eq!(t.tabs, ["Голоса", "Мои голоса", "Звучание", "Ключ"]);
        assert!(matches!(t.wizard, Some((Wizard::Source { max_s: 20 }, _))));
        page.tab = Tab::Tune;
        assert!(matches!(src(&settings, &page).tune.as_slice(), [Tune::Choice { key: TuneKey::Language, .. }, Tune::Speed { .. }]));
        // xAI without a key: why there are no voices, and the way to the key.
        settings.set_provider(Provider::Xai);
        page.tab = Tab::Mine;
        page.set_key(Provider::Xai, KeyState::Missing);
        let t = src(&settings, &page);
        assert_eq!((t.tab, t.empty.as_str(), t.fix), (Tab::Voices, "Нужен ключ Grok, чтобы показать его голоса", "Добавить ключ"), "a tab it does not have falls back to its voices");
        let fields = crate::page::fields::Fields::default();
        let model = t.model(&fields);
        assert_eq!((model.provider, model.providers.len(), model.tab), (2, 3, 0));
    }
}

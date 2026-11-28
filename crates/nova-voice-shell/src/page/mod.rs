// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голос as the compositor keeps it, free of Wayland: the tab
//! that is open, how each provider's key is doing, the fields, the sample
//! playing, the cloned voices and a new one being made — and the jobs of
//! `nova-voxd` the page waits for, by id. Presses become requests through
//! [`Asks`] (a [`nova_voice::Link`]); the service's events come back to
//! [`Page::event`], which says what else to do ([`PageOut`]). What it
//! offers per provider comes from the provider's descriptor alone.
//! The compositor puts it on `NovaState`; [`view`] turns it into what the
//! shell draws.

pub mod clone;
pub mod fields;
pub mod view;

use nova_shell_ui::{speech::Tone, FieldId};
use nova_voice::{wire::Request, Caps, CloneStatus, ClonedVoice, Event, KeyOf, Provider, Secret, Voice};
use std::collections::BTreeMap;

/// What the page asks of `nova-voxd`.
pub trait Asks {
    /// Sends the request `make` builds with a fresh id; returns the id.
    fn ask(&mut self, make: &mut dyn FnMut(u64) -> Request) -> u64;
    /// Ends job `id` early; it still reports its end.
    fn finish(&mut self, id: u64);
    /// Drops job `id`: nothing more of it comes.
    fn hush(&mut self, id: u64);
}

impl Asks for nova_voice::Link {
    fn ask(&mut self, make: &mut dyn FnMut(u64) -> Request) -> u64 {
        nova_voice::Link::ask(self, make)
    }
    fn finish(&mut self, id: u64) {
        nova_voice::Link::finish(self, id);
    }
    fn hush(&mut self, id: u64) {
        nova_voice::Link::hush(self, id);
    }
}

/// The tabs of a provider's panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Voices,
    Mine,
    Tune,
    Key,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Tab::Voices => "Голоса",
            Tab::Mine => "Мои голоса",
            Tab::Tune => "Звучание",
            Tab::Key => "Ключ",
        }
    }

    /// The tabs `caps`'s provider has: «Мои голоса» only where it clones voices.
    pub fn of(caps: &Caps) -> Vec<Tab> {
        let mut tabs = vec![Tab::Voices];
        if caps.cloning.is_some() {
            tabs.push(Tab::Mine);
        }
        tabs.extend([Tab::Tune, Tab::Key]);
        tabs
    }
}

/// How a provider's key is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum KeyState {
    #[default]
    Unknown,
    Missing,
    Saved,
    Checking,
    /// A word was read with it (a check, a sample, a list of voices).
    Works,
    /// Refused, why in words.
    Bad(String),
}

impl KeyState {
    /// For its card.
    pub fn card(&self) -> (&str, Tone) {
        match self {
            KeyState::Unknown => ("Смотрю ключ…", Tone::Muted),
            KeyState::Missing => ("Нужен ключ", Tone::Warn),
            KeyState::Saved => ("Ключ сохранён", Tone::Good),
            KeyState::Checking => ("Проверяю ключ…", Tone::Muted),
            KeyState::Works => ("Ключ сохранён · работает", Tone::Good),
            KeyState::Bad(_) => ("Ключ не подошёл", Tone::Bad),
        }
    }

    pub fn stored(&self) -> bool {
        !matches!(self, KeyState::Missing | KeyState::Unknown)
    }
}

/// A line under the page: what the last sample or job said.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Note {
    pub text: String,
    pub tone: Tone,
}

impl Note {
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self { text: text.into(), tone }
    }
}

/// A sample being heard: the speech, its provider, the voice (`None`: the phrase of the bar).
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub id: u64,
    pub provider: Provider,
    pub voice: Option<String>,
    pub sounding: bool,
}

/// A provider's cloned voices as last heard.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clones {
    pub list: Vec<ClonedVoice>,
    pub loaded: bool,
    pub asking: bool,
    pub error: String,
}

impl Clones {
    fn upsert(&mut self, voice: ClonedVoice) {
        match self.list.iter_mut().find(|v| v.id == voice.id) {
            Some(v) => *v = voice,
            None => self.list.push(voice),
        }
    }
}

/// A job of the page in `nova-voxd`.
#[derive(Debug, Clone, PartialEq)]
enum Job {
    KeyCheck(Provider),
    KeyStore(Provider),
    KeyDelete(Provider),
    Verify(Provider),
    Clones(Provider),
    Clone(Provider),
    Unclone(Provider, String),
    Record(String),
    PlayTake,
}

/// What else to do after an event.
#[derive(Debug, Clone, PartialEq)]
pub enum PageOut {
    /// Soniox's key is there or not: dictation's too.
    SonioxKey(bool),
    /// A key was stored: check it with a word.
    Verify(Provider),
    /// Its voices may differ now: ask anew.
    Voices(Provider),
    /// Its key is known to be there: its voices can be asked for.
    Wanted,
    /// Read with this voice of the provider from now on.
    Choose(Provider, String),
}

#[derive(Debug, Default)]
pub struct Page {
    pub tab: Tab,
    pub filter: usize,
    pub page: usize,
    keys: BTreeMap<Provider, KeyState>,
    pub fields: fields::Fields,
    /// The phrase was edited: it no longer follows the language.
    pub phrase_custom: bool,
    pub preview: Option<Preview>,
    pub note: Note,
    clones: BTreeMap<Provider, Clones>,
    pub wizard: Option<clone::Wizard>,
    jobs: Vec<(u64, Job)>,
    /// The file picker is open (Settings stand aside for it).
    pub picking: bool,
    /// What a key in a field left to do after the keyboard's filter.
    pub typed: Option<fields::Typed>,
}

impl Page {
    pub fn key(&self, provider: Provider) -> &KeyState {
        static UNKNOWN: KeyState = KeyState::Unknown;
        self.keys.get(&provider).unwrap_or(&UNKNOWN)
    }

    pub fn set_key(&mut self, provider: Provider, state: KeyState) {
        self.keys.insert(provider, state);
    }

    pub fn clones(&self, provider: Provider) -> &Clones {
        static NONE: std::sync::OnceLock<Clones> = std::sync::OnceLock::new();
        self.clones.get(&provider).unwrap_or_else(|| NONE.get_or_init(Clones::default))
    }

    fn job(&self, id: u64) -> Option<&Job> {
        self.jobs.iter().find(|(j, _)| *j == id).map(|(_, job)| job)
    }

    fn busy(&self, provider: Provider) -> bool {
        self.jobs.iter().any(|(_, j)| matches!(j, Job::KeyStore(p) | Job::KeyDelete(p) | Job::Verify(p) if *p == provider))
    }

    /// A keyring job or a check of `provider` runs.
    pub fn key_busy(&self, provider: Provider) -> bool {
        self.busy(provider)
    }

    /// The page opened: how each key is doing is asked once.
    pub fn open(&mut self, a: &mut dyn Asks) {
        for p in Provider::ALL {
            if *self.key(p) == KeyState::Unknown && !self.jobs.iter().any(|(_, j)| *j == Job::KeyCheck(p)) {
                let of = KeyOf::of(p);
                let id = a.ask(&mut |id| Request::CheckKey { id, of });
                self.jobs.push((id, Job::KeyCheck(p)));
            }
        }
    }

    /// The key typed for `provider` goes to the keyring.
    pub fn store_key(&mut self, a: &mut dyn Asks, provider: Provider) {
        let key = self.fields.text(FieldId::SpeechKey).trim().to_string();
        if key.is_empty() || self.busy(provider) {
            return;
        }
        self.fields.clear(FieldId::SpeechKey);
        self.fields.blur();
        let of = KeyOf::of(provider);
        let mut secret = Some(Secret(key));
        let id = a.ask(&mut |id| Request::StoreKey { id, key: secret.take().unwrap_or(Secret(String::new())), of });
        self.jobs.push((id, Job::KeyStore(provider)));
        self.set_key(provider, KeyState::Checking);
        self.note = Note::new("Сохраняю ключ…", Tone::Muted);
    }

    pub fn delete_key(&mut self, a: &mut dyn Asks, provider: Provider) {
        if self.busy(provider) {
            return;
        }
        let of = KeyOf::of(provider);
        let id = a.ask(&mut |id| Request::DeleteKey { id, of });
        self.jobs.push((id, Job::KeyDelete(provider)));
    }

    /// A word read with `voice` and its stored key, not played.
    pub fn verify(&mut self, a: &mut dyn Asks, voice: Voice) {
        let provider = voice.provider;
        if self.jobs.iter().any(|(_, j)| *j == Job::Verify(provider)) {
            return;
        }
        let mut voice = Some(voice);
        let id = a.ask(&mut |id| Request::Verify { id, voice: voice.take().unwrap_or_default() });
        self.jobs.push((id, Job::Verify(provider)));
        self.set_key(provider, KeyState::Checking);
    }

    /// `provider`'s cloned voices, asked for unless they are coming.
    pub fn ask_clones(&mut self, a: &mut dyn Asks, provider: Provider) {
        if provider.caps().cloning.is_none() || self.clones(provider).asking {
            return;
        }
        let id = a.ask(&mut |id| Request::Clones { id, provider });
        self.jobs.push((id, Job::Clones(provider)));
        self.clones.entry(provider).or_default().asking = true;
    }

    pub fn unclone(&mut self, a: &mut dyn Asks, provider: Provider, voice: String) {
        let v = voice.clone();
        let mut voice = Some(voice);
        let id = a.ask(&mut |id| Request::Unclone { id, provider, voice: voice.take().unwrap_or_default() });
        self.jobs.push((id, Job::Unclone(provider, v)));
    }

    /// A sample recorded into `path`, at most `max_ms`.
    pub fn record(&mut self, a: &mut dyn Asks, path: &str, max_ms: u64, now: std::time::Instant) {
        self.stop_take(a);
        let p = path.to_string();
        let id = a.ask(&mut |id| Request::Record { id, path: p.clone(), max_ms });
        self.jobs.push((id, Job::Record(path.into())));
        self.wizard.get_or_insert_with(Default::default).recording(id, now);
    }

    pub fn stop_record(&mut self, a: &mut dyn Asks) {
        if let Some(job) = self.wizard.as_ref().and_then(clone::Wizard::recording_job) {
            a.finish(job);
        }
    }

    /// The take plays, or stops when it does.
    pub fn hear_take(&mut self, a: &mut dyn Asks) {
        let Some(w) = self.wizard.as_mut() else { return };
        if let Some(job) = w.take_playing() {
            a.hush(job);
            self.jobs.retain(|(j, _)| *j != job);
            w.playing(None);
            return;
        }
        let Some((path, _)) = w.take() else { return };
        let path = path.to_string();
        let id = a.ask(&mut |id| Request::Play { id, path: path.clone() });
        self.jobs.push((id, Job::PlayTake));
        w.playing(Some(id));
    }

    fn stop_take(&mut self, a: &mut dyn Asks) {
        if let Some(job) = self.wizard.as_ref().and_then(clone::Wizard::take_playing) {
            a.hush(job);
            self.jobs.retain(|(j, _)| *j != job);
        }
        if let Some(w) = self.wizard.as_mut() {
            w.playing(None);
        }
    }

    /// The take goes off as voice `name` of `provider`.
    pub fn upload(&mut self, a: &mut dyn Asks, provider: Provider) {
        let name = self.fields.text(FieldId::CloneName).trim().to_string();
        let min = provider.caps().cloning.map_or(0, |c| c.min_ms);
        let Some(path) = self.wizard.as_ref().filter(|w| w.ready(&name, min)).and_then(|w| w.take()).map(|(p, _)| p.to_string()) else { return };
        self.stop_take(a);
        let (n, p) = (name.clone(), path.clone());
        let id = a.ask(&mut |id| Request::Clone { id, provider, name: n.clone(), path: p.clone() });
        self.jobs.push((id, Job::Clone(provider)));
        if let Some(w) = self.wizard.as_mut() {
            w.sending(id);
        }
    }

    /// The new voice's steps are given up (or closed when done).
    pub fn close_wizard(&mut self, a: &mut dyn Asks) {
        self.stop_take(a);
        if let Some(job) = self.wizard.as_ref().and_then(clone::Wizard::recording_job) {
            a.hush(job);
            self.jobs.retain(|(j, _)| *j != job);
        }
        self.wizard = None;
        self.fields.clear(FieldId::CloneName);
        if self.fields.focus == Some(FieldId::CloneName) {
            self.fields.blur();
        }
    }

    /// An event of job `id`; `None` when the page has no such job.
    pub fn event(&mut self, id: u64, event: Event) -> Option<Vec<PageOut>> {
        let job = self.job(id)?.clone();
        if event.ends_job() {
            self.jobs.retain(|(j, _)| *j != id);
        }
        let mut out = Vec::new();
        match (job, event) {
            (Job::KeyCheck(p), Event::KeyReady(_)) => {
                if !matches!(self.key(p), KeyState::Works | KeyState::Bad(_)) {
                    self.set_key(p, KeyState::Saved);
                }
                out.push(PageOut::Wanted);
            }
            (Job::KeyCheck(p), Event::MissingKey(_)) => self.set_key(p, KeyState::Missing),
            // A locked or silent keyring (`nova-voxd` `key_job`) and a lost service say nothing of
            // the key: it is not known to be missing, and the next opening asks again.
            (Job::KeyCheck(p), Event::Error(_) | Event::Failed(_)) => self.set_key(p, KeyState::Unknown),
            (Job::KeyStore(p), Event::KeyReady(_)) => {
                self.set_key(p, KeyState::Saved);
                self.note = Note::new(format!("Ключ {} сохранён в связке ключей", p.caps().name), Tone::Muted);
                out.extend([PageOut::Verify(p), PageOut::Voices(p)]);
                if p == Provider::Soniox {
                    out.push(PageOut::SonioxKey(true));
                }
            }
            // `Failed` is the link's: the service was lost mid-job, the card must not stay on «Проверяю ключ…».
            (Job::KeyStore(p) | Job::KeyDelete(p), Event::Error(why) | Event::Failed(why)) => {
                self.set_key(p, KeyState::Missing);
                self.note = Note::new(why, Tone::Bad);
            }
            (Job::KeyDelete(p), Event::MissingKey(_)) => {
                self.set_key(p, KeyState::Missing);
                self.note = Note::new(format!("Ключ {} удалён", p.caps().name), Tone::Muted);
                out.push(PageOut::Voices(p));
                if p == Provider::Soniox {
                    out.push(PageOut::SonioxKey(false));
                }
            }
            // The key's row and its card say how it went.
            (Job::Verify(p), Event::Verified) => self.set_key(p, KeyState::Works),
            (Job::Verify(p), Event::Failed(why)) => {
                let missing = why.starts_with("Добавьте ключ");
                self.set_key(p, if missing { KeyState::Missing } else { KeyState::Bad(why) });
            }
            (Job::Clones(p), Event::Clones(list)) => {
                let c = self.clones.entry(p).or_default();
                (c.list, c.loaded, c.asking, c.error) = (list, true, false, String::new());
            }
            (Job::Clones(p), Event::Failed(why)) => {
                let c = self.clones.entry(p).or_default();
                (c.asking, c.error) = (false, why);
            }
            (Job::Clone(p), Event::Cloning(voice)) => {
                self.clones.entry(p).or_default().upsert(voice.clone());
                if let Some(w) = self.wizard.as_mut() {
                    w.progress(id, voice);
                }
            }
            (Job::Clone(p), Event::Cloned(voice)) => {
                self.clones.entry(p).or_default().upsert(voice.clone());
                if voice.status == CloneStatus::Ready {
                    out.push(PageOut::Choose(p, voice.id.clone()));
                }
                if let Some(w) = self.wizard.as_mut() {
                    w.made(id, voice);
                }
            }
            (Job::Clone(_), Event::Failed(why)) => {
                if let Some(w) = self.wizard.as_mut() {
                    w.refused(id, why);
                }
            }
            (Job::Unclone(p, voice), Event::Done) => {
                self.clones.entry(p).or_default().list.retain(|v| v.id != voice);
            }
            (Job::Unclone(p, _), Event::Failed(why)) => self.clones.entry(p).or_default().error = why,
            (Job::Record(path), event) => {
                if let Some(w) = self.wizard.as_mut() {
                    match event {
                        Event::Level(level) => {
                            w.level(id, level);
                        }
                        Event::Recorded { ms } => w.recorded(id, &path, Ok(ms)),
                        Event::Failed(why) => w.recorded(id, &path, Err(why)),
                        _ => {}
                    }
                }
            }
            (Job::PlayTake, Event::Spoken | Event::Cut) => {
                if let Some(w) = self.wizard.as_mut() {
                    w.playing(None);
                }
            }
            (Job::PlayTake, Event::Failed(why)) => {
                if let Some(w) = self.wizard.as_mut() {
                    w.playing(None);
                    w.error = why;
                }
            }
            _ => {}
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_voice::Priority;

    /// Records the requests; ids count from 100.
    #[derive(Default)]
    struct Probe {
        sent: Vec<Request>,
        finished: Vec<u64>,
        hushed: Vec<u64>,
    }

    impl Asks for Probe {
        fn ask(&mut self, make: &mut dyn FnMut(u64) -> Request) -> u64 {
            let id = 100 + self.sent.len() as u64;
            self.sent.push(make(id));
            id
        }
        fn finish(&mut self, id: u64) {
            self.finished.push(id);
        }
        fn hush(&mut self, id: u64) {
            self.hushed.push(id);
        }
    }

    #[test]
    fn opening_asks_about_every_key_once_and_their_answers_land_on_the_cards() {
        let (mut page, mut a) = (Page::default(), Probe::default());
        page.open(&mut a);
        page.open(&mut a);
        assert_eq!(a.sent.len(), 3, "once per provider: {:?}", a.sent);
        assert!(matches!(a.sent[1], Request::CheckKey { id: 101, of: KeyOf::OpenAi }));
        assert_eq!(page.event(100, Event::KeyReady("Ключ сохранён".into())), Some(vec![PageOut::Wanted]), "its voices can come now");
        assert_eq!(page.event(101, Event::MissingKey("нет".into())), Some(Vec::new()));
        assert_eq!(page.key(Provider::Soniox).card(), ("Ключ сохранён", Tone::Good));
        assert_eq!(page.key(Provider::OpenAi).card(), ("Нужен ключ", Tone::Warn));
        assert_eq!(page.event(999, Event::Done), None, "not the page's");
        page.event(100, Event::KeyJobDone);
        assert_eq!(page.event(100, Event::KeyReady(String::new())), None, "a job is forgotten at its end");
    }

    #[test]
    fn a_service_lost_mid_job_leaves_no_card_checking_and_a_silent_keyring_is_asked_again() {
        let (mut page, mut a) = (Page::default(), Probe::default());
        page.fields.press(FieldId::SpeechKey, 0);
        page.fields.paste("sk-test-1");
        page.store_key(&mut a, Provider::OpenAi);
        assert_eq!(page.key(Provider::OpenAi), &KeyState::Checking);
        page.event(100, Event::Failed(nova_voice::link::MISMATCH.into()));
        assert_ne!(page.key(Provider::OpenAi), &KeyState::Checking, "the job is over, its card too");
        assert_eq!(page.note.tone, Tone::Bad, "and says why");
        assert!(!page.key_busy(Provider::OpenAi));
        // A locked keyring does not say the key is missing: the page asks again when it is opened.
        let (mut page, mut a) = (Page::default(), Probe::default());
        page.open(&mut a);
        page.event(100, Event::Error("связка ключей заблокирована".into()));
        page.event(100, Event::KeyJobDone);
        assert_eq!(page.key(Provider::Soniox), &KeyState::Unknown);
        let before = a.sent.len();
        page.open(&mut a);
        assert!(a.sent.len() > before, "the key is checked once more: {:?}", a.sent);
    }

    #[test]
    fn a_stored_key_is_checked_with_a_word_and_never_kept_in_the_field() {
        let (mut page, mut a) = (Page::default(), Probe::default());
        page.fields.press(FieldId::SpeechKey, 0);
        page.fields.paste("sk-test-1");
        page.store_key(&mut a, Provider::OpenAi);
        assert!(matches!(&a.sent[0], Request::StoreKey { key, of: KeyOf::OpenAi, .. } if key.0 == "sk-test-1"));
        assert_eq!((page.fields.text(FieldId::SpeechKey), page.fields.focus), ("", None), "the key left the field");
        assert!(page.key_busy(Provider::OpenAi));
        let out = page.event(100, Event::KeyReady("Ключ сохранён".into())).unwrap();
        assert_eq!(out, [PageOut::Verify(Provider::OpenAi), PageOut::Voices(Provider::OpenAi)]);
        page.event(100, Event::KeyJobDone);
        page.verify(&mut a, Voice { provider: Provider::OpenAi, ..Default::default() });
        assert_eq!(page.key(Provider::OpenAi), &KeyState::Checking);
        page.event(101, Event::Failed("OpenAI не принял ключ: проверьте, что он скопирован целиком и не отозван".into()));
        assert!(matches!(page.key(Provider::OpenAi), KeyState::Bad(why) if why.contains("не принял")));
        assert_eq!(page.key(Provider::OpenAi).card(), ("Ключ не подошёл", Tone::Bad));
        page.verify(&mut a, Voice { provider: Provider::OpenAi, ..Default::default() });
        page.event(102, Event::Verified);
        assert_eq!(page.key(Provider::OpenAi).card(), ("Ключ сохранён · работает", Tone::Good));
        // Soniox's key is dictation's: storing and deleting it says so.
        page.fields.press(FieldId::SpeechKey, 0);
        page.fields.paste("sx");
        page.store_key(&mut a, Provider::Soniox);
        assert!(page.event(103, Event::KeyReady(String::new())).unwrap().contains(&PageOut::SonioxKey(true)));
        page.event(103, Event::KeyJobDone);
        page.delete_key(&mut a, Provider::Soniox);
        assert!(page.event(104, Event::MissingKey(String::new())).unwrap().contains(&PageOut::SonioxKey(false)));
        assert_eq!(page.key(Provider::Soniox), &KeyState::Missing);
    }

    #[test]
    fn a_new_voice_is_recorded_heard_sent_and_chosen_once_ready() {
        let (mut page, mut a) = (Page::default(), Probe::default());
        let now = std::time::Instant::now();
        page.wizard = Some(Default::default());
        page.record(&mut a, "/r/s.wav", 20_000, now);
        assert!(matches!(&a.sent[0], Request::Record { id: 100, path, max_ms: 20_000 } if path == "/r/s.wav"));
        page.event(100, Event::Level(0.4));
        page.stop_record(&mut a);
        assert_eq!(a.finished, [100]);
        page.event(100, Event::Recorded { ms: 12_000 });
        page.hear_take(&mut a);
        assert!(matches!(&a.sent[1], Request::Play { id: 101, .. }));
        page.hear_take(&mut a);
        assert_eq!(a.hushed, [101], "heard again: stopped");
        page.fields.press(FieldId::CloneName, 0);
        page.fields.paste("Мой голос");
        page.upload(&mut a, Provider::Soniox);
        assert_eq!(a.sent.len(), 2, "no consent, nothing sent");
        page.wizard.as_mut().unwrap().consent = true;
        page.upload(&mut a, Provider::Soniox);
        assert!(matches!(&a.sent[2], Request::Clone { id: 102, provider: Provider::Soniox, name, path } if name == "Мой голос" && path == "/r/s.wav"));
        let made = ClonedVoice { id: "v-1".into(), name: "Мой голос".into(), status: CloneStatus::Processing, error: String::new() };
        page.event(102, Event::Cloning(made.clone()));
        assert_eq!(page.clones(Provider::Soniox).list.len(), 1, "listed while it is processed");
        let ready = ClonedVoice { status: CloneStatus::Ready, ..made };
        assert_eq!(page.event(102, Event::Cloned(ready)).unwrap(), [PageOut::Choose(Provider::Soniox, "v-1".into())]);
        assert_eq!(page.clones(Provider::Soniox).list[0].status, CloneStatus::Ready);
        page.unclone(&mut a, Provider::Soniox, "v-1".into());
        page.event(103, Event::Done);
        assert!(page.clones(Provider::Soniox).list.is_empty());
        page.close_wizard(&mut a);
        assert!(page.wizard.is_none() && page.fields.text(FieldId::CloneName).is_empty());
        let _ = Priority::Normal;
    }

    #[test]
    fn tabs_follow_what_the_provider_offers() {
        assert_eq!(Tab::of(Provider::Soniox.caps()), [Tab::Voices, Tab::Mine, Tab::Tune, Tab::Key]);
        assert_eq!(Tab::of(Provider::OpenAi.caps()), [Tab::Voices, Tab::Tune, Tab::Key]);
        let (mut page, mut a) = (Page::default(), Probe::default());
        page.ask_clones(&mut a, Provider::OpenAi);
        assert!(a.sent.is_empty(), "OpenAI clones nothing");
        page.ask_clones(&mut a, Provider::Soniox);
        page.ask_clones(&mut a, Provider::Soniox);
        assert_eq!(a.sent.len(), 1, "asked once while it comes");
        page.event(100, Event::Failed("Нет связи с Soniox: проверьте сеть".into()));
        assert!(page.clones(Provider::Soniox).error.contains("Нет связи"));
    }
}

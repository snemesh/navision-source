// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The fake service's side of the voice page: an in-memory keyring per
//! provider (empty, or with the keys `NOVA_FAKE_KEYS=soniox,openai,xai`
//! names: a machine set up for dictation has Soniox's), voices
//! of each provider, a key check that takes any key but one with «bad», a
//! scripted microphone for samples (a tone's levels, a silent WAV), a
//! player that only takes its time, and cloned voices that become ready
//! after a moment (a name with «сбой» fails).

use crate::serve::Recording;
use crate::speech::{provider::fixed_voices, wav, Pcm};
use nova_voice::{CloneStatus, ClonedVoice, Event, KeyOf, Provider, Voice, VoiceInfo};
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, atomic::Ordering, mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

/// How long a cloned voice is "processed".
const PROCESSING: Duration = Duration::from_millis(1500);
/// A level of the scripted microphone this often.
const LEVEL_EVERY: Duration = Duration::from_millis(80);

#[derive(Default)]
pub struct Page {
    pub keys: Arc<Mutex<HashMap<KeyOf, String>>>,
    clones: Arc<Mutex<Vec<ClonedVoice>>>,
    next: Arc<Mutex<u64>>,
}

impl Page {
    pub fn new() -> Self {
        let page = Self::default();
        let named = std::env::var("NOVA_FAKE_KEYS").unwrap_or_default();
        let mut keys = page.keys.lock().unwrap_or_else(|p| p.into_inner());
        for of in named.split(',').filter_map(Provider::parse).map(KeyOf::of) {
            keys.insert(of, "fake-key".into());
        }
        drop(keys);
        page
    }

    fn key(&self, provider: Provider) -> Option<String> {
        self.keys.lock().unwrap_or_else(|p| p.into_inner()).get(&KeyOf::of(provider)).cloned()
    }

    /// Voices of each provider; one with a list from its API needs its key.
    pub fn voices(&self, voice: &Voice) -> Event {
        let caps = voice.provider.caps();
        if caps.live_voices && self.key(voice.provider).is_none() {
            return Event::Failed(crate::speech::provider::no_key(caps));
        }
        Event::Voices(match voice.provider {
            Provider::Soniox => soniox(),
            _ => fixed_voices(caps).into_iter().filter(|v| v.reads_with(&voice.model)).collect(),
        })
    }

    pub fn verify(&self, voice: &Voice, events: mpsc::Sender<Event>) {
        let key = self.key(voice.provider);
        let caps = voice.provider.caps();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            let _ = events.send(match key {
                None => Event::Failed(crate::speech::provider::no_key(caps)),
                Some(k) if k.contains("bad") => Event::Failed(format!("{} не принял ключ: проверьте, что он скопирован целиком и не отозван", caps.name)),
                Some(_) => Event::Verified,
            });
        });
    }

    pub fn clones(&self, provider: Provider) -> Event {
        if provider.caps().cloning.is_none() {
            return Event::Failed("Этот голос не умеет делать голоса по записи".into());
        }
        Event::Clones(self.clones.lock().unwrap_or_else(|p| p.into_inner()).clone())
    }

    pub fn clone_voice(&self, provider: Provider, name: String, path: String, events: mpsc::Sender<Event>) {
        let (clones, next) = (self.clones.clone(), self.next.clone());
        let keyed = self.key(provider).is_some();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            if !keyed {
                let _ = events.send(Event::Failed(crate::speech::provider::no_key(provider.caps())));
                return;
            }
            if !std::path::Path::new(&path).exists() {
                let _ = events.send(Event::Failed("Не удалось открыть запись".into()));
                return;
            }
            let id = {
                let mut n = next.lock().unwrap_or_else(|p| p.into_inner());
                *n += 1;
                format!("5b1e0000-0000-4000-8000-{:012}", *n)
            };
            let mut voice = ClonedVoice { id, name: name.trim().to_string(), status: CloneStatus::Processing, error: String::new() };
            clones.lock().unwrap_or_else(|p| p.into_inner()).push(voice.clone());
            let _ = events.send(Event::Cloning(voice.clone()));
            std::thread::sleep(PROCESSING);
            if name.contains("сбой") {
                voice.status = CloneStatus::Failed;
                voice.error = "Soniox не смог сделать голос из этой записи".into();
            } else {
                voice.status = CloneStatus::Ready;
            }
            if let Some(kept) = clones.lock().unwrap_or_else(|p| p.into_inner()).iter_mut().find(|c| c.id == voice.id) {
                *kept = voice.clone();
            }
            let _ = events.send(Event::Cloned(voice));
        });
    }

    pub fn unclone(&self, voice: &str) -> Event {
        let mut clones = self.clones.lock().unwrap_or_else(|p| p.into_inner());
        let before = clones.len();
        clones.retain(|c| c.id != voice);
        if clones.len() < before { Event::Done } else { Event::Failed("Soniox не нашёл голос или модель".into()) }
    }
}

/// A scripted sample or playback; stopping it ends it.
pub struct Job(Arc<AtomicBool>);

impl Recording for Job {
    fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A tone's levels every 80 ms until stopped or `max_ms`, then a silent
/// WAV of that length at `path` and `recorded`.
pub fn record(path: String, max_ms: u64, events: mpsc::Sender<Event>) -> Job {
    let stopped = Arc::new(AtomicBool::new(false));
    let stop = stopped.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut tick = 0u32;
        while !stop.load(Ordering::SeqCst) && started.elapsed() < Duration::from_millis(max_ms) {
            std::thread::sleep(LEVEL_EVERY);
            tick += 1;
            let level = 0.45 + 0.35 * (tick as f32 * 0.7).sin() * (tick as f32 * 0.13).cos();
            if events.send(Event::Level(level.clamp(0.05, 1.0))).is_err() {
                return;
            }
        }
        let ms = (started.elapsed().as_millis() as u64).min(max_ms);
        let pcm = Pcm { rate: crate::sample::RATE, channels: 1 };
        let len = (ms * u64::from(pcm.rate) / 1000 * 2) as u32;
        let mut file = wav::wav_header(pcm, false);
        file[4..8].copy_from_slice(&(36 + len).to_le_bytes());
        file[40..44].copy_from_slice(&len.to_le_bytes());
        file.resize(file.len() + len as usize, 0);
        let _ = std::fs::write(&path, file);
        let _ = events.send(Event::Recorded { ms });
    });
    Job(stopped)
}

/// `speaking`, then `spoken` after a while (sooner when stopped: then nothing).
pub fn play(events: mpsc::Sender<Event>) -> Job {
    let stopped = Arc::new(AtomicBool::new(false));
    let stop = stopped.clone();
    std::thread::spawn(move || {
        let _ = events.send(Event::Speaking);
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(2) {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = events.send(Event::Spoken);
    });
    Job(stopped)
}

/// A few dozen voices as Soniox would list them.
fn soniox() -> Vec<VoiceInfo> {
    const VOICES: [(&str, &str, &str); 24] = [
        ("Andrei", "male", "A neutral Russian male voice, clear and steady."),
        ("Vadim", "male", "A deep, calm Russian male voice."),
        ("Kirill", "male", "A young, friendly Russian male voice."),
        ("Nina", "female", "A warm Russian female voice."),
        ("Elena", "female", "A bright, confident Russian female voice."),
        ("Bohdan", "male", "A gentle Ukrainian male voice."),
        ("Oksana", "female", "A lively Ukrainian female voice."),
        ("Adrian", "male", "A clear, neutral American male voice."),
        ("Maya", "female", "A steady, warm American female voice."),
        ("Daniel", "male", "A composed British male voice."),
        ("Emma", "female", "Offhand British delivery."),
        ("Grace", "female", "A soft Australian female voice."),
        ("Liam", "male", "An upbeat American male voice."),
        ("Olivia", "female", "A crisp British female voice."),
        ("Hans", "male", "A measured German male voice."),
        ("Lena", "female", "A friendly German female voice."),
        ("Claire", "female", "An elegant French female voice."),
        ("Louis", "male", "A relaxed French male voice."),
        ("Lucia", "female", "A warm Spanish female voice."),
        ("Mateo", "male", "An energetic Spanish male voice."),
        ("Marco", "male", "A smooth Italian male voice."),
        ("Sofia", "female", "A gentle Italian female voice."),
        ("Yuki", "female", "A calm Japanese female voice."),
        ("Arjun", "male", "A clear Hindi male voice."),
    ];
    VOICES
        .iter()
        .map(|(id, gender, description)| VoiceInfo {
            id: id.to_string(),
            gender: gender.to_string(),
            description: description.to_string(),
            languages: crate::speech::soniox::voices::languages_of(description),
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fake_page_needs_keys_where_the_real_one_does() {
        let page = Page::default();
        assert!(matches!(page.voices(&Voice::default()), Event::Failed(why) if why.contains("Soniox")));
        assert!(matches!(page.voices(&Voice { provider: Provider::OpenAi, model: "tts-1".into(), ..Default::default() }), Event::Voices(v) if v.len() == 9), "OpenAI's list is fixed");
        page.keys.lock().unwrap().insert(KeyOf::Soniox, "k".into());
        let Event::Voices(voices) = page.voices(&Voice::default()) else { panic!() };
        assert!(voices.iter().filter(|v| v.languages == ["ru"]).count() >= 5);
        assert!(matches!(page.clones(Provider::OpenAi), Event::Failed(_)));
        assert_eq!(page.clones(Provider::Soniox), Event::Clones(Vec::new()));
        assert!(matches!(page.unclone("nope"), Event::Failed(_)));
    }

    #[test]
    fn a_fake_clone_is_processed_then_ready_and_can_be_deleted() {
        let page = Page::default();
        page.keys.lock().unwrap().insert(KeyOf::Soniox, "k".into());
        let path = std::env::temp_dir().join(format!("nova-voxd-fake-sample-{}.wav", std::process::id()));
        let (tx, rx) = mpsc::channel();
        let take = record(path.display().to_string(), 200, tx);
        let mut events: Vec<Event> = rx.iter().take_while(|e| !e.ends_job()).collect();
        drop(take);
        assert!(events.iter().all(|e| matches!(e, Event::Level(_))) && !events.is_empty());
        assert!(path.exists());
        let (tx, rx) = mpsc::channel();
        page.clone_voice(Provider::Soniox, "Мой".into(), path.display().to_string(), tx);
        events = rx.iter().collect();
        assert!(matches!(&events[..], [Event::Cloning(a), Event::Cloned(b)] if a.status == CloneStatus::Processing && b.status == CloneStatus::Ready), "{events:?}");
        let Event::Clones(list) = page.clones(Provider::Soniox) else { panic!() };
        assert_eq!(list.len(), 1);
        assert_eq!(page.unclone(&list[0].id), Event::Done);
        let _ = std::fs::remove_file(path);
    }
}

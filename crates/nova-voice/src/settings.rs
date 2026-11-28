// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голос as kept in `settings.json` under `speech`: the
//! provider the whole system speaks with, and for each provider its own
//! choices (voice, model, language, speed, how to speak), so switching
//! providers loses nothing; whether agents may speak; how much the rest of
//! the sound is lowered while NovaOS speaks (`duck`). Keys are never here:
//! they are in the keyring. What each provider takes comes from its
//! descriptor ([`crate::Caps`]); a provider added there needs nothing
//! new here.
//!
//! ```json
//! "speech": {"provider": "openai", "agents": true, "duck": "light",
//!            "providers": {"soniox": {"voice": "Nina", "language": "ru"},
//!                          "openai": {"voice": "cedar", "model": "gpt-4o-mini-tts", "speed": 110, "instructions": "Спокойно"}}}
//! ```
//!
//! The older shape (`"engine": "soniox", "voice": …`) is read once and
//! moved under its provider.

use crate::{Duck, Provider, Voice};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The longest «Манера речи» kept.
pub const MAX_INSTRUCTIONS: usize = 1000;

/// One provider's choices; empty means its default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// A built-in voice or a cloned one's id; empty: its own for the language.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub voice: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// Percent of its own speed; 0: its own.
    #[serde(skip_serializing_if = "is_zero")]
    pub speed: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instructions: String,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechSettings {
    /// A provider this build does not know (a newer one wrote it) reads as Soniox.
    #[serde(deserialize_with = "known_provider")]
    pub provider: Provider,
    /// Agents may report aloud (`nova-mcp`'s `say`, `nova-ctl say --agent`).
    pub agents: bool,
    /// The other programs' sound while NovaOS speaks; a value of a newer
    /// build reads as the default.
    #[serde(skip_serializing_if = "is_strong", deserialize_with = "known_duck")]
    pub duck: Duck,
    /// Choices of providers this build does not know are left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "known_providers")]
    pub providers: BTreeMap<Provider, Choice>,
    /// The older shape, read once by [`SpeechSettings::fix`].
    #[serde(skip_serializing)]
    engine: Option<String>,
    #[serde(skip_serializing)]
    voice: String,
    #[serde(skip_serializing)]
    language: String,
    #[serde(skip_serializing)]
    speed: u16,
    #[serde(skip_serializing)]
    url: String,
    #[serde(skip_serializing)]
    model: String,
}

fn is_strong(d: &Duck) -> bool {
    *d == Duck::default()
}

fn known_duck<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Duck, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

fn known_provider<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Provider, D::Error> {
    Ok(Provider::parse(&String::deserialize(d)?).unwrap_or_default())
}

fn known_providers<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<Provider, Choice>, D::Error> {
    let all = BTreeMap::<String, serde_json::Value>::deserialize(d)?;
    Ok(all.into_iter().filter_map(|(k, v)| Some((Provider::parse(&k)?, serde_json::from_value(v).ok()?))).collect())
}

impl Default for SpeechSettings {
    fn default() -> Self {
        Self { provider: Provider::Soniox, agents: true, duck: Duck::default(), providers: BTreeMap::new(), engine: None, voice: String::new(), language: String::new(), speed: 0, url: String::new(), model: String::new() }
    }
}

impl SpeechSettings {
    /// The older shape moved under its provider, and hand-edited values back in range.
    pub fn fix(&mut self) {
        if let Some(engine) = self.engine.take() {
            let (provider, carried) = match engine.as_str() {
                "http" if self.url.contains("api.openai.com") => (Provider::OpenAi, true),
                "soniox" => (Provider::Soniox, true),
                // Piper, espeak-ng and a server of one's own are gone: Soniox speaks.
                _ => (Provider::Soniox, false),
            };
            self.provider = provider;
            let choice = self.providers.entry(provider).or_default();
            if carried && *choice == Choice::default() {
                *choice = Choice { voice: std::mem::take(&mut self.voice), model: std::mem::take(&mut self.model), language: std::mem::take(&mut self.language), speed: self.speed, instructions: String::new() };
            }
        } else if !self.voice.is_empty() || !self.language.is_empty() {
            // `voice` without `engine`: the old default, Soniox.
            let choice = self.providers.entry(Provider::Soniox).or_default();
            if *choice == Choice::default() {
                *choice = Choice { voice: std::mem::take(&mut self.voice), language: std::mem::take(&mut self.language), speed: self.speed, ..Choice::default() };
            }
        }
        (self.voice, self.language, self.url, self.model, self.speed) = Default::default();
        for (provider, choice) in self.providers.iter_mut() {
            let caps = provider.caps();
            if !caps.languages.iter().any(|l| l.code == choice.language) {
                choice.language.clear();
            }
            if caps.model(&choice.model).is_none() {
                choice.model.clear();
            }
            if choice.speed != 0 {
                choice.speed = caps.clamp_speed(choice.speed);
            }
            if choice.speed == 100 {
                choice.speed = 0;
            }
            if choice.instructions.len() > MAX_INSTRUCTIONS {
                let mut end = MAX_INSTRUCTIONS;
                while !choice.instructions.is_char_boundary(end) {
                    end -= 1;
                }
                choice.instructions.truncate(end);
            }
        }
        self.providers.retain(|_, c| *c != Choice::default());
    }

    /// The choices of `provider`, as stored.
    pub fn choice(&self, provider: Provider) -> Choice {
        self.providers.get(&provider).cloned().unwrap_or_default()
    }

    fn choice_mut(&mut self, provider: Provider) -> &mut Choice {
        self.providers.entry(provider).or_default()
    }

    /// The language of `provider` (its default when none is chosen).
    pub fn language_of(&self, provider: Provider) -> String {
        let chosen = self.choice(provider).language;
        if chosen.is_empty() { provider.caps().default_language().to_string() } else { chosen }
    }

    /// The model of `provider` (its default when none is chosen).
    pub fn model_of(&self, provider: Provider) -> String {
        let chosen = self.choice(provider).model;
        if chosen.is_empty() { provider.caps().default_model().to_string() } else { chosen }
    }

    /// The speed of `provider`, percent.
    pub fn speed_of(&self, provider: Provider) -> u16 {
        match self.choice(provider).speed {
            0 => 100,
            s => provider.caps().clamp_speed(s),
        }
    }

    /// The voice of the system; `voice` names another voice of its provider.
    pub fn voice(&self, voice: Option<&str>) -> Voice {
        self.voice_of(self.provider, voice)
    }

    /// The voice of `provider` as set up for it, `voice` instead of its own when given.
    pub fn voice_of(&self, provider: Provider, voice: Option<&str>) -> Voice {
        let c = self.choice(provider);
        let caps = provider.caps();
        let model = self.model_of(provider);
        Voice {
            provider,
            voice: voice.map(str::to_string).unwrap_or(c.voice),
            language: self.language_of(provider),
            // Its own speed travels as none.
            speed: if self.speed_of(provider) == 100 { 0 } else { self.speed_of(provider) },
            instructions: if caps.takes_instructions(&model) { c.instructions } else { String::new() },
            model: if caps.models.len() > 1 { model } else { String::new() },
            duck: self.duck,
        }
    }

    /// Another provider: its own choices come back.
    pub fn set_provider(&mut self, provider: Provider) -> bool {
        let changed = self.provider != provider;
        self.provider = provider;
        changed
    }

    pub fn set_voice(&mut self, provider: Provider, voice: &str) {
        self.choice_mut(provider).voice = voice.to_string();
    }

    /// Another model; a voice it does not read with goes back to the provider's own.
    pub fn set_model(&mut self, provider: Provider, model: &str, reads: impl Fn(&str) -> bool) -> bool {
        let caps = provider.caps();
        let Some(m) = caps.model(model) else { return false };
        let choice = self.choice_mut(provider);
        let changed = choice.model != m.id;
        choice.model = if m.id == caps.default_model() { String::new() } else { m.id.to_string() };
        if !choice.voice.is_empty() && !reads(&choice.voice) {
            choice.voice.clear();
        }
        changed
    }

    pub fn set_language(&mut self, provider: Provider, code: &str) -> bool {
        if !provider.caps().languages.iter().any(|l| l.code == code) {
            return false;
        }
        let choice = self.choice_mut(provider);
        let changed = choice.language != code;
        choice.language = code.to_string();
        changed
    }

    pub fn set_speed(&mut self, provider: Provider, percent: u16) {
        let s = provider.caps().clamp_speed(percent);
        self.choice_mut(provider).speed = if s == 100 { 0 } else { s };
    }

    pub fn set_instructions(&mut self, provider: Provider, text: &str) {
        let mut text = text.to_string();
        if text.len() > MAX_INSTRUCTIONS {
            let mut end = MAX_INSTRUCTIONS;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        self.choice_mut(provider).instructions = text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_soniox_with_its_own_voice_and_agents_may_speak() {
        let s = SpeechSettings::default();
        assert_eq!((s.provider, s.agents), (Provider::Soniox, true));
        let v = s.voice(None);
        assert_eq!((v.provider, v.voice.as_str(), v.language.as_str(), v.speed, v.model.as_str()), (Provider::Soniox, "", "ru", 0, ""), "its own voice and speed, its one model unnamed");
        assert_eq!(serde_json::to_value(&s).unwrap(), serde_json::json!({"provider":"soniox","agents":true}));
    }

    #[test]
    fn the_others_are_lowered_strongly_unless_chosen_and_every_voice_carries_it() {
        assert_eq!(SpeechSettings::default().voice(None).duck, Duck::Strong);
        let mut s: SpeechSettings = serde_json::from_str(r#"{"provider":"xai","duck":"off"}"#).unwrap();
        s.fix();
        assert_eq!((s.voice(None).duck, s.voice_of(Provider::Soniox, Some("Kirill")).duck), (Duck::Off, Duck::Off));
        assert_eq!(serde_json::to_value(&s).unwrap()["duck"], "off");
        let newer: SpeechSettings = serde_json::from_str(r#"{"duck":"whisper","agents":false}"#).unwrap();
        assert_eq!((newer.duck, newer.agents), (Duck::Strong, false), "the rest of the file is kept");
    }

    #[test]
    fn the_older_shape_moves_under_its_provider() {
        let mut s: SpeechSettings = serde_json::from_str(r#"{"engine":"soniox","voice":"Nina","language":"ru","speed":110,"agents":false}"#).unwrap();
        s.fix();
        assert_eq!((s.provider, s.agents), (Provider::Soniox, false));
        assert_eq!(s.choice(Provider::Soniox), Choice { voice: "Nina".into(), language: "ru".into(), speed: 110, ..Choice::default() });
        assert_eq!(serde_json::to_value(&s).unwrap(), serde_json::json!({"provider":"soniox","agents":false,"providers":{"soniox":{"voice":"Nina","language":"ru","speed":110}}}));
        let mut s: SpeechSettings = serde_json::from_str(r#"{"engine":"http","url":"https://api.openai.com/v1","model":"tts-1","voice":"alloy"}"#).unwrap();
        s.fix();
        assert_eq!((s.provider, s.choice(Provider::OpenAi).voice.as_str(), s.model_of(Provider::OpenAi).as_str()), (Provider::OpenAi, "alloy", "tts-1"));
        for gone in [r#"{"engine":"piper","piper_model":"/m.onnx"}"#, r#"{"engine":"espeak"}"#, r#"{"engine":"http","url":"http://localhost:8880/v1"}"#, r#"{"engine":"auto"}"#] {
            let mut s: SpeechSettings = serde_json::from_str(gone).unwrap();
            s.fix();
            assert_eq!((s.provider, s.providers.len()), (Provider::Soniox, 0), "{gone}");
        }
        let mut bare: SpeechSettings = serde_json::from_str(r#"{"voice":"Kirill","agents":false}"#).unwrap();
        bare.fix();
        assert_eq!((bare.provider, bare.choice(Provider::Soniox).voice.as_str()), (Provider::Soniox, "Kirill"));
    }

    #[test]
    fn hand_edits_are_held_in_range_and_unknown_providers_are_left_out() {
        let mut s: SpeechSettings = serde_json::from_str(r#"{"provider":"xai","providers":{"xai":{"language":"xx","speed":400,"model":"nope"},"openai":{"speed":100}}}"#).unwrap();
        s.fix();
        assert_eq!(s.choice(Provider::Xai), Choice { speed: 150, ..Choice::default() });
        assert!(!s.providers.contains_key(&Provider::OpenAi), "its own speed is no choice");
        let newer: SpeechSettings = serde_json::from_str(r#"{"provider":"elevenlabs","providers":{"elevenlabs":{"voice":"x"},"xai":{"voice":"rex"}},"agents":false}"#).unwrap();
        assert_eq!((newer.provider, newer.providers.len(), newer.agents), (Provider::Soniox, 1, false), "the rest of the file is kept");
    }

    #[test]
    fn each_provider_keeps_its_own_choices_and_gets_only_what_it_takes() {
        let mut s = SpeechSettings::default();
        s.set_voice(Provider::Soniox, "Kirill");
        assert!(s.set_provider(Provider::OpenAi));
        s.set_voice(Provider::OpenAi, "cedar");
        s.set_instructions(Provider::OpenAi, "Спокойно и тепло");
        s.set_speed(Provider::OpenAi, 120);
        let v = s.voice(None);
        assert_eq!((v.provider, v.voice.as_str(), v.model.as_str(), v.speed, v.instructions.as_str(), v.language.as_str()), (Provider::OpenAi, "cedar", "gpt-4o-mini-tts", 120, "Спокойно и тепло", ""));
        // tts-1 takes no manner and reads with 9 voices: cedar is not one.
        assert!(s.set_model(Provider::OpenAi, "tts-1", |v| v != "cedar"));
        let v = s.voice(None);
        assert_eq!((v.model.as_str(), v.voice.as_str(), v.instructions.as_str()), ("tts-1", "", ""));
        assert_eq!(s.choice(Provider::OpenAi).instructions, "Спокойно и тепло", "kept for when the model takes it again");
        assert!(!s.set_model(Provider::OpenAi, "nope", |_| true));
        s.set_provider(Provider::Soniox);
        assert_eq!(s.voice(None).voice, "Kirill", "Soniox's voice came back");
        assert!(s.set_language(Provider::Soniox, "en") && !s.set_language(Provider::Soniox, "en") && !s.set_language(Provider::Soniox, "xx"));
        assert_eq!(s.voice_of(Provider::Xai, Some("rex")).voice, "rex");
        s.set_instructions(Provider::OpenAi, &"я".repeat(900));
        assert!(s.choice(Provider::OpenAi).instructions.len() <= MAX_INSTRUCTIONS);
    }
}

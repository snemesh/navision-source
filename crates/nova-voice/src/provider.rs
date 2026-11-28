// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The providers NovaOS speaks through and what each one offers: a
//! [`Caps`] descriptor per [`Provider`]. The service's adapters read it
//! for their defaults, and Settings → Голос is drawn from it alone — its
//! models, languages, speed range, voice list, whether it clones voices,
//! where its key comes from — so a new provider is a new descriptor and a
//! new adapter in `nova-voxd`, not new branches in the page.
//!
//! Facts are from the providers' docs as of 2026-10-25: Soniox
//! (soniox.com/docs/tts, `tts-rt-v2`, voice cloning), OpenAI
//! (`/v1/audio/speech`), xAI (`/v1/tts`).

use serde::{Deserialize, Serialize};

/// Who reads text aloud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Provider {
    /// Soniox's realtime voice over a WebSocket, with dictation's key.
    #[default]
    #[serde(rename = "soniox")]
    Soniox,
    /// OpenAI's `/v1/audio/speech`.
    #[serde(rename = "openai")]
    OpenAi,
    /// xAI's (Grok's) `/v1/tts`.
    #[serde(rename = "xai")]
    Xai,
}

impl Provider {
    /// In the order Settings → Голос shows them.
    pub const ALL: [Provider; 3] = [Provider::Soniox, Provider::OpenAi, Provider::Xai];

    /// What it offers.
    pub fn caps(self) -> &'static Caps {
        match self {
            Provider::Soniox => &SONIOX,
            Provider::OpenAi => &OPENAI,
            Provider::Xai => &XAI,
        }
    }

    /// Its name in `settings.json`, the control socket and logs.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Soniox => "soniox",
            Provider::OpenAi => "openai",
            Provider::Xai => "xai",
        }
    }

    pub fn parse(id: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.id() == id.trim())
    }

    /// Where it is in [`Provider::ALL`].
    pub fn index(self) -> usize {
        Provider::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

/// A model to pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    /// What the page calls it.
    pub label: &'static str,
    /// One line on what it is good at.
    pub note: &'static str,
    /// It takes instructions on how to speak («Манера речи»).
    pub instructions: bool,
}

/// A language to pick: what the provider is told, and how the page names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    /// On a segment: `RU`.
    pub short: &'static str,
}

/// A voice the provider always has, when it has no list to ask for (or
/// while that list has not come).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedVoice {
    pub id: &'static str,
    pub name: &'static str,
    /// `male`, `female` or empty.
    pub gender: &'static str,
    /// A short note in Russian («Рекомендуется»).
    pub note: &'static str,
    /// The models it works with; empty: all.
    pub models: &'static [&'static str],
}

/// Voice cloning: a voice made from a short recording of a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cloning {
    /// The longest sample the page records, and the shortest worth sending.
    pub max_ms: u32,
    pub min_ms: u32,
    /// What the person reads aloud for the sample.
    pub script: &'static str,
}

/// The provider's key: whose it is in the keyring and where to get one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInfo {
    pub of: crate::wire::KeyOf,
    /// Where a key is made.
    pub site: &'static str,
    /// One line about the key under its row (empty: none).
    pub note: &'static str,
}

/// What a provider offers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caps {
    pub provider: Provider,
    pub name: &'static str,
    /// One line on the card.
    pub tagline: &'static str,
    /// The letter on its card's mark, and the mark's gradient (top, bottom).
    pub glyph: &'static str,
    pub colors: [u32; 2],
    /// Models; one or none: no choice is shown.
    pub models: &'static [Model],
    /// Languages it is told to read in; empty: it reads the text's own.
    pub languages: &'static [Language],
    /// Speed, percent of its own: the range it takes.
    pub speed: Option<(u16, u16)>,
    /// Its voices come from its API ([`Caps::voices`] until they do).
    pub live_voices: bool,
    pub voices: &'static [FixedVoice],
    pub cloning: Option<Cloning>,
    /// It reads text still being written (an answer as it streams).
    pub streams: bool,
    pub key: KeyInfo,
    /// How to colour the reading, if it takes hints in the text (empty: none).
    pub hint: &'static str,
}

impl Caps {
    /// The voice it reads `language` with when none is chosen.
    pub fn default_voice(&self, language: &str) -> &'static str {
        match self.provider {
            Provider::Soniox => match language {
                "ru" => "Andrei",
                "uk" => "Bohdan",
                _ => "Adrian",
            },
            Provider::OpenAi => "marin",
            Provider::Xai => "eve",
        }
    }

    /// The model it reads with when none is chosen (empty: it has none).
    pub fn default_model(&self) -> &'static str {
        self.models.first().map_or("", |m| m.id)
    }

    pub fn model(&self, id: &str) -> Option<&'static Model> {
        self.models.iter().find(|m| m.id == id)
    }

    /// `model` (its default when empty) takes instructions.
    pub fn takes_instructions(&self, model: &str) -> bool {
        let model = if model.is_empty() { self.default_model() } else { model };
        self.model(model).is_some_and(|m| m.instructions)
    }

    /// The language it reads in by default (empty: the text's own).
    pub fn default_language(&self) -> &'static str {
        self.languages.first().map_or("", |l| l.code)
    }

    /// `speed` percent held in its range; 100 (its own) when it has none.
    pub fn clamp_speed(&self, speed: u16) -> u16 {
        match self.speed {
            Some((lo, hi)) => speed.clamp(lo, hi),
            None => 100,
        }
    }
}

/// What «Прослушать» says in `language` (empty or unknown: Russian).
pub fn sample(language: &str) -> &'static str {
    match language.split('-').next().unwrap_or("") {
        "en" => "Hi! This is how Navision sounds.",
        "uk" => "Привіт! Так звучить голос Navision.",
        "de" => "Hallo! So klingt die Stimme von Navision.",
        "fr" => "Bonjour ! Voici la voix de Navision.",
        "es" => "¡Hola! Así suena la voz de Navision.",
        "it" => "Ciao! Questa è la voce di Navision.",
        "ja" => "こんにちは！これが Navision の声です。",
        _ => "Привет! Так звучит голос Navision.",
    }
}

/// The name of a language in Russian, for a voice's line («русский»).
pub fn language_name(code: &str) -> &'static str {
    match code.split('-').next().unwrap_or("") {
        "ru" => "русский",
        "uk" => "украинский",
        "en" => "английский",
        "de" => "немецкий",
        "fr" => "французский",
        "es" => "испанский",
        "it" => "итальянский",
        "pt" => "португальский",
        "pl" => "польский",
        "ja" => "японский",
        "ko" => "корейский",
        "zh" => "китайский",
        "hi" => "хинди",
        "ar" => "арабский",
        "tr" => "турецкий",
        "vi" => "вьетнамский",
        "id" => "индонезийский",
        "bg" => "болгарский",
        _ => "",
    }
}

const SONIOX: Caps = Caps {
    provider: Provider::Soniox,
    name: "Soniox",
    tagline: "Свои голоса, 60+ языков",
    glyph: "S",
    colors: [0x8B7CF6, 0x5B3FD9],
    models: &[Model { id: "tts-rt-v2", label: "TTS RT v2", note: "Реальное время, 60+ языков", instructions: false }],
    languages: &[
        Language { code: "ru", short: "RU" },
        Language { code: "en", short: "EN" },
        Language { code: "uk", short: "UK" },
        Language { code: "de", short: "DE" },
        Language { code: "fr", short: "FR" },
        Language { code: "es", short: "ES" },
    ],
    speed: Some((70, 130)),
    live_voices: true,
    voices: &[
        FixedVoice { id: "Andrei", name: "Andrei", gender: "male", note: "", models: &[] },
        FixedVoice { id: "Adrian", name: "Adrian", gender: "male", note: "", models: &[] },
    ],
    cloning: Some(Cloning {
        max_ms: 20_000,
        min_ms: 5_000,
        script: "Сегодня я записываю образец своего голоса для Navision. Я говорю спокойно и чётко, как в обычном разговоре. Пусть мой компьютер отвечает мне знакомым голосом: читает письма, напоминает о встречах и рассказывает, что он сделал.",
    }),
    streams: true,
    key: KeyInfo { of: crate::wire::KeyOf::Soniox, site: "console.soniox.com", note: "Тот же ключ, что у «Голосового ввода»" },
    hint: "Интонацию задают теги в тексте: [warm], [whispering], [laughs]",
};

const OPENAI_NEW: &[&str] = &["gpt-4o-mini-tts"];

const OPENAI: Caps = Caps {
    provider: Provider::OpenAi,
    name: "OpenAI",
    tagline: "Манера речи по описанию",
    glyph: "O",
    colors: [0x3FD0A4, 0x0A8F6C],
    models: &[
        Model { id: "gpt-4o-mini-tts", label: "gpt-4o-mini-tts", note: "Выразительная, понимает манеру речи", instructions: true },
        Model { id: "tts-1-hd", label: "tts-1-hd", note: "Чистый звук, 9 голосов", instructions: false },
        Model { id: "tts-1", label: "tts-1", note: "Быстрая, 9 голосов", instructions: false },
    ],
    languages: &[],
    speed: Some((50, 200)),
    live_voices: false,
    voices: &[
        FixedVoice { id: "marin", name: "Marin", gender: "", note: "Рекомендуется", models: OPENAI_NEW },
        FixedVoice { id: "cedar", name: "Cedar", gender: "", note: "Рекомендуется", models: OPENAI_NEW },
        FixedVoice { id: "alloy", name: "Alloy", gender: "", note: "", models: &[] },
        FixedVoice { id: "ash", name: "Ash", gender: "", note: "", models: &[] },
        FixedVoice { id: "ballad", name: "Ballad", gender: "", note: "", models: OPENAI_NEW },
        FixedVoice { id: "coral", name: "Coral", gender: "", note: "", models: &[] },
        FixedVoice { id: "echo", name: "Echo", gender: "", note: "", models: &[] },
        FixedVoice { id: "fable", name: "Fable", gender: "", note: "", models: &[] },
        FixedVoice { id: "nova", name: "Nova", gender: "", note: "", models: &[] },
        FixedVoice { id: "onyx", name: "Onyx", gender: "", note: "", models: &[] },
        FixedVoice { id: "sage", name: "Sage", gender: "", note: "", models: &[] },
        FixedVoice { id: "shimmer", name: "Shimmer", gender: "", note: "", models: &[] },
        FixedVoice { id: "verse", name: "Verse", gender: "", note: "", models: OPENAI_NEW },
    ],
    cloning: None,
    streams: false,
    key: KeyInfo { of: crate::wire::KeyOf::OpenAi, site: "platform.openai.com/api-keys", note: "Подписка ChatGPT (вход в Codex) не даёт доступа к API речи — нужен ключ API" },
    hint: "",
};

const XAI: Caps = Caps {
    provider: Provider::Xai,
    name: "Grok",
    tagline: "Голоса xAI, 20 языков",
    glyph: "X",
    colors: [0x5C6578, 0x22262F],
    models: &[],
    languages: &[
        Language { code: "ru", short: "RU" },
        Language { code: "en", short: "EN" },
        Language { code: "de", short: "DE" },
        Language { code: "fr", short: "FR" },
        Language { code: "es-ES", short: "ES" },
        Language { code: "auto", short: "Авто" },
    ],
    speed: Some((70, 150)),
    live_voices: true,
    voices: &[
        FixedVoice { id: "eve", name: "Eve", gender: "", note: "", models: &[] },
        FixedVoice { id: "ara", name: "Ara", gender: "", note: "", models: &[] },
        FixedVoice { id: "rex", name: "Rex", gender: "", note: "", models: &[] },
        FixedVoice { id: "sal", name: "Sal", gender: "", note: "", models: &[] },
        FixedVoice { id: "leo", name: "Leo", gender: "", note: "", models: &[] },
    ],
    cloning: None,
    streams: true,
    key: KeyInfo { of: crate::wire::KeyOf::Xai, site: "console.x.ai", note: "" },
    hint: "Паузы и шёпот — теги в тексте: [pause], <whisper>…</whisper>",
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::KeyOf;

    #[test]
    fn providers_name_themselves_and_come_back_from_their_names() {
        for p in Provider::ALL {
            assert_eq!(Provider::parse(p.id()), Some(p));
            assert_eq!(p.caps().provider, p, "{p:?}: its own descriptor");
            assert_eq!(Provider::ALL[p.index()], p);
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{}\"", p.id()));
        }
        assert_eq!(Provider::parse("piper"), None);
    }

    #[test]
    fn each_descriptor_says_what_its_provider_really_offers() {
        let soniox = Provider::Soniox.caps();
        assert_eq!((soniox.default_model(), soniox.speed, soniox.streams), ("tts-rt-v2", Some((70, 130)), true));
        let cloning = soniox.cloning.expect("Soniox clones voices");
        assert!(cloning.max_ms <= 20_000 && cloning.min_ms < cloning.max_ms && !cloning.script.is_empty());
        assert_eq!((soniox.default_voice("ru"), soniox.default_voice("uk"), soniox.default_voice("en")), ("Andrei", "Bohdan", "Adrian"));
        assert_eq!(soniox.key.of, KeyOf::Soniox);

        let openai = Provider::OpenAi.caps();
        assert_eq!(openai.voices.len(), 13, "OpenAI's 13 voices");
        assert!(openai.voices.iter().any(|v| v.id == "marin") && openai.voices.iter().any(|v| v.id == "cedar"));
        let old = openai.voices.iter().filter(|v| v.models.is_empty()).count();
        assert_eq!(old, 9, "tts-1 and tts-1-hd read with 9 of them");
        assert!(openai.takes_instructions("") && openai.takes_instructions("gpt-4o-mini-tts"));
        assert!(!openai.takes_instructions("tts-1") && !openai.takes_instructions("tts-1-hd"));
        assert!(openai.languages.is_empty() && openai.cloning.is_none() && !openai.live_voices);

        let xai = Provider::Xai.caps();
        assert!(xai.models.is_empty() && xai.live_voices && xai.streams);
        assert_eq!(xai.voices.iter().map(|v| v.name).collect::<Vec<_>>(), ["Eve", "Ara", "Rex", "Sal", "Leo"]);
        assert_eq!((xai.clamp_speed(400), xai.clamp_speed(10)), (150, 70));
        assert_eq!(xai.default_language(), "ru");
    }

    #[test]
    fn samples_and_language_names_follow_the_language() {
        assert!(sample("ru").contains("Navision") && sample("").starts_with("Привет"));
        assert!(sample("en").starts_with("Hi") && sample("es-ES").contains("Hola"));
        assert_eq!((language_name("ru"), language_name("es-ES"), language_name("xx")), ("русский", "испанский", ""));
    }
}

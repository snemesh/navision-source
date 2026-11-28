// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A provider of NovaOS's voice as the service sees it: a [`Speaker`] that
//! also says what it offers ([`nova_voice::Caps`]), lists its voices,
//! checks its key with a real word, and — when it can — makes voices from
//! a recording ([`Cloner`]). Keys come through a [`KeySource`]: the keyring
//! for the real thing, a fixed one in tests.

use super::{Audio, Speaker};
use nova_voice::{Caps, ClonedVoice, KeyOf, Voice, VoiceInfo};
use std::{future::Future, path::Path, pin::Pin, time::Duration};

/// Work on the speech runtime that ends in a `T` or in words for the user.
pub type Pending<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// What [`VoiceProvider::verify`] reads: one short word, not played.
pub const VERIFY_WORD: &str = "Ок.";

/// Where a provider's key comes from.
pub trait KeySource: Send + Sync {
    /// The key, `None` when none is stored.
    fn key(&self) -> Pending<'_, Option<String>>;
}

/// How long a key read waits for the keyring. Why: a locked keyring asks
/// the user for its password in a dialog; a minute is time to notice it and
/// type, and a keyring that has said nothing for a minute (no dialog, no
/// answer: a hung gnome-keyring) will not. Reading a key is no work that
/// grows: one small secret. What it cuts: the dictation or speech that
/// needs the key, with «Связка ключей не ответила» — the user unlocks the
/// keyring and tries again; the `secret-tool` child is killed with it.
pub const KEY_WAIT: Duration = Duration::from_secs(60);

/// The key of `KeyOf` in the keyring; a locked keyring is waited for at
/// most [`KEY_WAIT`].
pub struct KeyringKey(pub KeyOf);

impl KeySource for KeyringKey {
    fn key(&self) -> Pending<'_, Option<String>> {
        let of = self.0;
        Box::pin(async move {
            match tokio::time::timeout(KEY_WAIT, crate::keyring::stored(of)).await {
                Ok(Ok(key)) => Ok(key),
                // No `secret-tool` at all: what to install, not "add a key".
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err(crate::keyring::KEYRING_SILENT.to_string()),
            }
        })
    }
}

/// What to do without a key of `caps`'s provider.
pub fn no_key(caps: &Caps) -> String {
    format!("Добавьте ключ {}: «Настройки → Голос → {} → Ключ»", caps.name, caps.name)
}

/// The stored key of `keys` (a blank one is none), or `missing`: what to
/// do without one.
pub async fn key_or(keys: &dyn KeySource, missing: impl FnOnce() -> String) -> Result<String, String> {
    keys.key().await?.filter(|k| !k.trim().is_empty()).ok_or_else(missing)
}

/// The stored key of `keys`, or what to do without one.
pub async fn needed_key(keys: &dyn KeySource, caps: &Caps) -> Result<String, String> {
    key_or(keys, || no_key(caps)).await
}

/// A provider.
pub trait VoiceProvider: Speaker {
    fn caps(&self) -> &'static Caps;

    /// The voices to pick from (for `voice`'s model).
    fn voices<'a>(&'a self, voice: &'a Voice) -> Pending<'a, Vec<VoiceInfo>>;

    /// Reads [`VERIFY_WORD`] with the stored key: fine once its sound comes.
    fn verify<'a>(&'a self, voice: &'a Voice) -> Pending<'a, ()> {
        // Opened inside the future: on the runtime that runs it.
        Box::pin(async move { heard(self.open(VERIFY_WORD, voice), self.caps().name).await })
    }

    /// Voice cloning, when the provider has it.
    fn cloner(&self) -> Option<&dyn Cloner> {
        None
    }
}

/// Fine once `audio` sends its first sound; its error if it fails first.
pub async fn heard(mut audio: Audio, who: &str) -> Result<(), String> {
    while let Some(chunk) = audio.chunks.recv().await {
        if !chunk?.is_empty() {
            return Ok(());
        }
    }
    Err(format!("{who} не прислал звука"))
}

/// Voices made from a recording of a person, kept by the provider (for
/// Soniox, in the key's project).
pub trait Cloner: Send + Sync {
    fn list(&self) -> Pending<'_, Vec<ClonedVoice>>;
    /// Uploads the recording at `path` as a new voice named `name`.
    fn create<'a>(&'a self, name: &'a str, path: &'a Path) -> Pending<'a, ClonedVoice>;
    /// Where the voice is in its making.
    fn status<'a>(&'a self, id: &'a str) -> Pending<'a, ClonedVoice>;
    fn delete<'a>(&'a self, id: &'a str) -> Pending<'a, ()>;
}

/// The voices of a descriptor (a provider without a list to ask for).
pub fn fixed_voices(caps: &Caps) -> Vec<VoiceInfo> {
    caps.voices
        .iter()
        .map(|v| VoiceInfo {
            id: v.id.into(),
            name: v.name.into(),
            gender: v.gender.into(),
            description: v.note.into(),
            languages: Vec::new(),
            models: v.models.iter().map(|m| m.to_string()).collect(),
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nova_voice::Provider;

    /// A fixed key (`None`: none stored).
    pub(crate) struct Fixed(pub Option<&'static str>);
    impl KeySource for Fixed {
        fn key(&self) -> Pending<'_, Option<String>> {
            let key = self.0.map(String::from);
            Box::pin(async move { Ok(key) })
        }
    }

    #[test]
    fn fixed_voices_carry_their_models_and_notes() {
        let voices = fixed_voices(Provider::OpenAi.caps());
        let marin = voices.iter().find(|v| v.id == "marin").unwrap();
        assert_eq!((marin.shown(), marin.description.as_str()), ("Marin", "Рекомендуется"));
        assert!(!marin.reads_with("tts-1") && marin.reads_with("gpt-4o-mini-tts"));
        assert_eq!(voices.iter().filter(|v| v.reads_with("tts-1")).count(), 9);
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert_eq!(rt.block_on(needed_key(&Fixed(None), Provider::Xai.caps())), Err(no_key(Provider::Xai.caps())));
        assert_eq!(rt.block_on(needed_key(&Fixed(Some(" ")), Provider::Xai.caps())), Err(no_key(Provider::Xai.caps())), "a blank key is none");
        assert_eq!(rt.block_on(needed_key(&Fixed(Some("k")), Provider::Xai.caps())), Ok("k".into()));
        assert!(no_key(Provider::OpenAi.caps()).contains("OpenAI"));
    }
}

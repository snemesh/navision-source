// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The voice page's jobs on the real providers: the voices of one, a check
//! of its key with a real word, and its cloned voices — listed, made and
//! deleted. Each runs on the service's runtime, ends within its time
//! and reports through its channel.

use crate::speech::{cloning, provider::{VoiceProvider, KEY_WAIT}, Providers};
use nova_voice::{Event, Provider, Voice};
use std::{future::Future, path::PathBuf, sync::mpsc, sync::Arc, time::Duration};

/// How long the provider may take over a list or a check once it has its
/// key: a short answer over the network, whose every step the HTTP client
/// bounds itself; this cuts only an exchange that keeps trickling.
const ANSWER: Duration = Duration::from_secs(30);

/// How long a list or a check may take: the job reads its key first, and a
/// locked keyring is waited for up to [`KEY_WAIT`] while the user types its
/// password (it then says so itself), so the provider's [`ANSWER`] comes on
/// top of that. Cut by this, the page says who did not answer and for how
/// long; the user tries again.
const WAIT: Duration = Duration::from_secs(KEY_WAIT.as_secs() + ANSWER.as_secs());

/// `work` of the provider called `name`, or that it did not answer in [`WAIT`].
async fn within(name: &str, work: impl Future<Output = Result<Event, String>>) -> Result<Event, String> {
    tokio::time::timeout(WAIT, work).await.unwrap_or_else(|_| Err(format!("{name} не ответил за {} секунд", WAIT.as_secs())))
}

/// Runs `work` for `provider` within [`WAIT`]: its event, or `failed`.
fn run<F>(providers: &Providers, provider: Provider, events: mpsc::Sender<Event>, work: impl FnOnce(Arc<dyn VoiceProvider>) -> F + Send + 'static)
where
    F: Future<Output = Result<Event, String>> + Send,
{
    let Some(adapter) = providers.get(provider).cloned() else {
        let _ = events.send(Event::Failed(format!("{} не подключён в этой сборке", provider.caps().name)));
        return;
    };
    let failed = events.clone();
    crate::rt::spawn_or_fail(&failed, async move {
        let result = within(provider.caps().name, work(adapter)).await;
        let _ = events.send(result.unwrap_or_else(Event::Failed));
    });
}

/// The voices of `voice`'s provider.
pub fn voices(providers: &Providers, voice: Voice, events: mpsc::Sender<Event>) {
    run(providers, voice.provider, events, move |a| async move { a.voices(&voice).await.map(Event::Voices) });
}

/// A word read with `voice` and its stored key, not played.
pub fn verify(providers: &Providers, voice: Voice, events: mpsc::Sender<Event>) {
    run(providers, voice.provider, events, move |a| async move { a.verify(&voice).await.map(|()| Event::Verified) });
}

const NO_CLONING: &str = "Этот голос не умеет делать голоса по записи";

pub fn clones(providers: &Providers, provider: Provider, events: mpsc::Sender<Event>) {
    run(providers, provider, events, move |a| async move { a.cloner().ok_or(NO_CLONING)?.list().await.map(Event::Clones) });
}

pub fn unclone(providers: &Providers, provider: Provider, voice: String, events: mpsc::Sender<Event>) {
    run(providers, provider, events, move |a| async move { a.cloner().ok_or(NO_CLONING)?.delete(&voice).await.map(|()| Event::Done) });
}

/// Uploads a recording and follows the voice until it is made (minutes,
/// not [`WAIT`]: [`cloning::Backoff`] bounds it).
pub fn clone_voice(providers: &Providers, provider: Provider, name: String, path: String, events: mpsc::Sender<Event>) {
    let Some(adapter) = providers.get(provider).cloned() else {
        let _ = events.send(Event::Failed(format!("{} не подключён в этой сборке", provider.caps().name)));
        return;
    };
    let failed = events.clone();
    crate::rt::spawn_or_fail(&failed, async move {
        match adapter.cloner() {
            Some(cloner) => cloning::clone(cloner, &name, &PathBuf::from(path), &events, cloning::Backoff::LIVE).await,
            None => {
                let _ = events.send(Event::Failed(NO_CLONING.into()));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job reads the key first, and a locked keyring is waited for up to
    /// [`KEY_WAIT`] (the user types its password): a job whose key came
    /// late, but in that time, is not cut as «the provider did not answer».
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_keyring_unlocked_late_does_not_fail_the_job() {
        let late = async {
            tokio::time::sleep(KEY_WAIT - Duration::from_secs(5)).await;
            Ok(Event::Verified)
        };
        assert_eq!(within("xAI", late).await, Ok(Event::Verified));
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_provider_that_never_answers_is_named_with_the_time_waited() {
        let never = std::future::pending::<Result<Event, String>>();
        assert_eq!(within("xAI", never).await, Err(format!("xAI не ответил за {} секунд", WAIT.as_secs())));
    }
}

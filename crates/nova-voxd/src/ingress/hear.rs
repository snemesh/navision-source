// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's frames into an engine: kept while the engine connects
//! (bounded as the microphone's are, [`PREBUFFER_LIMIT`]), then sent as
//! they come; a gap — said by the client, or a frame missing from the
//! numbering — closes the phrase being heard (`finalize`), and so does a
//! pause in the sound when the session asks for it. Stop sends what came
//! before it and waits for the last words; Cancel returns at once.

use super::{frames::{check, Ingress, Order, Place}, Control, OVERFLOW};
use crate::activity::Activity;
use crate::engine::{FINALIZE_WAIT, LONGEST, PREBUFFER_LIMIT};
use crate::keyring::KEYRING_SILENT;
use crate::level::{pcm_level, LevelGate, PauseDetector};
use crate::rt::emit;
use crate::stt::{Stream, BYTES_PER_SEC};
use crate::words::Words;
use nova_voice::{Event, SessionOptions};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use tokio::{
    sync::{mpsc::Receiver, watch},
    time::Instant,
};

/// What came while the engine connected.
enum Early {
    Sound(Vec<u8>),
    Gap,
}

/// The session's sound on its way to the engine.
struct Feed<'a> {
    stream: Box<dyn Stream>,
    tx: &'a mpsc::Sender<Event>,
    order: Order,
    pause: PauseDetector,
    opts: &'a SessionOptions,
    levels: LevelGate,
    activity: Option<Activity>,
    /// Sound went since the phrase was last closed.
    fresh: bool,
}

impl Feed<'_> {
    async fn sound(&mut self, pcm: &[u8]) -> Result<(), String> {
        let now = Instant::now();
        if let Some(level) = self.levels.feed(pcm_level(pcm), now) {
            emit(self.tx, Event::Level(level));
        }
        if let Some(voice) = self.activity.as_mut().and_then(|a| a.feed(pcm)) {
            emit(self.tx, Event::Voice(voice));
        }
        self.stream.audio(pcm).await?;
        self.fresh = true;
        if self.pause.on_chunk(pcm, now) {
            self.fresh = false;
            self.stream.finalize().await?;
            tracing::debug!("vox: the client's sound paused, phrase closed");
        }
        Ok(())
    }

    /// The phrase heard so far ends here: nothing after it joins it.
    async fn gap(&mut self) -> Result<(), String> {
        self.pause = PauseDetector::new(self.opts.pause_after, self.opts.quiet_peak);
        if std::mem::take(&mut self.fresh) {
            self.stream.finalize().await?;
            tracing::info!("vox: a gap in the client's sound, phrase closed");
        }
        Ok(())
    }

    async fn take(&mut self, ingress: Ingress) -> Result<(), String> {
        match ingress {
            Ingress::Gap { seq } => {
                self.order.gap(seq);
                self.gap().await
            }
            Ingress::Audio { seq, pcm } => {
                check(&pcm)?;
                match self.order.audio(seq) {
                    Place::Next => {}
                    Place::AfterGap => self.gap().await?,
                    Place::Late => {
                        tracing::debug!(seq, "vox: a late frame of the client's sound, dropped");
                        return Ok(());
                    }
                }
                self.sound(&pcm).await
            }
        }
    }
}

/// Reads frames while `connect` opens the engine, then hears them until
/// Stop has its last words, Cancel, or an error.
pub(super) async fn hear<F>(
    control: &mut watch::Receiver<Control>,
    inbox: &mut Receiver<Ingress>,
    tx: &mpsc::Sender<Event>,
    connect: F,
    key_read: &AtomicBool,
    opts: &SessionOptions,
    mut words: Words<'_>,
) -> Result<(), String>
where
    F: std::future::Future<Output = Result<Box<dyn Stream>, String>>,
{
    let mut early = Vec::new();
    let (mut held, mut stopped) = (0usize, false);
    tokio::pin!(connect);
    let stream = loop {
        tokio::select! {
            stream = &mut connect => break stream?,
            changed = control.changed() => {
                match (changed, *control.borrow()) {
                    (Err(_), _) | (_, Control::Cancel) => return Ok(()),
                    (_, Control::Overflow) => return Err(OVERFLOW.into()),
                    (_, Control::Stop) => stopped = true,
                    (_, Control::Record) => {}
                }
            }
            ingress = inbox.recv(), if !stopped => match ingress {
                None => return Ok(()),
                Some(Ingress::Audio { pcm, seq }) => {
                    check(&pcm)?;
                    held += pcm.len();
                    early.push((seq, Early::Sound(pcm)));
                    if held > PREBUFFER_LIMIT {
                        let seconds = PREBUFFER_LIMIT / BYTES_PER_SEC;
                        if !key_read.load(Ordering::Relaxed) {
                            tracing::warn!(seconds, "vox: no key from the keyring within the client's buffered sound");
                            return Err(KEYRING_SILENT.into());
                        }
                        tracing::warn!(seconds, who = words.who, "vox: no connection within the client's buffered sound");
                        return Err(format!("{} не ответил: проверьте сеть", words.who));
                    }
                }
                Some(Ingress::Gap { seq }) => early.push((seq, Early::Gap)),
            }
        }
    };
    if *control.borrow() == Control::Cancel {
        return Ok(());
    }
    let activity = opts.utterances.then(Activity::default);
    let levels = if opts.utterances { LevelGate::talk() } else { LevelGate::dictation() };
    let pause = PauseDetector::new(opts.pause_after, opts.quiet_peak);
    let mut feed = Feed { stream, tx, order: Order::default(), pause, opts, levels, activity, fresh: false };
    emit(tx, Event::Recording);
    for (seq, piece) in early {
        feed.take(match piece {
            Early::Sound(pcm) => Ingress::Audio { seq, pcm },
            Early::Gap => Ingress::Gap { seq },
        })
        .await?;
    }
    let mut finalizing = false;
    // A conversation runs until its client ends it; a dictation, at most [`LONGEST`].
    let mut deadline = (!opts.utterances).then(|| Instant::now() + LONGEST);
    let mut keepalive = crate::engine::keepalive_every(opts);
    loop {
        if stopped && !finalizing {
            // What came before Stop is heard too.
            while let Ok(ingress) = inbox.try_recv() {
                feed.take(ingress).await?;
            }
            feed.stream.finish().await?;
            emit(tx, Event::Finalizing);
            finalizing = true;
            deadline = Some(Instant::now() + FINALIZE_WAIT);
        }
        tokio::select! {
            biased;
            changed = control.changed(), if !finalizing => {
                match (changed, *control.borrow()) {
                    (Err(_), _) | (_, Control::Cancel) => return Ok(()),
                    (_, Control::Overflow) => return Err(OVERFLOW.into()),
                    (_, Control::Stop) => stopped = true,
                    (_, Control::Record) => {}
                }
            }
            _ = async { tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)).await }, if deadline.is_some() => {
                let who = words.who;
                let why = if finalizing { format!("{who} не прислал последние слова за 2 минуты") } else { "Диктовка шла дольше 5 часов и остановлена".into() };
                return Err(why);
            }
            _ = keepalive.tick(), if !finalizing => feed.stream.keepalive().await?,
            said = feed.stream.next() => {
                if words.told(tx, &said?, finalizing)? {
                    return Ok(());
                }
            }
            ingress = inbox.recv(), if !finalizing => match ingress {
                Some(ingress) => feed.take(ingress).await?,
                // The handle is gone: cancelled.
                None => return Ok(()),
            },
        }
    }
}

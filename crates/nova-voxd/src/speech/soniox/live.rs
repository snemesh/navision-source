// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Checks against the real Soniox with the key in the keyring, run by hand
//! (`--ignored`): never played, written to WAV files. A voice cloned here is
//! made from Soniox's own built-in voice reading the sample text — no
//! person's voice — and deleted right after, whatever happened.
//!
//! `cargo test -p nova-voxd -- --ignored clones_a_synthetic_voice --nocapture`

use super::*;
use crate::speech::{cloning, provider::KeyringKey, wav};
use nova_voice::{CloneStatus, ClonedVoice, Event, KeyOf};
use std::{path::Path, time::Instant};

/// All the audio of `audio`, raw.
async fn whole(mut audio: Audio) -> Result<Vec<u8>, String> {
    let mut pcm = Vec::new();
    while let Some(chunk) = audio.chunks.recv().await {
        pcm.extend(chunk?);
    }
    Ok(pcm)
}

/// `pcm` (24 kHz mono s16le) as a WAV file at `path`.
fn save(path: &Path, pcm: &[u8]) {
    let mut file = wav::wav_header(PCM, false);
    let len = pcm.len() as u32;
    file[4..8].copy_from_slice(&(36 + len).to_le_bytes());
    file[40..44].copy_from_slice(&len.to_le_bytes());
    file.extend_from_slice(pcm);
    std::fs::write(path, file).unwrap();
}

fn seconds(pcm: &[u8]) -> f64 {
    pcm.len() as f64 / (2.0 * f64::from(frame::RATE))
}

/// Uploads `sample` as a voice, follows it, reads a phrase with it into
/// `out`; the voice made (to delete) and how it went.
async fn made_and_read(soniox: &Soniox, rest: &clone::Rest, sample: &Path, out: &Path, made: &mut Option<ClonedVoice>) -> Result<(), String> {
    let name = format!("nova-check-synthetic-{}", std::process::id());
    let (tx, rx) = std::sync::mpsc::channel();
    let started = Instant::now();
    cloning::clone(rest, &name, sample, &tx, cloning::Backoff::LIVE).await;
    let events: Vec<Event> = rx.try_iter().collect();
    *made = events.iter().rev().find_map(|e| match e {
        Event::Cloned(v) | Event::Cloning(v) => Some(v.clone()),
        _ => None,
    });
    println!("clone events in {:?}: {:?}", started.elapsed(), events.iter().map(|e| format!("{e:?}").chars().take(100).collect::<String>()).collect::<Vec<_>>());
    let voice = made.clone().ok_or("Soniox made no voice")?;
    if !rest.list().await?.iter().any(|v| v.id == voice.id) {
        return Err("the new voice is not listed".into());
    }
    if voice.status != CloneStatus::Ready {
        return Err(format!("not ready: {voice:?}"));
    }
    let started = Instant::now();
    let pcm = whole(soniox.open("Проверка клонированного голоса NovaOS.", &Voice { voice: voice.id.clone(), language: "ru".into(), ..Default::default() })).await?;
    save(out, &pcm);
    println!("the cloned voice read {:.2} s in {:?} → {}", seconds(&pcm), started.elapsed(), out.display());
    Ok(())
}

#[tokio::test]
#[ignore = "needs the network and a Soniox key in the keyring; makes and deletes a voice"]
async fn clones_a_synthetic_voice() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let key: Arc<dyn KeySource> = Arc::new(KeyringKey(KeyOf::Soniox));
    let soniox = Soniox::new(key.clone(), URL, API);
    let rest = clone::Rest::new(key, API);
    let dir = std::env::var_os("NOVA_SONIOX_DIR").map_or_else(std::env::temp_dir, std::path::PathBuf::from);

    // The sample: Soniox's own voice reading the text a person would read.
    let script = Provider::Soniox.caps().cloning.unwrap().script;
    let started = Instant::now();
    let pcm = whole(soniox.open(script, &Voice { voice: "Andrei".into(), language: "ru".into(), ..Default::default() })).await.expect("the sample is read");
    let sample = dir.join("nova-soniox-synthetic-sample.wav");
    save(&sample, &pcm);
    println!("synthetic sample: {:.2} s, made in {:?}", seconds(&pcm), started.elapsed());

    let before = rest.list().await.expect("the voices are listed");
    let mut made = None;
    let result = made_and_read(&soniox, &rest, &sample, &dir.join("nova-soniox-cloned-voice.wav"), &mut made).await;
    // Deleted whatever happened.
    if let Some(voice) = made {
        println!("deleted the test voice: {:?}", rest.delete(&voice.id).await);
    }
    let after = rest.list().await.expect("the voices are listed");
    assert_eq!(after.len(), before.len(), "the test voice is gone again");
    result.unwrap();
}

/// What Soniox says of where each character is in the audio
/// (`return_timestamps`), raw: the shape `frame::read` takes.
///
/// `cargo test -p nova-voxd -- --ignored says_where_each_character_sounds --nocapture`
#[tokio::test]
#[ignore = "needs the network and a Soniox key in the keyring"]
async fn says_where_each_character_sounds() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};
    let _ = rustls::crypto::ring::default_provider().install_default();
    // `NOVA_SONIOX_KEY_FILE`: where the key is when the test's own shell cannot reach the keyring.
    let key = match std::env::var_os("NOVA_SONIOX_KEY_FILE") {
        Some(file) => std::fs::read_to_string(file).unwrap_or_default(),
        None => {
            let lookup = ["lookup", "application", "nova-vox", "provider", "soniox"];
            let out = std::process::Command::new("secret-tool").args(lookup).output().expect("secret-tool");
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
    };
    let key = key.trim().to_string();
    assert!(!key.is_empty(), "a Soniox key in the keyring");
    let mut request = URL.into_client_request().unwrap();
    request.headers_mut().insert("Authorization", format!("Bearer {}", key.trim()).parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.expect("connected");
    let mut config: serde_json::Value = serde_json::from_str(&frame::config("s1", &Voice { language: "ru".into(), ..Default::default() }, "Привет")).unwrap();
    config["return_timestamps"] = serde_json::json!(true);
    socket.send(Message::text(config.to_string())).await.unwrap();
    socket.send(Message::text(frame::text("s1", "Задача номер 12 закончила работу. Исправления влиты, а установка", false))).await.unwrap();
    socket.send(Message::text(frame::text("s1", " ждёт вашего решения: 3,5 ГБ.", true))).await.unwrap();
    let (mut bytes, mut frames) = (0usize, 0);
    while let Some(Ok(message)) = socket.next().await {
        let Message::Text(text) = message else { continue };
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        if let Some(audio) = value.get("audio").and_then(|a| a.as_str()) {
            use base64::Engine as _;
            let n = base64::engine::general_purpose::STANDARD.decode(audio).map_or(0, |b| b.len());
            bytes += n;
            value["audio"] = serde_json::json!(format!("<{n} bytes, {:.3} s so far>", bytes as f64 / (2.0 * f64::from(frame::RATE))));
        }
        frames += 1;
        println!("{value}");
        if value.get("terminated").is_some() {
            break;
        }
    }
    println!("{frames} frames, {:.3} s of audio", bytes as f64 / (2.0 * f64::from(frame::RATE)));
}

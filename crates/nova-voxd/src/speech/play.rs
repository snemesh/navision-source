// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Playing raw audio: a [`Player`] opens a [`Playback`] for a format; the
//! samples are written into it as they come and it is done when the sound
//! has been heard. The real player is PipeWire's `pw-play` reading a pipe;
//! dropping the playback kills it, which silences the speech at once. While
//! a conversation's echo canceller wants the voice through its own sink
//! ([`crate::echo::SpeechTarget`]), each piece plays there.

use super::Pcm;
use std::{future::Future, pin::Pin, process::Stdio};
use tokio::io::AsyncWrite;

/// One piece being played.
pub struct Playback {
    /// Where the samples go; closing it (dropping it) ends the piece.
    pub input: Box<dyn AsyncWrite + Send + Unpin>,
    /// Resolves once everything written has been played.
    pub done: Pin<Box<dyn Future<Output = Result<(), String>> + Send>>,
}

pub trait Player: Send + Sync {
    fn open(&self, pcm: Pcm) -> Result<Playback, String>;
}

/// A program that plays raw s16le from its stdin.
pub struct Command {
    argv: Box<dyn Fn(Pcm) -> Vec<String> + Send + Sync>,
}

impl Command {
    /// `pw-play --raw` (pw-cat's playback), the system's PipeWire client,
    /// into the default output or the canceller's sink of `target`.
    pub fn pw_play(target: crate::echo::SpeechTarget) -> Self {
        Self::new(move |pcm| {
            let mut argv = vec![
                "pw-play".into(),
                "--raw".into(),
                format!("--rate={}", pcm.rate),
                format!("--channels={}", pcm.channels),
                "--format=s16".into(),
                "--media-role=Communication".into(),
                "--latency=60ms".into(),
                // Ducking leaves the speech itself alone.
                format!("--properties={{ \"{}\": \"1\" }}", crate::duck::pipewire::SPEECH_PROP),
            ];
            if let Some(sink) = target.get() {
                argv.push(format!("--target={sink}"));
            }
            argv.push("-".into());
            argv
        })
    }

    pub fn new(argv: impl Fn(Pcm) -> Vec<String> + Send + Sync + 'static) -> Self {
        Self { argv: Box::new(argv) }
    }
}

impl Player for Command {
    fn open(&self, pcm: Pcm) -> Result<Playback, String> {
        let argv = (self.argv)(pcm);
        let mut command = tokio::process::Command::new(&argv[0]);
        command.args(&argv[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
        nova_child::bind_to_parent(command.as_std_mut(), libc::SIGKILL);
        let mut child = command.spawn().map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                format!("Не найден {}: установите pipewire-bin", argv[0])
            } else {
                format!("Не удалось запустить {}", argv[0])
            }
        })?;
        let input = child.stdin.take().ok_or("Нет канала к проигрывателю")?;
        let name = argv[0].clone();
        let done = Box::pin(async move {
            // Why it failed (its exit code or the signal) goes with the
            // reason: the journal's line of the piece carries it.
            match child.wait().await {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(format!("{name} не смог проиграть звук ({status}): проверьте PipeWire")),
                Err(err) => Err(format!("{name}: не удалось дождаться проигрывателя ({err})")),
            }
        });
        Ok(Playback { input: Box::new(input), done })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn the_samples_reach_the_program_and_its_end_is_the_end_of_the_sound() {
        let out = std::env::temp_dir().join(format!("nova-voxd-play-{}.raw", std::process::id()));
        let path = out.display().to_string();
        let player = Command::new(move |pcm| vec!["sh".into(), "-c".into(), format!("echo {} > {path}.fmt; cat > {path}", pcm.rate)]);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut playback = player.open(Pcm { rate: 22_050, channels: 1 }).unwrap();
            playback.input.write_all(&[1, 0, 2, 0]).await.unwrap();
            drop(playback.input);
            playback.done.await.unwrap();
        });
        assert_eq!(std::fs::read(&out).unwrap(), [1, 0, 2, 0]);
        assert_eq!(std::fs::read_to_string(format!("{}.fmt", out.display())).unwrap().trim(), "22050");
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_file(format!("{}.fmt", out.display()));
        let pw = (Command::pw_play(crate::echo::SpeechTarget::default()).argv)(Pcm { rate: 24_000, channels: 1 });
        assert_eq!(&pw[..5], ["pw-play", "--raw", "--rate=24000", "--channels=1", "--format=s16"]);
        assert!(!pw.iter().any(|a| a.starts_with("--target")), "the default output: {pw:?}");
        assert!(pw.contains(&r#"--properties={ "nova.speech": "1" }"#.to_string()), "marked as speech: {pw:?}");
        assert_eq!(pw.last().map(String::as_str), Some("-"));
        // A player that fails says how.
        let failing = Command::new(|_| vec!["sh".into(), "-c".into(), "exit 3".into()]);
        let failed = runtime.block_on(async {
            let playback = failing.open(Pcm { rate: 24_000, channels: 1 }).unwrap();
            drop(playback.input);
            playback.done.await
        });
        assert!(failed.as_ref().is_err_and(|e| e.contains("exit status: 3")), "{failed:?}");
        assert!(Command::new(|_| vec![crate::missing::path("pw-play").display().to_string()]).open(Pcm { rate: 1, channels: 1 }).is_err_and(|e| e.contains("Не найден")));
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A voice sample for cloning, and playing a file back: the page of
//! Settings → Голос records the user reading a text aloud into a WAV file
//! (the transport's sample microphone, 48 kHz mono), with the level as it
//! goes, until `stop` or its longest; then it may play the take — or a file
//! the user picked — before it is sent off. Each runs as a task on the
//! service's runtime ([`crate::rt`]) and ends by itself; dropping its handle stops it.

use crate::serve::Recording;
use crate::speech::{wav, Pcm};
use nova_voice::Event;
use std::{
    io::{Seek, SeekFrom, Write},
    path::PathBuf,
    process::Stdio,
    sync::{mpsc, Arc},
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command, sync::Notify};

/// The sample's rate.
pub const RATE: u32 = 48_000;
const PCM: Pcm = Pcm { rate: RATE, channels: 1 };
/// A level is told for each this much of sound.
const LEVEL_EVERY: Duration = Duration::from_millis(80);

/// A running sample or playback; [`Recording::stop`] ends it.
pub struct Job {
    stop: Arc<Notify>,
}

impl Recording for Job {
    fn stop(&self) {
        self.stop.notify_one();
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.notify_one();
    }
}

/// Records `capture`'s sound into `path` for at most `most`: `level`s,
/// then `recorded` with its length (or `failed`).
pub fn record(capture: Command, path: PathBuf, most: Duration, events: mpsc::Sender<Event>) -> Job {
    let stop = Arc::new(Notify::new());
    let job = Job { stop: stop.clone() };
    let failed = events.clone();
    crate::rt::spawn_or_fail(&failed, async move {
        let end = match take(capture, &path, most, &stop, &events).await {
            Ok(ms) => Event::Recorded { ms },
            Err(why) => {
                let _ = std::fs::remove_file(&path);
                Event::Failed(why)
            }
        };
        let _ = events.send(end);
    });
    job
}

async fn take(mut capture: Command, path: &PathBuf, most: Duration, stop: &Notify, events: &mpsc::Sender<Event>) -> Result<u64, String> {
    capture.stdout(Stdio::piped()).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    nova_child::bind_to_parent(capture.as_std_mut(), libc::SIGKILL);
    let mut child = capture.spawn().map_err(|_| "Не найден pw-record: установите pipewire-bin".to_string())?;
    let mut out = child.stdout.take().ok_or("Нет звука от микрофона")?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut file = std::fs::File::create(path).map_err(|_| "Не удалось сохранить запись".to_string())?;
    file.write_all(&wav::wav_header(PCM, false)).map_err(|_| "Не удалось сохранить запись".to_string())?;
    let per_level = (RATE as usize * 2) * LEVEL_EVERY.as_millis() as usize / 1000;
    let (mut bytes, mut pending) = (0usize, Vec::with_capacity(per_level));
    let most_bytes = (RATE as u128 * 2 * most.as_millis() / 1000) as usize;
    let mut buffer = vec![0u8; 16 << 10];
    // An odd byte at the end of a read: the first half of the next sample.
    let mut held = 0;
    let deadline = tokio::time::Instant::now() + most + Duration::from_millis(500);
    loop {
        tokio::select! {
            () = stop.notified() => break,
            () = tokio::time::sleep_until(deadline) => break,
            n = out.read(&mut buffer[held..]) => {
                let n = n.map_err(|_| "Микрофон перестал отвечать".to_string())?;
                if n == 0 {
                    break;
                }
                let have = held + n;
                let n = have.min(most_bytes - bytes) & !1;
                file.write_all(&buffer[..n]).map_err(|_| "Не удалось сохранить запись".to_string())?;
                bytes += n;
                pending.extend_from_slice(&buffer[..n]);
                held = crate::mic::carry(&mut buffer, have);
                if pending.len() >= per_level {
                    let _ = events.send(Event::Level(crate::level::pcm_level(&pending)));
                    pending.clear();
                }
                if bytes >= most_bytes {
                    break;
                }
            }
        }
    }
    drop(child);
    if bytes == 0 {
        return Err("Микрофон не дал звука: проверьте, что он подключён".into());
    }
    // The sizes the header left open.
    let len = bytes as u32;
    file.seek(SeekFrom::Start(4)).and_then(|_| file.write_all(&(36 + len).to_le_bytes())).map_err(|_| "Не удалось сохранить запись".to_string())?;
    file.seek(SeekFrom::Start(40)).and_then(|_| file.write_all(&len.to_le_bytes())).map_err(|_| "Не удалось сохранить запись".to_string())?;
    Ok(bytes as u64 * 1000 / (RATE as u64 * 2))
}

/// Plays a file with `player`: `speaking`, then `spoken` (or `failed`);
/// stopped, it says nothing more.
pub fn play(mut player: Command, events: mpsc::Sender<Event>) -> Job {
    let stop = Arc::new(Notify::new());
    let job = Job { stop: stop.clone() };
    player.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    nova_child::bind_to_parent(player.as_std_mut(), libc::SIGKILL);
    let failed = events.clone();
    crate::rt::spawn_or_fail(&failed, async move {
        let mut child = match player.spawn() {
            Ok(child) => child,
            Err(_) => {
                let _ = events.send(Event::Failed("Не найден pw-play: установите pipewire-bin".into()));
                return;
            }
        };
        let _ = events.send(Event::Speaking);
        tokio::select! {
            () = stop.notified() => {}
            status = child.wait() => {
                let _ = events.send(if status.is_ok_and(|s| s.success()) { Event::Spoken } else { Event::Failed("Не удалось проиграть запись".into()) });
            }
        }
    });
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn until_end(rx: &mpsc::Receiver<Event>) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(e) = rx.recv_timeout(Duration::from_secs(10)) {
            let end = e.ends_job();
            out.push(e);
            if end {
                break;
            }
        }
        out
    }

    fn shell(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    #[test]
    fn a_sample_is_written_as_wav_with_levels_and_its_length() {
        let path = std::env::temp_dir().join(format!("nova-voxd-sample-{}.wav", std::process::id()));
        let (tx, rx) = mpsc::channel();
        // One second of a loud square wave, then the program waits.
        let script = "printf '\\377\\177\\001\\200%.0s' $(seq 24000); exec sleep 30";
        let job = record(shell(script), path.clone(), Duration::from_secs(20), tx);
        std::thread::sleep(Duration::from_millis(700));
        job.stop();
        let events = until_end(&rx);
        let Some(Event::Recorded { ms }) = events.last() else { panic!("{events:?}") };
        assert!((900..=1100).contains(ms), "{ms} ms");
        assert!(events.iter().any(|e| matches!(e, Event::Level(l) if *l > 0.5)), "loud levels: {events:?}");
        let file = std::fs::read(&path).unwrap();
        let mut decoder = wav::Decoder::new(PCM);
        let samples = decoder.feed(&file).unwrap();
        assert_eq!((decoder.format(), samples.len() as u64), (Some(PCM), *ms * 96));
        assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()) as usize, file.len() - 44, "sizes filled in");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_sample_stops_at_its_longest_and_a_silent_microphone_fails() {
        let path = std::env::temp_dir().join(format!("nova-voxd-sample-long-{}.wav", std::process::id()));
        let (tx, rx) = mpsc::channel();
        let _job = record(shell("cat /dev/zero"), path.clone(), Duration::from_millis(300), tx);
        let events = until_end(&rx);
        assert_eq!(events.last(), Some(&Event::Recorded { ms: 300 }));
        let (tx, rx) = mpsc::channel();
        let _job = record(shell("exit 0"), path.clone(), Duration::from_secs(5), tx);
        assert!(matches!(until_end(&rx).last(), Some(Event::Failed(why)) if why.contains("Микрофон")));
        assert!(!path.exists(), "a failed take leaves no file");
        let (tx, rx) = mpsc::channel();
        let _job = record(Command::new(crate::missing::path("pw-record")), path, Duration::from_secs(5), tx);
        assert!(matches!(until_end(&rx).last(), Some(Event::Failed(why)) if why.contains("pw-record")));
    }

    /// A sample split across two reads keeps its halves together: a byte
    /// dropped would shift all that follows into noise.
    #[test]
    fn a_sample_split_between_reads_is_kept_whole() {
        let path = std::env::temp_dir().join(format!("nova-voxd-sample-odd-{}.wav", std::process::id()));
        let (tx, rx) = mpsc::channel();
        // Its end is the take's end: nothing to wait for by the clock.
        let _job = record(shell("printf '\\001'; sleep 0.2; printf '\\000\\002\\000'"), path.clone(), Duration::from_secs(20), tx);
        until_end(&rx);
        let file = std::fs::read(&path).unwrap();
        let samples = wav::Decoder::new(PCM).feed(&file).unwrap();
        assert_eq!(samples, [1, 0, 2, 0]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_file_plays_to_its_end_or_is_stopped_quietly() {
        let (tx, rx) = mpsc::channel();
        let _job = play(shell("exit 0"), tx);
        assert_eq!(until_end(&rx), [Event::Speaking, Event::Spoken]);
        let (tx, rx) = mpsc::channel();
        let _job = play(shell("exit 3"), tx);
        assert!(matches!(until_end(&rx).last(), Some(Event::Failed(_))));
        let (tx, rx) = mpsc::channel();
        let job = play(shell("exec sleep 30"), tx);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Event::Speaking));
        drop(job);
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "stopped: nothing more");
    }
}

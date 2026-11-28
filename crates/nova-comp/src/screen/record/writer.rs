// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The thread that writes a recording: it scales each captured frame
//! down, cuts out the part that changed, encodes it as a PNG and writes
//! it with its line in `frames.jsonl` — everything the compositor's main
//! thread must not do. It takes frames from a short queue (the main
//! thread drops a frame rather than wait when it is full) and ends once
//! the queue is closed and empty, writing `recording.json` and telling
//! the main thread.

use super::frame::{changed_box, fit, scaled_rgb};
use nova_ipc::Recorded;
use nova_record::{index, Entry};
use smithay::reexports::calloop::channel::Sender;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc, Mutex,
    },
};

/// Frames waiting for the writer at most; one more is being written.
pub const QUEUE: usize = 2;

/// A captured frame for the writer.
pub struct Shot {
    /// Milliseconds from the start of the recording.
    pub t: u64,
    pub size: (u32, u32),
    /// Tightly packed RGBA rows.
    pub rgba: Vec<u8>,
    /// What changed since the frame before, `x, y, w, h` in its pixels.
    pub damage: Vec<(i32, i32, i32, i32)>,
    pub whole: bool,
}

/// What the main thread and the writer share.
#[derive(Default)]
pub struct Shared {
    /// Bytes of PNGs written so far.
    pub bytes: AtomicU64,
    /// Set before the queue is closed: how the recording ended.
    pub ending: Mutex<Ending>,
}

#[derive(Default, Clone)]
pub struct Ending {
    pub stopped: Option<String>,
    pub dropped: u64,
    pub duration_ms: u64,
}

/// What the writer tells the main thread.
pub enum Note {
    /// Writing failed: the recording should stop.
    Failed(u64, String),
    /// Everything is written.
    Finished(Recorded),
}

/// Start the writer of recording `id` into `dir`, frames scaled to
/// `max_size`. Closing the returned queue ends it.
pub fn spawn(id: u64, dir: PathBuf, max_size: u32, shared: Arc<Shared>, notes: Sender<Note>) -> std::io::Result<SyncSender<Shot>> {
    let (jobs, queue) = sync_channel(QUEUE);
    nova_panic::spawn("nova-record", move || run(id, &dir, max_size, &shared, &queue, &notes))?;
    Ok(jobs)
}

fn run(id: u64, dir: &Path, max_size: u32, shared: &Shared, queue: &Receiver<Shot>, notes: &Sender<Note>) {
    let mut w = Writer::open(dir, max_size, shared);
    if let Err(why) = &w.index {
        let _ = notes.send(Note::Failed(id, why.clone()));
    }
    let mut told = false;
    for shot in queue.iter() {
        if let Err(why) = w.write(shot) {
            tracing::warn!(%why, dir = %dir.display(), "recording: cannot write a frame");
            if !std::mem::replace(&mut told, true) {
                let _ = notes.send(Note::Failed(id, why));
            }
        }
    }
    let ending = shared.ending.lock().map(|e| e.clone()).unwrap_or_default();
    let recorded = Recorded {
        id,
        frames: w.frames,
        dropped: ending.dropped,
        path: dir.display().to_string(),
        duration_ms: ending.duration_ms,
        width: w.canvas.0,
        height: w.canvas.1,
        bytes: shared.bytes.load(Ordering::Relaxed),
        stopped: ending.stopped.or(w.failed),
        video: None,
    };
    if let Ok(index) = &mut w.index {
        let _ = index.flush();
    }
    let summary = serde_json::to_string_pretty(&recorded).unwrap_or_default();
    if let Err(err) = std::fs::write(dir.join(index::SUMMARY), summary) {
        tracing::warn!(%err, dir = %dir.display(), "recording: cannot write its summary");
    }
    tracing::info!(id, frames = recorded.frames, dropped = recorded.dropped, bytes = recorded.bytes, "recording written");
    let _ = notes.send(Note::Finished(recorded));
}

struct Writer<'a> {
    dir: &'a Path,
    max_size: u32,
    shared: &'a Shared,
    index: Result<BufWriter<File>, String>,
    frames: u64,
    /// The size of the last whole frame written.
    canvas: (u32, u32),
    failed: Option<String>,
}

impl<'a> Writer<'a> {
    fn open(dir: &'a Path, max_size: u32, shared: &'a Shared) -> Self {
        let index = std::fs::create_dir_all(dir)
            .and_then(|()| File::create(dir.join(index::INDEX)))
            .map(BufWriter::new)
            .map_err(|e| format!("{}: {e}", dir.display()));
        Self { dir, max_size, shared, index, frames: 0, canvas: (0, 0), failed: None }
    }

    fn write(&mut self, shot: Shot) -> Result<(), String> {
        let index = self.index.as_mut().map_err(|e| e.clone())?;
        if self.failed.is_some() {
            return Ok(());
        }
        let dst = fit(shot.size, self.max_size);
        let part = if shot.whole { Some((0, 0, dst.0, dst.1)) } else { changed_box(&shot.damage, shot.size, dst) };
        // A delta must land on a whole frame of its size.
        let Some(part) = part.filter(|_| shot.whole || self.canvas == dst) else { return Ok(()) };
        let rgb = scaled_rgb(&shot.rgba, shot.size, dst, part);
        let result = (|| {
            let png = encode(part.2, part.3, &rgb).map_err(|e| format!("encoding a frame: {e}"))?;
            let entry = Entry { t: shot.t, file: Entry::file_name(shot.t), x: part.0, y: part.1, w: part.2, h: part.3, key: shot.whole };
            std::fs::write(self.dir.join(&entry.file), &png).map_err(|e| format!("{}: {e}", entry.file))?;
            index.write_all(entry.line().as_bytes()).and_then(|()| index.flush()).map_err(|e| format!("{}: {e}", index::INDEX))?;
            Ok(png.len() as u64)
        })();
        match result {
            Ok(bytes) => {
                self.shared.bytes.fetch_add(bytes, Ordering::Relaxed);
                self.frames += 1;
                if shot.whole {
                    self.canvas = dst;
                }
                Ok(())
            }
            Err(why) => {
                self.failed = Some(format!("writing stopped: {why}"));
                Err(why)
            }
        }
    }
}

/// RGB rows as a PNG: fast compression with filters picked per row —
/// screens compress well and a frame takes milliseconds.
fn encode(w: u32, h: u32, rgb: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
    enc.write_header()?.write_image_data(rgb)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::reexports::calloop::channel::{channel, Channel};

    fn shot(t: u64, whole: bool, damage: Vec<(i32, i32, i32, i32)>) -> Shot {
        let (w, h) = (64, 40);
        Shot { t, size: (w, h), rgba: (0..w * h * 4).map(|i| (i * 3 % 256) as u8).collect(), damage, whole }
    }

    fn notes(ch: &Channel<Note>) -> Vec<Note> {
        std::iter::from_fn(|| ch.try_recv().ok()).collect()
    }

    #[test]
    fn frames_are_written_with_their_index_and_summary() {
        let dir = std::env::temp_dir().join(format!("nova-record-writer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shared = Arc::new(Shared::default());
        let (tx, rx) = channel();
        let jobs = spawn(4, dir.clone(), 32, shared.clone(), tx).unwrap();
        jobs.send(shot(0, true, vec![(0, 0, 64, 40)])).unwrap();
        jobs.send(shot(125, false, vec![(10, 10, 4, 4)])).unwrap();
        jobs.send(shot(250, false, vec![])).unwrap();
        *shared.ending.lock().unwrap() = Ending { stopped: None, dropped: 1, duration_ms: 900 };
        drop(jobs);
        let finished = loop {
            if let Some(Note::Finished(r)) = notes(&rx).pop() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!((finished.id, finished.frames, finished.dropped, finished.duration_ms), (4, 2, 1, 900), "a frame where nothing changed is not written");
        assert_eq!((finished.width, finished.height), (32, 20));
        let entries = index::read(&dir).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0].key && (entries[0].w, entries[0].h) == (32, 20));
        let d = &entries[1];
        assert!(!d.key && d.x <= 5 && d.y <= 5 && d.x + d.w >= 7 && d.w < 10, "{d:?}");
        let bytes: u64 = entries.iter().map(|e| std::fs::metadata(dir.join(&e.file)).unwrap().len()).sum();
        assert_eq!(finished.bytes, bytes);
        let summary: Recorded = serde_json::from_slice(&std::fs::read(dir.join(index::SUMMARY)).unwrap()).unwrap();
        assert_eq!(summary, finished);
        // The player's APNG takes these frames as they are.
        let built = nova_record::build(&dir, &dir, &nova_record::Options::default()).unwrap();
        assert!(built.apng.is_ok(), "{:?}", built.apng);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_made_stops_the_recording() {
        let (tx, rx) = channel();
        let jobs = spawn(5, PathBuf::from("/proc/nova-no-such/rec"), 32, Arc::default(), tx).unwrap();
        drop(jobs);
        let mut seen = Vec::new();
        while !seen.iter().any(|n| matches!(n, Note::Finished(_))) {
            seen.extend(notes(&rx));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(matches!(&seen[0], Note::Failed(5, why) if why.contains("/proc/nova-no-such/rec")));
    }
}

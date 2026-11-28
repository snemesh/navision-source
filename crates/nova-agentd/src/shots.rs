// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pictures a session's tools gave back ([`Event::Shots`]), written beside
//! its journal (`<state>/<id>/shots/`) before the hub journals the event:
//! the journal and the windows get the files' paths, never the bytes.
//!
//! Runs on the agent's follower thread (`hub/agents/follow.rs`), not the
//! hub's: the files are written (and a big picture made smaller) there,
//! and the event goes on to the hub only once they are on disk, so a
//! window that draws the path finds the file.
//!
//! What is kept is bounded: a picture is at most [`SIDE`] px on its longer
//! side (a bigger one is fitted, as a PNG), and a session's shots take at
//! most [`FOLDER_MAX`] together (past it the oldest go). The folder goes
//! with the session (`journal::erase`).
//!
//! A picture of a file the agent read (Claude's `Read` of a PNG) is not
//! kept again: the chat shows that file itself.

use nova_agent::{shot::Shot, Event, Tool};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// The longest side a kept picture has.
///
/// - Why: a shot of a 4K screen is 3840 px wide and several MB; the chat
///   shows it a few hundred px wide, «Разметка» opens it to look closer.
/// - What it cuts: detail past 1920 px; the agent saw the picture whole.
pub const SIDE: u32 = 1920;

/// The most a session's shots take on disk together.
///
/// - Why: a long check takes a shot at every step; a PNG of a screen is
///   0.3–2 MB, so this is a few hundred of them.
/// - What it cuts: the oldest shots, down to three quarters of it: their
///   tiles in the chat say the shot is gone.
/// - Who sees it: the user, scrolling far back in a long task.
pub const FOLDER_MAX: u64 = 256 << 20;

/// Pictures of more pixels are not decoded to be made smaller (they are
/// kept as they came, within [`nova_agent::shot::SHOT_BYTES_MAX`]).
const MAX_PIXELS: u64 = 100_000_000;

/// The shots folder of the session whose journal is at `journal`.
pub fn dir_of(journal: &Path) -> PathBuf {
    journal.with_extension("").join("shots")
}

/// One session's shots on their way to disk.
pub struct Keeper {
    dir: PathBuf,
    /// Calls that read a file: their pictures are that file.
    reads: HashSet<String>,
    /// What the folder holds, once counted.
    used: Option<u64>,
}

impl Keeper {
    pub fn new(dir: PathBuf) -> Keeper {
        Keeper { dir, reads: HashSet::new(), used: None }
    }

    /// `event` as the hub is to get it: shots written out and named by
    /// their files (`None`: nothing of it is to be kept); any other event
    /// as it is.
    pub fn pass(&mut self, event: Event) -> Option<Event> {
        match event {
            Event::ToolStarted { ref id, tool: Tool::Read { .. } } => {
                self.reads.insert(id.clone());
                Some(event)
            }
            Event::TurnFinished { .. } => {
                self.reads.clear();
                Some(event)
            }
            Event::Shots { id, shots } => {
                if self.reads.remove(&id) {
                    return None;
                }
                let kept: Vec<Shot> = shots.into_iter().enumerate().filter_map(|(n, shot)| self.keep(&id, n, shot)).collect();
                (!kept.is_empty()).then_some(Event::Shots { id, shots: kept })
            }
            event => Some(event),
        }
    }

    /// Write one shot; `None` when the disk refused it.
    fn keep(&mut self, id: &str, n: usize, shot: Shot) -> Option<Shot> {
        let (bytes, media_type) = match nova_image::shrink_png(&shot.bytes, SIDE, MAX_PIXELS) {
            Some(png) => (png, "image/png".to_string()),
            None => (shot.bytes, shot.media_type),
        };
        let ext = media_type.strip_prefix("image/").unwrap_or("png");
        match self.write(&format!("{}-{}", safe(id), n + 1), ext, &bytes) {
            Ok(path) => {
                self.made_room(bytes.len() as u64);
                Some(Shot { path: path.to_string_lossy().into_owned(), media_type, bytes: Vec::new() })
            }
            Err(err) => {
                tracing::warn!(dir = %self.dir.display(), %err, "shots: cannot keep a tool's picture");
                None
            }
        }
    }

    /// Write `bytes` under `name.ext`, `name-2.ext`… when taken; 0600.
    fn write(&self, name: &str, ext: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.dir)?;
        for k in 1..1000 {
            let file = if k == 1 { format!("{name}.{ext}") } else { format!("{name}-{k}.{ext}") };
            let path = self.dir.join(file);
            match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(mut out) => {
                    if let Err(err) = out.write_all(bytes) {
                        let _ = fs::remove_file(&path);
                        return Err(err);
                    }
                    return Ok(path);
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{name}: too many shots of one name")))
    }

    /// `added` bytes were written: past [`FOLDER_MAX`] the oldest shots go.
    fn made_room(&mut self, added: u64) {
        let used = match self.used {
            Some(used) => used + added,
            None => files(&self.dir).iter().map(|f| f.2).sum(),
        };
        self.used = Some(if used > FOLDER_MAX { trim(&self.dir, FOLDER_MAX * 3 / 4) } else { used });
    }
}

/// A call's id as a file name: anything but letters, digits, `-` and `_` replaced.
fn safe(id: &str) -> String {
    let name: String = id.chars().take(64).map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if name.is_empty() { "shot".into() } else { name }
}

/// The files of `dir`: path, when written, size.
fn files(dir: &Path) -> Vec<(PathBuf, std::time::SystemTime, u64)> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    read.flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((e.path(), meta.modified().ok()?, meta.len()))
        })
        .collect()
}

/// Remove the oldest files of `dir` until they take at most `to`: what
/// they take after.
fn trim(dir: &Path, to: u64) -> u64 {
    let mut all = files(dir);
    all.sort_by_key(|f| f.1);
    let mut used: u64 = all.iter().map(|f| f.2).sum();
    let mut gone = 0;
    for (path, _, len) in all {
        if used <= to {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            used -= len;
            gone += 1;
        }
    }
    tracing::info!(dir = %dir.display(), gone, used, "shots: the oldest went to keep the folder bounded");
    used
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: [u8; 9] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0];

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-agentd-shots-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn shots(id: &str, n: usize) -> Event {
        let shot = Shot { path: String::new(), media_type: "image/png".into(), bytes: PNG.to_vec() };
        Event::Shots { id: id.into(), shots: vec![shot; n] }
    }

    #[test]
    fn shots_are_written_and_named_by_their_files_and_a_read_files_are_not() {
        let dir = scratch("keep");
        let mut keeper = Keeper::new(dir.join("7").join("shots"));
        let Some(Event::Shots { id, shots: kept }) = keeper.pass(shots("toolu/1", 2)) else { panic!() };
        assert_eq!(id, "toolu/1");
        let paths: Vec<&str> = kept.iter().map(|s| s.path.as_str()).collect();
        assert!(paths[0].ends_with("/7/shots/toolu_1-1.png") && paths[1].ends_with("/7/shots/toolu_1-2.png"), "{paths:?}");
        assert!(kept.iter().all(|s| s.bytes.is_empty()));
        assert_eq!(fs::read(paths[0]).unwrap(), PNG);
        // The same call's id again (another generation): names of their own.
        let Some(Event::Shots { shots: again, .. }) = keeper.pass(shots("toolu/1", 1)) else { panic!() };
        assert!(again[0].path.ends_with("toolu_1-1-2.png"), "{}", again[0].path);
        // A picture of a file read is that file.
        keeper.pass(Event::ToolStarted { id: "r".into(), tool: Tool::Read { path: "/p/a.png".into() } });
        assert_eq!(keeper.pass(shots("r", 1)), None);
        assert_eq!(keeper.pass(Event::TurnStarted), Some(Event::TurnStarted), "others pass as they are");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_big_picture_is_made_smaller_and_the_folder_stays_bounded() {
        let dir = scratch("bound");
        let mut keeper = Keeper::new(dir.clone());
        let big = nova_image::encode_png(SIDE * 2, 10, &[1, 2, 3, 255].repeat(SIDE as usize * 2 * 10)).unwrap();
        let shot = Shot { path: String::new(), media_type: "image/png".into(), bytes: big };
        let Some(Event::Shots { shots, .. }) = keeper.pass(Event::Shots { id: "b".into(), shots: vec![shot] }) else { panic!() };
        let (w, _, _) = nova_image::decode(&fs::read(&shots[0].path).unwrap(), 1 << 24).unwrap();
        assert_eq!(w, SIDE);
        // Past the bound the oldest go, down to three quarters of it.
        for (k, name) in ["a", "b", "c", "d"].iter().enumerate() {
            let path = dir.join(format!("old-{name}.png"));
            fs::write(&path, vec![0u8; 1000]).unwrap();
            let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(k as u64 + 1);
            fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        }
        assert_eq!(trim(&dir, 2500 + fs::metadata(&shots[0].path).unwrap().len()), 2000 + fs::metadata(&shots[0].path).unwrap().len());
        assert!(!dir.join("old-a.png").exists() && !dir.join("old-b.png").exists() && dir.join("old-c.png").exists());
        assert!(Path::new(&shots[0].path).exists(), "the newest stays");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_shot_is_a_file_of_the_session_its_journal_names_after_a_restart() {
        use crate::hub::world::World;
        use nova_agent::wire::{Item, Message, Request};
        let dir = crate::journal::tests::scratch();
        let mut w = World::new(dir.clone());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        assert_eq!(w.ask(Request::say(id, "проверь окно")), Message::Ok);
        w.agent(Event::ToolStarted { id: "s1".into(), tool: Tool::Other { name: "nova · screenshot".into(), input: serde_json::json!({"caption": "Окно"}) } });
        w.agent(Event::ToolFinished { id: "s1".into(), ok: true, output: "Window 3".into() });
        w.agent(shots("s1", 1));
        let path = dir.join(id.to_string()).join("shots").join("s1-1.png");
        let named = |entries: &[nova_agent::wire::Entry]| {
            entries.iter().find_map(|e| match &e.item {
                Item::Agent { event: Event::Shots { shots, .. } } => Some(shots.iter().map(|s| s.path.clone()).collect::<Vec<_>>()),
                _ => None,
            })
        };
        assert_eq!(named(&w.seen()), Some(vec![path.to_string_lossy().into_owned()]), "the window gets the file");
        assert_eq!(fs::read(&path).unwrap(), PNG);
        let mut w = w.restart();
        let journal = fs::read_to_string(dir.join(format!("{id}.jsonl"))).unwrap();
        assert!(journal.contains("s1-1.png") && !journal.contains("iVBORw0"), "a path in the journal, never base64");
        w.ask(Request::Attach { id, after: 0 });
        assert_eq!(named(&w.seen()), Some(vec![path.to_string_lossy().into_owned()]), "and again after a restart");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_folder_is_beside_the_journal() {
        assert_eq!(dir_of(Path::new("/s/agents/12.jsonl")), Path::new("/s/agents/12/shots"));
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where boards are kept, behind [`BoardStore`]: a file per project in the
//! service's state ([`FileStore`], `$XDG_STATE_HOME/nova/agents/boards/`)
//! or memory for tests ([`MemoryStore`]). Not in `projects.json`: that is
//! the user's settings, written when they change a project; a board
//! changes with every note a task writes.
//!
//! A file is written whole and atomically, and one that cannot be read is
//! never written over: it is moved aside first, as the projects' file is
//! ([`crate::projects::FileStore`]). Fields this build does not know are
//! kept ([`Board::extra`]).
//!
//! Reading and writing touch the disk: call them on a worker's thread,
//! never on the service's actor.

use super::Board;
use crate::projects::StoreError;
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Where boards are kept. Blocking: off the actor's thread.
pub trait BoardStore: Send {
    /// Project `project`'s board; an empty one when none was kept yet.
    fn load(&self, project: &str) -> Result<Board, StoreError>;
    /// Keep `board` whole in place of what was there.
    fn save(&self, board: &Board) -> Result<(), StoreError>;
}

/// The folder of the boards in the service's state folder.
pub const DIR: &str = "boards";

/// A file per project in a folder.
pub struct FileStore {
    dir: PathBuf,
}

impl FileStore {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The boards beside the sessions in `agents` (the service's state
    /// folder, `$XDG_STATE_HOME/nova/agents`).
    pub fn beside(agents: &Path) -> Self {
        Self::at(agents.join(DIR))
    }

    /// The file of project `project`. A project's id is the service's own
    /// (`p<base36>`); one that could name another place is refused.
    fn path(&self, project: &str) -> Result<PathBuf, StoreError> {
        let plain = !project.is_empty() && project.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        match plain {
            true => Ok(self.dir.join(format!("{project}.json"))),
            false => Err(StoreError::Io(io::Error::new(io::ErrorKind::InvalidInput, format!("no board for a project named {project:?}")))),
        }
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, io::Error> {
    match std::fs::read(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// The board in `bytes`; an empty file is an empty board.
fn parse(bytes: &[u8], path: &Path) -> Result<Option<Board>, StoreError> {
    let broken = |why| StoreError::Broken { path: path.to_path_buf(), why };
    let text = std::str::from_utf8(bytes).map_err(|err| broken(err.to_string()))?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(text).map(Some).map_err(|err| broken(err.to_string()))
}

impl BoardStore for FileStore {
    fn load(&self, project: &str) -> Result<Board, StoreError> {
        let path = self.path(project)?;
        let kept = match read(&path)? {
            Some(bytes) => parse(&bytes, &path)?,
            None => None,
        };
        // The file's name says whose it is, whatever a hand wrote inside.
        Ok(Board { project: project.into(), ..kept.unwrap_or_default() })
    }

    /// A file that does not read as a board is renamed
    /// `<project>.json.broken-<Unix s>` first (and the log says so).
    fn save(&self, board: &Board) -> Result<(), StoreError> {
        let path = self.path(&board.project)?;
        if let Some(bytes) = read(&path)? {
            if parse(&bytes, &path).is_err() {
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let aside = path.with_file_name(format!("{}.json.broken-{secs}", board.project));
                std::fs::rename(&path, &aside)?;
                tracing::warn!(from = %path.display(), to = %aside.display(), "an unreadable board is moved aside before writing");
            }
        }
        let mut bytes = serde_json::to_vec_pretty(board).map_err(io::Error::other)?;
        bytes.push(b'\n');
        nova_paths::file::write_atomic(&path, &bytes)?;
        Ok(())
    }
}

/// Boards in memory: tests, and a service told to keep no file.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, Board>>);

impl BoardStore for MemoryStore {
    fn load(&self, project: &str) -> Result<Board, StoreError> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(kept.get(project).cloned().unwrap_or_else(|| Board::of(project)))
    }

    fn save(&self, board: &Board) -> Result<(), StoreError> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(board.project.clone(), board.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Author, Kind, Plan};
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-board-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn some() -> Board {
        let mut b = Board::of("p1");
        b.plan(Plan { title: Some("контракт".into()), ..Plan::default() }, Author::default(), 1).unwrap();
        b.note(Kind::Decision, "решили так", &[], &["w1".into()], Author { session: Some(4), profile: None }, 2).unwrap();
        b
    }

    #[test]
    fn a_board_is_kept_in_its_projects_file_and_read_back() {
        let dir = dir("keep");
        let store = FileStore::beside(&dir);
        assert_eq!(store.load("p1").unwrap(), Board::of("p1"), "nothing kept yet: an empty board, and no folder made by reading");
        assert!(!dir.join(DIR).exists());
        store.save(&some()).unwrap();
        assert_eq!(store.load("p1").unwrap(), some());
        assert_eq!(store.load("p2").unwrap(), Board::of("p2"), "another project's board is its own");
        let text = std::fs::read_to_string(dir.join(DIR).join("p1.json")).unwrap();
        assert!(text.ends_with("}\n") && text.contains("решили так"), "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_file_is_told_and_moved_aside_never_written_over() {
        let dir = dir("broken");
        let store = FileStore::beside(&dir);
        std::fs::create_dir_all(dir.join(DIR)).unwrap();
        let path = dir.join(DIR).join("p1.json");
        std::fs::write(&path, "{ not a board").unwrap();
        assert!(matches!(store.load("p1"), Err(StoreError::Broken { .. })));
        store.save(&some()).unwrap();
        assert_eq!(store.load("p1").unwrap(), some());
        let aside: Vec<_> = std::fs::read_dir(dir.join(DIR)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        let kept = aside.iter().find(|n| n.starts_with("p1.json.broken-")).unwrap_or_else(|| panic!("{aside:?}"));
        assert_eq!(std::fs::read_to_string(dir.join(DIR).join(kept)).unwrap(), "{ not a board");
        std::fs::write(&path, "  \n").unwrap();
        assert_eq!(store.load("p1").unwrap(), Board::of("p1"), "an empty file is an empty board");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_project_id_never_names_another_place() {
        let store = FileStore::at("/nowhere");
        for id in ["", "../projects", "a/b", "p1.json", "p 1"] {
            assert!(matches!(store.load(id), Err(StoreError::Io(_))), "{id:?}");
            assert!(store.save(&Board::of(id)).is_err(), "{id:?}");
        }
    }

    #[test]
    fn the_file_names_the_project_whatever_is_written_inside() {
        let dir = dir("named");
        let store = FileStore::beside(&dir);
        store.save(&some()).unwrap();
        std::fs::copy(dir.join(DIR).join("p1.json"), dir.join(DIR).join("p7.json")).unwrap();
        assert_eq!(store.load("p7").unwrap().project, "p7");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn memory_keeps_each_projects_board() {
        let store = MemoryStore::default();
        assert_eq!(store.load("p1").unwrap(), Board::of("p1"));
        store.save(&some()).unwrap();
        assert_eq!((store.load("p1").unwrap(), store.load("p2").unwrap()), (some(), Board::of("p2")));
    }

    #[test]
    fn review_save_recovers_board_with_invalid_utf8() {
        let dir = dir("invalid-utf8");
        let store = FileStore::at(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p1.json");
        let broken = [0xff, 0xfe];
        std::fs::write(&path, broken).unwrap();

        let replacement = some();
        let saved = store.save(&replacement);
        let loaded = store.load("p1");
        let preserved = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().path()).any(|file| {
            file.file_name().unwrap().to_string_lossy().starts_with("p1.json.broken-")
                && std::fs::read(file).unwrap() == broken
        });
        std::fs::remove_dir_all(dir).unwrap();
        assert!(saved.is_ok(), "invalid UTF-8 must be moved aside so the board can be saved: {saved:?}");
        assert_eq!(loaded.unwrap(), replacement);
        assert!(preserved, "the original bytes must survive as a recovery copy");
    }

}

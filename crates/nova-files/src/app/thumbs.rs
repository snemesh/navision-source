// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The thumbnails the window draws in place of icons: kept by file and
//! pixel size within a budget of memory, the least recently drawn let go
//! first, and asked of the thumbnail workers a few at a time, so what is
//! on screen now is made first and a folder scrolled past asks nothing.

use super::FilesApp;
use crate::{entry::Entry, io::Req, ops::Picture};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::SystemTime,
};

/// Pixels of thumbnails kept, RGBA bytes. Why: a grid on a 4K screen
/// shows about a hundred at 112 px (50 KB each), and scrolling back should
/// find them; this is ten screens of them. What it cuts: thumbnails drawn
/// longest ago are made again from the disk cache when they come back.
const BUDGET: usize = 48 << 20;
/// Thumbnails asked for and not made yet. Why: the window asks for what
/// it draws, every frame; with few asked at once a fast scroll queues
/// nothing for the rows it passed, and the next asked are the ones on
/// screen then. Two per worker keeps them busy.
const ASKED_AT_ONCE: usize = 2 * crate::io::THUMB_WORKERS;

type Key = (PathBuf, u32);

struct Kept {
    /// The file's time it was made for.
    modified: Option<SystemTime>,
    picture: Option<Picture>,
    /// When it was last asked for, by [`Thumbs::clock`].
    used: u64,
}

#[derive(Default)]
pub(crate) struct Thumbs {
    kept: HashMap<Key, Kept>,
    asked: HashSet<Key>,
    bytes: usize,
    clock: u64,
    /// Pixels per logical px of the window: thumbnails are made for them.
    scale: f64,
}

impl Thumbs {
    /// What is kept for `key`: the picture (or that there is none) and
    /// whether it was made for the file as it is now.
    fn get(&mut self, key: &Key, modified: Option<SystemTime>) -> Option<(Option<Picture>, bool)> {
        self.clock += 1;
        let k = self.kept.get_mut(key)?;
        k.used = self.clock;
        Some((k.picture.clone(), k.modified == modified))
    }

    pub fn take(&mut self, path: PathBuf, px: u32, modified: Option<SystemTime>, picture: Option<Picture>) {
        let key = (path, px);
        self.asked.remove(&key);
        self.bytes += picture.as_ref().map_or(0, |p| p.rgba.len());
        self.clock += 1;
        if let Some(old) = self.kept.insert(key, Kept { modified, picture, used: self.clock }) {
            self.bytes -= old.picture.map_or(0, |p| p.rgba.len());
        }
        if self.bytes > BUDGET {
            self.let_go();
        }
    }

    /// Down to three quarters of the budget, the least recently used first.
    fn let_go(&mut self) {
        let mut by_use: Vec<(u64, Key)> = self.kept.iter().map(|(k, v)| (v.used, k.clone())).collect();
        by_use.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in by_use {
            if self.bytes <= BUDGET / 4 * 3 {
                break;
            }
            if let Some(gone) = self.kept.remove(&key) {
                self.bytes -= gone.picture.map_or(0, |p| p.rgba.len());
            }
        }
    }
}

impl FilesApp {
    /// The window's pixels per logical px, as the compositor gives them.
    pub fn set_scale(&mut self, scale: f64) {
        self.thumbs.scale = scale;
    }

    /// What [`Self::set_scale`] said (1 before it).
    pub fn scale(&self) -> f64 {
        self.thumbs.scale.max(1.0)
    }

    /// The thumbnail of `e` for a box of `size` logical px, when it has
    /// one and it is made (asked for otherwise: the icon stands in until
    /// it comes). A changed file shows its old thumbnail until the new one.
    pub fn thumb(&mut self, e: &Entry, size: f32) -> Option<Picture> {
        if e.kind != crate::entry::Kind::File || !crate::ops::thumb::may_have(&e.name) {
            return None;
        }
        let px = (f64::from(size) * self.scale()).ceil() as u32;
        self.thumb_px(e, px)
    }

    /// The thumbnail of `e` as big as a room of `w`×`h` logical px wants
    /// (Quick Look's frame of a video), at the cache's standard size that
    /// holds it, so a room resized px by px asks again only past one of
    /// them; none until it is made (the caller shows the icon's then).
    pub fn thumb_for_room(&mut self, e: &Entry, w: f32, h: f32) -> Option<Picture> {
        let px = (f64::from(w.max(h).max(1.0)) * self.scale()).ceil() as u32;
        self.thumb_px(e, crate::ops::thumb::standard_side(px))
    }

    fn thumb_px(&mut self, e: &Entry, px: u32) -> Option<Picture> {
        if e.kind != crate::entry::Kind::File || !crate::ops::thumb::may_have(&e.name) {
            return None;
        }
        let key = (e.path.clone(), px);
        let kept = self.thumbs.get(&key, e.modified);
        if !matches!(kept, Some((_, true))) && !self.thumbs.asked.contains(&key) && self.thumbs.asked.len() < ASKED_AT_ONCE {
            self.thumbs.asked.insert(key);
            self.send(Req::Thumb { path: e.path.clone(), px, modified: e.modified });
        }
        kept.and_then(|(p, _)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn pic(side: u32) -> Picture {
        Picture { width: side, height: side, rgba: Arc::new(vec![0; (side * side * 4) as usize]) }
    }

    #[test]
    fn the_least_recently_drawn_go_first_when_over_budget() {
        let mut t = Thumbs::default();
        let side = 1024; // 4 MiB each
        for i in 0..14 {
            t.take(PathBuf::from(format!("/{i}")), side, None, Some(pic(side)));
            // The first is drawn all the time.
            assert!(t.get(&(PathBuf::from("/0"), side), None).is_some());
        }
        assert!(t.bytes <= BUDGET);
        assert!(t.kept.contains_key(&(PathBuf::from("/0"), side)), "drawn just now");
        assert!(!t.kept.contains_key(&(PathBuf::from("/1"), side)), "the oldest untouched went");
        assert_eq!(t.bytes, t.kept.values().map(|k| k.picture.as_ref().map_or(0, |p| p.rgba.len())).sum::<usize>());
    }

    #[test]
    fn a_room_asks_the_standard_size_that_holds_it() {
        let home = std::env::temp_dir().join(format!("nova-files-room-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let mut app = FilesApp::new(&home);
        let e = Entry {
            name: "clip.mp4".into(),
            path: PathBuf::from("/nowhere/clip.mp4"),
            kind: crate::entry::Kind::File,
            size: 1,
            created: None,
            modified: None,
            hidden: false,
            symlink: false,
            executable: false,
            tags: Vec::new(),
        };
        app.set_scale(2.0);
        assert!(app.thumb_for_room(&e, 640.0, 400.0).is_none(), "asked, not made yet");
        assert!(app.thumbs.asked.contains(&(e.path.clone(), 1024)), "640 px at scale 2: the largest, not an icon's 120 px");
        app.set_scale(1.0);
        app.thumb_for_room(&e, 300.0, 200.0);
        assert!(app.thumbs.asked.contains(&(e.path.clone(), 512)), "{:?}", app.thumbs.asked);
        app.wait_idle();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_changed_file_keeps_its_old_picture_until_the_new() {
        let mut t = Thumbs::default();
        let (then, now) = (Some(SystemTime::UNIX_EPOCH), Some(SystemTime::now()));
        t.take(PathBuf::from("/a.png"), 64, then, Some(pic(8)));
        let (p, fresh) = t.get(&(PathBuf::from("/a.png"), 64), now).unwrap();
        assert!(p.is_some() && !fresh);
    }
}

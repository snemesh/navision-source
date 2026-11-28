// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The programs' icons, decoded off the window's thread: the files not
//! seen before go to a thread of their own, which lives only while it has
//! some to decode, and their bitmaps come back through the app's waker.
//! What was decoded stays for the next list.

use nova_paint::Bitmap;
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, Sender},
};

/// Pixels per side of a decoded icon: the window's 64 px at 2×.
const ICON_PX: u32 = 128;

pub struct Icons {
    /// Each file's bitmap; `None` when it could not be read.
    done: HashMap<String, Option<Bitmap>>,
    asked: Vec<String>,
    tx: Sender<(String, Option<Bitmap>)>,
    rx: Receiver<(String, Option<Bitmap>)>,
    wake: nova_app::Waker,
}

impl Icons {
    pub fn new(wake: nova_app::Waker) -> Self {
        let (tx, rx) = mpsc::channel();
        Icons { done: HashMap::new(), asked: Vec::new(), tx, rx, wake }
    }

    /// The bitmap of `path`, once decoded.
    pub fn get(&self, path: &str) -> Option<Bitmap> {
        self.done.get(path).cloned().flatten()
    }

    /// Decode those of `paths` not seen before.
    pub fn want<'a>(&mut self, paths: impl Iterator<Item = &'a str>) {
        let new: Vec<String> = paths.filter(|p| !self.done.contains_key(*p) && !self.asked.iter().any(|a| a == p)).map(String::from).collect();
        if new.is_empty() {
            return;
        }
        self.asked.extend(new.iter().cloned());
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        // Counted until the window is woken ([`nova_app::jobs`]).
        let job = nova_app::jobs::Job::start(&wake);
        let spawned = std::thread::Builder::new().name("programs-icons".into()).spawn(move || {
            for path in new {
                let bitmap = nova_render::file_bitmap(std::path::Path::new(&path), ICON_PX);
                if tx.send((path, bitmap)).is_err() {
                    return;
                }
            }
            wake();
            drop(job);
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "programs: no thread to decode icons");
        }
    }

    /// Take in what was decoded; true when anything came.
    pub fn take(&mut self) -> bool {
        let mut any = false;
        for (path, bitmap) in self.rx.try_iter() {
            self.asked.retain(|a| a != &path);
            self.done.insert(path, bitmap);
            any = true;
        }
        any
    }
}

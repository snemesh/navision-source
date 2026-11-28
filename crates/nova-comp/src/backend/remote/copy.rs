// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Copying a window's committed pixels from its `wl_shm` buffer into the
//! window's shared memory for `nova-remoted`, on a worker thread: a 4K
//! window is 33 MB, which the compositor's main thread must not wait for.
//! Only the damaged rows go (all of them for new memory). The client's
//! buffer is kept (not released to it) until the copy is done, so the
//! program cannot draw into it meanwhile; it goes back to the main thread
//! with the result and is released there, where Wayland is served.
//!
//! The thread starts with the first copy and sleeps on its queue between
//! copies; it never touches Wayland state except the buffer's memory,
//! which Smithay's shm pool guards (a client that truncates its pool gets
//! an error, not a crash).

use super::windows::Copy;
use nova_remote_protocol::surface::Rect;
use smithay::{
    backend::renderer::utils::Buffer,
    reexports::{calloop::channel, wayland_server::protocol::wl_shm},
    wayland::shm,
};
use std::sync::mpsc;

/// One copy for the thread.
pub(super) struct Job {
    pub copy: Copy,
    pub buffer: Buffer,
    pub damage: Vec<Rect>,
}

/// What a copy did: the memory and buffer back, and the damage, or `None`
/// if the buffer could not be read.
pub(super) struct Copied {
    pub copy: Copy,
    pub buffer: Buffer,
    pub damage: Option<Vec<Rect>>,
}

/// The worker: its queue, made with the first job.
#[derive(Default)]
pub(super) struct Copier {
    jobs: Option<mpsc::Sender<Job>>,
}

impl Copier {
    /// Queue `job`; `done` hears it back on the main loop. An error means
    /// the thread could not start (no threads left); the job is given back.
    pub fn send(&mut self, job: Job, done: &channel::Sender<Copied>) -> Result<(), Box<Job>> {
        if self.jobs.is_none() {
            let (tx, rx) = mpsc::channel::<Job>();
            let done = done.clone();
            let started = nova_panic::spawn("nova-remote-copy", move || {
                while let Ok(job) = rx.recv() {
                    if done.send(copy(job)).is_err() {
                        return;
                    }
                }
            });
            if let Err(err) = started {
                tracing::warn!(%err, "remote: no thread to copy windows on");
                return Err(Box::new(job));
            }
            self.jobs = Some(tx);
        }
        let Some(jobs) = &self.jobs else { return Err(Box::new(job)) };
        jobs.send(job).map_err(|e| {
            // The thread is gone (a panic in it): the next job starts another.
            self.jobs = None;
            Box::new(e.0)
        })
    }
}

/// Copy the damaged rows of `job`'s buffer into its window memory.
fn copy(job: Job) -> Copied {
    let Job { mut copy, buffer, damage } = job;
    let (width, height) = (copy.mirror.width, copy.mirror.height);
    let damage = if copy.whole { vec![Rect::new(0, 0, width, height)] } else { clip(damage, width, height) };
    let dst = copy.mirror.pixels_mut();
    let read = shm::with_buffer_contents(&buffer, |ptr, len, data| {
        let ok = matches!(data.format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888)
            && (data.width as u32, data.height as u32) == (width, height)
            && data.stride >= data.width * 4
            && data.offset >= 0
            && (data.offset as usize).checked_add(data.stride as usize * data.height as usize).is_some_and(|end| end <= len);
        if !ok {
            return false;
        }
        for r in &damage {
            for y in r.y..r.y + r.h {
                let from = data.offset as usize + y as usize * data.stride as usize + r.x as usize * 4;
                let to = (y as usize * width as usize + r.x as usize) * 4;
                let n = r.w as usize * 4;
                // SAFETY: `from + n` lies inside the pool's `len` bytes (checked
                // above for the whole buffer), mapped while this closure runs;
                // the client may write it meanwhile, which garbles at most this
                // frame's pixels, as on a GPU upload.
                let src = unsafe { std::slice::from_raw_parts(ptr.add(from), n) };
                dst[to..to + n].copy_from_slice(src);
            }
        }
        true
    });
    let damage = matches!(read, Ok(true)).then_some(damage);
    if damage.is_none() {
        tracing::debug!(serial = copy.serial, ?read, "remote: a window's buffer could not be copied");
    }
    Copied { copy, buffer, damage }
}

/// `damage` inside a `width` × `height` buffer, empty rectangles dropped.
fn clip(damage: Vec<Rect>, width: u32, height: u32) -> Vec<Rect> {
    damage
        .into_iter()
        .filter_map(|r| {
            let (x1, y1) = (r.x.saturating_add(r.w).min(width), r.y.saturating_add(r.h).min(height));
            (r.x < x1 && r.y < y1).then(|| Rect::new(r.x, r.y, x1 - r.x, y1 - r.y))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::clip;
    use nova_remote_protocol::surface::Rect;

    #[test]
    fn damage_is_clipped_to_the_buffer() {
        let got = clip(vec![Rect::new(0, 0, 10, 10), Rect::new(90, 90, 50, 50), Rect::new(200, 0, 5, 5), Rect::new(1, 1, 0, 3)], 100, 100);
        assert_eq!(got, [Rect::new(0, 0, 10, 10), Rect::new(90, 90, 10, 10)]);
    }
}

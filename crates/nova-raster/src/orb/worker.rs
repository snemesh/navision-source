// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The orb rasterized on a worker thread ([`pixmap`]), only the latest
//! frame kept, handed on as whatever its renderer draws ([`Pixels`]).
use super::pixmap;
use nova_paint::{OrbChannels, OrbPhase, OrbView};
use resvg::tiny_skia;

// Keep only the latest requested frame. SVG turbulence/blur never runs on the
// compositor thread, and slow rendering cannot accumulate a latency queue.
use std::sync::{atomic::{AtomicU64, Ordering}, Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
type Job = (OrbView, u32);
type Ready<T> = (Job, T, Instant);
type Waker = Arc<OnceLock<Box<dyn Fn() + Send + Sync>>>;
struct Work {
    pending: Option<(Job, Instant)>,
    stopped: bool,
}

/// One SVG raster costs several milliseconds of CPU (turbulence, nine blurs,
/// a fresh parse), so the orb is not rasterized on every display refresh:
/// about 30 fps while it animates — the soft liquid reads as smooth — and
/// 15 fps while an outcome settles and fades.
const ANIMATED_EVERY: Duration = Duration::from_millis(30);
const SETTLING_EVERY: Duration = Duration::from_millis(66);
/// A slow machine gets fewer orb frames rather than a busy core: rastering
/// takes at most half of the worker's time.
const MAX_DUTY: u32 = 2;

fn raster_interval(phase: OrbPhase, cost: Duration) -> Duration {
    let every = if phase.animated() { ANIMATED_EVERY } else { SETTLING_EVERY };
    every.max(cost * MAX_DUTY)
}

/// What a raster is handed on as: what the renderer draws (a buffer of its
/// own), made from the pixels on the worker's thread.
pub trait Pixels: 'static {
    type Out: Clone + Send + 'static;
    fn convert(pixmap: tiny_skia::Pixmap) -> Self::Out;
}

pub struct OrbRasterizer<C: Pixels> {
    work: Arc<(Mutex<Work>, Condvar)>,
    ready: Arc<Mutex<Option<Ready<C::Out>>>>,
    requested: Option<Job>,
    requested_at: Option<Instant>,
    cached: Option<Ready<C::Out>>,
    /// How long the last raster took, in nanoseconds.
    cost: Arc<AtomicU64>,
    /// Wakes the compositor when a raster is ready.
    waker: Waker,
    /// The worker thread is running.
    started: bool,
}
impl<C: Pixels> Default for OrbRasterizer<C> {
    fn default() -> Self {
        let work = Arc::new((
            Mutex::new(Work {
                pending: None,
                stopped: false,
            }),
            Condvar::new(),
        ));
        Self {
            work,
            ready: Arc::new(Mutex::new(None)),
            requested: None,
            requested_at: None,
            cached: None,
            cost: Arc::new(AtomicU64::new(0)),
            waker: Arc::new(OnceLock::new()),
            started: false,
        }
    }
}
impl<C: Pixels> OrbRasterizer<C> {
    /// The worker starts with the first orb asked for: NovaOS's apps draw
    /// with the same canvas and never show one.
    fn start(&mut self) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        let worker = self.work.clone();
        let completed = self.ready.clone();
        let spent = self.cost.clone();
        let notify = self.waker.clone();
        // A worker (`nova_panic`): the orb is drawn by resvg and tiny-skia
        // from a picture made anew each frame, and a panic in there is one
        // orb frame lost, not the session's end.
        let spawned = nova_panic::spawn("vox-orb", move || loop {
            let (lock, wake) = &*worker;
            let mut work = locked(lock);
            while work.pending.is_none() && !work.stopped {
                work = wake.wait(work).unwrap_or_else(PoisonError::into_inner);
            }
            if work.stopped {
                break;
            }
            let Some((job, requested_at)) = work.pending.take() else { continue };
            drop(work);
            let (view, px) = job;
            let started = Instant::now();
            // The frame that panics is skipped; the next one is drawn.
            let Some(buffer) = nova_panic::catch(|| {
                let pixmap = pixmap(&view, px);
                spent.store(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
                C::convert(pixmap)
            }) else {
                continue;
            };
            // Replace obsolete results, never wait behind an old frame.
            // Both request and result are latest-value mailboxes.
            *locked(&completed) = Some((job, buffer, requested_at));
            if let Some(notify) = notify.get() {
                notify();
            }
        });
        if let Err(err) = spawned {
            // No thread now: no orb now, and the next one asked for tries again.
            tracing::warn!(%err, "cannot start the orb's worker");
            self.started = false;
        }
    }
}

/// The lock, whatever became of a thread that held it.
fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<C: Pixels> Drop for OrbRasterizer<C> {
    fn drop(&mut self) {
        let (lock, wake) = &*self.work;
        locked(lock).stopped = true;
        wake.notify_one();
    }
}
impl<C: Pixels> OrbRasterizer<C> {
    /// The side the orb is rasterized at for `output_px` ([`super::pixel_size`]).
    pub fn pixel_size(output_px: u32) -> u32 {
        super::pixel_size(output_px)
    }
    pub fn image(&mut self, mut view: OrbView, px: u32) -> Option<C::Out> {
        // Opacity belongs to composition, not SVG rasterization. External wall
        // time and raw levels are not part of the integrated animation state.
        view.opacity = 1.0;
        view.time = 0.0;
        view.level = 0.0;
        if !view.motion {
            view.channels = OrbChannels::reduced(view.phase);
        }
        let job = (view, px);
        self.poll();
        let now = Instant::now();
        if self.requested != Some(job) && self.due(&job, now) {
            self.requested = Some(job);
            self.requested_at = Some(now);
            self.start();
            let (lock, wake) = &*self.work;
            locked(lock).pending = Some((job, now));
            wake.notify_one();
        }
        self.cached
            .as_ref()
            .filter(|((_, size), _, _)| *size == px)
            .map(|(_, buffer, _)| buffer.clone())
    }
    /// A new phase or size is rasterized at once; motion within a phase
    /// waits for [`raster_interval`] since the last request.
    fn due(&self, job: &Job, now: Instant) -> bool {
        let (Some((last, last_px)), Some(at)) = (self.requested, self.requested_at) else { return true };
        if last.phase != job.0.phase || last_px != job.1 {
            return true;
        }
        let cost = Duration::from_nanos(self.cost.load(Ordering::Relaxed));
        now.saturating_duration_since(at) >= raster_interval(job.0.phase, cost)
    }
    /// Called from the worker thread whenever a raster is ready, so the
    /// compositor can sleep instead of polling for it.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.waker.set(Box::new(wake));
    }
    /// Integrated animation time of the uploaded image, for cadence diagnostics.
    pub fn frame_time(&self) -> Option<f32> {
        self.cached.as_ref().map(|(job, _, _)| job.0.channels.time)
    }
    pub fn frame_age(&self) -> Option<std::time::Duration> {
        self.cached
            .as_ref()
            .map(|(_, _, sampled)| sampled.elapsed())
    }
    /// Static/reduced-motion scenes also need a redraw when their frame arrives.
    pub fn poll(&mut self) -> bool {
        if let Some(result) = locked(&self.ready).take() {
            self.cached = Some(result);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixels as they come.
    struct Same;
    impl Pixels for Same {
        type Out = tiny_skia::Pixmap;
        fn convert(pixmap: tiny_skia::Pixmap) -> Self::Out {
            pixmap
        }
    }
    type OrbRasterizer = super::OrbRasterizer<Same>;
    #[test]
    fn static_frame_arrival_redraws_and_fade_reuses_the_buffer() {
        let mut rasterizer = OrbRasterizer::default();
        let mut view = OrbView {
            phase: OrbPhase::Recording,
            opacity: 1.0,
            ..Default::default()
        };
        assert!(rasterizer.image(view, 130).is_none());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !rasterizer.poll() {
            assert!(
                std::time::Instant::now() < deadline,
                "orb worker did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(rasterizer.image(view, 130).is_some());
        let requested = rasterizer.requested;
        view.opacity = 0.25;
        view.time = 10.0;
        view.level = 1.0;
        assert!(rasterizer.image(view, 130).is_some());
        assert_eq!(rasterizer.requested, requested);
        assert!(rasterizer.work.0.lock().unwrap().pending.is_none());
        assert!(!rasterizer.poll());
    }
    #[test]
    fn a_frame_that_panics_is_skipped_and_the_next_one_is_drawn() {
        // #937: the worker was a plain thread, and a panic in the rasterizer
        // ended the whole session with it.
        use std::sync::atomic::AtomicBool;
        static PANICKED: AtomicBool = AtomicBool::new(false);
        struct FirstPanics;
        impl Pixels for FirstPanics {
            type Out = tiny_skia::Pixmap;
            fn convert(pixmap: tiny_skia::Pixmap) -> Self::Out {
                if !PANICKED.swap(true, Ordering::SeqCst) {
                    panic!("the first orb frame fails");
                }
                pixmap
            }
        }
        let mut rasterizer = super::OrbRasterizer::<FirstPanics>::default();
        let view = OrbView { phase: OrbPhase::Recording, ..Default::default() };
        assert!(rasterizer.image(view, 96).is_none());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !PANICKED.load(Ordering::SeqCst) {
            assert!(std::time::Instant::now() < deadline, "the first frame was never drawn");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // Another size is rasterized at once: the worker is still there.
        rasterizer.image(view, 97);
        while !rasterizer.poll() {
            assert!(std::time::Instant::now() < deadline, "the worker died with its first frame");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(rasterizer.image(view, 97).is_some());
    }
    #[test]
    fn unconsumed_result_never_blocks_the_latest_frame() {
        let mut rasterizer = OrbRasterizer::default();
        let mut view = OrbView {
            phase: OrbPhase::Recording,
            motion: true,
            ..Default::default()
        };
        rasterizer.image(view, 120);
        let wait_for = |r: &OrbRasterizer, time: f32| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                if r.ready
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|(job, _, _)| job.0.channels.time == time)
                {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "worker blocked on an obsolete result"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        wait_for(&rasterizer, 0.0);
        // Leave the first result unread while requesting a new frame.
        view.channels.time = 1.0;
        rasterizer.work.0.lock().unwrap().pending = Some(((view, 120), std::time::Instant::now()));
        rasterizer.work.1.notify_one();
        wait_for(&rasterizer, 1.0);
        assert!(rasterizer.poll());
        assert_eq!(rasterizer.frame_time(), Some(1.0));
        assert!(rasterizer.frame_age().unwrap() < std::time::Duration::from_secs(1));
    }
    #[test]
    fn motion_rasters_at_30_fps_and_new_phases_at_once() {
        use std::time::{Duration, Instant};
        let fast = Duration::from_millis(5);
        assert_eq!(raster_interval(OrbPhase::Recording, fast), ANIMATED_EVERY);
        assert_eq!(raster_interval(OrbPhase::Success, fast), SETTLING_EVERY);
        // A slow raster stretches the interval instead of filling a core.
        assert_eq!(raster_interval(OrbPhase::Recording, Duration::from_millis(40)), Duration::from_millis(80));

        let mut rasterizer = OrbRasterizer::default();
        let view = OrbView { phase: OrbPhase::Recording, motion: true, ..Default::default() };
        let t0 = Instant::now();
        assert!(rasterizer.due(&(view, 120), t0), "the first frame is never held back");
        rasterizer.requested = Some((view, 120));
        rasterizer.requested_at = Some(t0);
        let mut moved = view;
        moved.channels.time = 1.0;
        // At 60 Hz every second refresh, at 120 Hz every fourth.
        assert!(!rasterizer.due(&(moved, 120), t0 + Duration::from_millis(17)));
        assert!(rasterizer.due(&(moved, 120), t0 + Duration::from_millis(33)));
        // A new phase or size shows at once.
        let processing = OrbView { phase: OrbPhase::Processing, ..moved };
        assert!(rasterizer.due(&(processing, 120), t0 + Duration::from_millis(1)));
        assert!(rasterizer.due(&(moved, 80), t0 + Duration::from_millis(1)));
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Recording the screen for the control socket ([`nova_ipc::Request::Record`]):
//! what a test session of System Brain shows afterwards as a video.
//!
//! A recording is a capture session of an output (or a part of it) with
//! the pointer and the agent's halo drawn in. It asks for a frame only
//! when something changed since the last one ([`pace::Gate`]): the
//! scene, the pointer, the halo — not the wallpaper twinkling on its own —
//! and at most `fps_max` a second; the capture then waits for a frame in
//! which its region really changed, as `copy_with_damage` does, and says
//! what changed. Pixels go to the recording's writer thread
//! ([`writer`]), which scales them down, keeps the changed part and writes
//! PNGs; the main thread neither encodes nor touches the disk, and drops a
//! frame (counted, the next one whole) rather than wait for the writer.
//!
//! While nothing changes nothing runs: no timer, no capture. The loop
//! wakes for a recording only when a change waited out the frame rate's
//! pause, and once at its time limit. It ends when asked, when its client
//! goes (unless detached), or by itself at a limit ([`pace::over`]).
//!
//! A recording may have a video too ([`video`]): every change up to the
//! video's own frame rate, drawn into GPU buffers that `nova-recd`
//! encodes. Its summary waits for both the frames and the video.

mod frame;
mod pace;
mod video;
mod writer;

use crate::{
    screen::capture::{self, Captured, Failure, SessionId, Source, Target},
    state::NovaState,
};
use nova_core::OutputId;
use nova_ipc::{Message, Recorded};
use pace::{Gate, Keys, Limits, Stamp, Verdict};
pub use pace::MAX_FPS;
pub use video::VideoSpec;
use video::Video;
use smithay::reexports::calloop::channel::{self, Sender};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{atomic::Ordering, mpsc::TrySendError, mpsc::SyncSender, Arc},
    time::{Duration, Instant},
};
use writer::{Ending, Note, Shared, Shot};

/// Ended recordings whose summary is kept for a late `stop_recording`.
const KEEP_ENDED: usize = 16;
/// Recordings at once: a few agents, not a screen farm.
const MAX_LIVE: usize = 4;

/// What a [`nova_ipc::Request::Record`] asks for, checked.
#[derive(Debug, PartialEq)]
pub struct Spec {
    /// The frames come no oftener than this.
    pub every: Duration,
    pub max_size: u32,
    /// The frames folder, absolute.
    pub path: PathBuf,
    /// Not ended by its client going away.
    pub detach: bool,
    pub video: Option<VideoSpec>,
    /// The video is what was asked for: frames that ran out end the frames
    /// only ([`Limits::video_outlives`]). The user's own recording.
    pub video_outlives: bool,
}

#[derive(Default)]
pub struct Recordings {
    live: BTreeMap<u64, Recording>,
    ended: VecDeque<Recorded>,
    next_id: u64,
    /// The writers' notes, waking the loop; made with the first recording.
    notes: Option<Sender<Note>>,
}

struct Recording {
    /// The control socket client it belongs to; `None` when detached.
    client: Option<u64>,
    source: Source,
    output: OutputId,
    session: SessionId,
    gate: Gate,
    keys: Keys,
    limits: Limits,
    /// Closed (`None`) once the recording ends: the writer finishes then.
    jobs: Option<SyncSender<Shot>>,
    shared: Arc<Shared>,
    started: Instant,
    /// The capture clock's reading at the start.
    clock: Duration,
    frames: u64,
    dropped: u64,
    /// Its frames ran out and its video goes on: no more frames are asked for.
    frames_ended: bool,
    /// Clients waiting for its summary.
    waiters: Vec<u64>,
    video: Option<Video>,
    /// The frames are written; the summary waits for the video.
    written: Option<Recorded>,
}

impl Recordings {
    /// A recording of the screen runs.
    pub fn any(&self) -> bool {
        !self.live.is_empty()
    }
}

impl Recording {
    fn ending(&self) -> bool {
        self.jobs.is_none()
    }
}

impl NovaState {
    /// Start recording `source` for client `client` → its id. The writer
    /// thread makes the folder; a folder it cannot make ends the
    /// recording at once, and its summary says why.
    pub fn record_start(&mut self, client: u64, source: Source, spec: Spec) -> Result<u64, String> {
        let Source::Output { output, .. } = source else { return Err("only an output or a part of it is recorded".into()) };
        if self.record.live.values().filter(|r| !r.ending()).count() >= MAX_LIVE {
            return Err(format!("{MAX_LIVE} recordings run already"));
        }
        let notes = self.record_notes()?;
        self.record.next_id += 1;
        let id = self.record.next_id;
        let shared = Arc::new(Shared::default());
        let jobs = writer::spawn(id, spec.path.clone(), spec.max_size, shared.clone(), notes).map_err(|e| format!("recording: {e}"))?;
        let session = self.capture.new_session();
        tracing::info!(id, client, path = %spec.path.display(), every_ms = spec.every.as_millis() as u64, max_size = spec.max_size, video = spec.video.is_some(), "recording started");
        let video = spec.video.map(|v| self.record_video_start(id, &source, &spec.path, v));
        let limits = if spec.video_outlives { Limits::of(spec.detach).video_outlives() } else { Limits::of(spec.detach) };
        self.record.live.insert(
            id,
            Recording {
                client: (!spec.detach).then_some(client),
                source,
                output,
                session,
                gate: Gate::every(spec.every),
                keys: Keys::default(),
                limits,
                jobs: Some(jobs),
                shared,
                started: Instant::now(),
                clock: self.protocols.now(),
                frames: 0,
                dropped: 0,
                frames_ended: false,
                waiters: Vec::new(),
                video,
                written: None,
            },
        );
        // The first frame is asked for now, drawn with the next frame.
        self.record_tick(Instant::now());
        Ok(id)
    }

    /// Stop recording `id` for `client`: the summary now if it ended
    /// already, else `None` and the reply comes once the writer is done.
    pub fn record_stop(&mut self, client: u64, id: u64) -> Result<Option<Message>, String> {
        if let Some(done) = self.record.ended.iter().find(|r| r.id == id) {
            return Ok(Some(Message::Recorded(done.clone())));
        }
        let rec = self.record.live.get_mut(&id).ok_or_else(|| format!("no recording {id}"))?;
        rec.waiters.push(client);
        self.record_end(id, None);
        Ok(None)
    }

    /// A control socket client went away: its recordings end, and it waits
    /// for no summary any more.
    pub fn record_client_gone(&mut self, client: u64) {
        let theirs: Vec<u64> = self.record.live.iter().filter(|(_, r)| r.client == Some(client) && !r.ending()).map(|(id, _)| *id).collect();
        for r in self.record.live.values_mut() {
            r.waiters.retain(|&c| c != client);
        }
        for id in theirs {
            self.record_end(id, Some("its client went away".into()));
        }
    }

    /// Ask for the frames that are due. Runs after every dispatch, before
    /// the frame is drawn; costs nothing while nobody records.
    pub fn record_tick(&mut self, now: Instant) {
        if self.record.live.is_empty() {
            return;
        }
        let stamp = self.record_stamp(now);
        let ids: Vec<u64> = self.record.live.keys().copied().collect();
        for id in ids {
            let Some(rec) = self.record.live.get(&id).filter(|r| !r.ending()) else { continue };
            let output = rec.output;
            if self.record_at_limits(id, now) {
                continue;
            }
            if self.capture_output(output).is_err() {
                self.record_end(id, Some("the output is gone".into()));
                continue;
            }
            self.record_video_tick(id, now, stamp);
            if self.record.live.get(&id).is_none_or(|r| r.frames_ended) {
                continue;
            }
            // A look at the screen that found nothing changed in the
            // region gives way: the next change asks again (else a frame
            // where only the wallpaper twinkled would serve it).
            let looked = self.record.live.get(&id).is_some_and(|r| r.gate.queued() && r.frames + r.dropped > 0 && self.capture.waiting(r.session)) && !self.capture.kicked(output);
            let Some(rec) = self.record.live.get_mut(&id) else { continue };
            if looked {
                rec.gate.unqueue();
                let session = rec.session;
                self.capture.withdraw(session);
            }
            let Some(rec) = self.record.live.get_mut(&id) else { continue };
            if !rec.gate.poll(now, stamp) {
                continue;
            }
            // The first frame at once; later ones once their region changed.
            let wait_damage = rec.frames > 0 || rec.dropped > 0;
            let (source, session) = (rec.source, rec.session);
            if wait_damage {
                self.capture.kick(output);
            }
            self.capture(capture::Request {
                source,
                cursor: true,
                pointer: None,
                wait_damage,
                session: Some(session),
                size: None,
                target: Target::Memory,
                owner: None,
                done: Box::new(move |state, result| state.record_captured(id, result)),
            });
        }
    }

    /// When the loop must wake for recordings: a change waiting out the
    /// frame rate's pause, a time limit. `None` while nobody records.
    pub fn record_next(&self, now: Instant) -> Option<Instant> {
        if self.record.live.is_empty() {
            return None;
        }
        let stamp = self.record_stamp(now);
        self.record
            .live
            .values()
            .filter(|r| !r.ending())
            .flat_map(|r| {
                let frame = (!r.frames_ended).then(|| r.gate.wake_at(&stamp)).flatten();
                [frame, r.limits.ends_at(r.started), r.video.as_ref().and_then(|v| v.wake_at(&stamp))]
            })
            .flatten()
            .min()
    }

    fn record_stamp(&self, now: Instant) -> Stamp {
        let p = self.input.pointer_pos();
        let halo = self.agent.halo();
        Stamp { scene: self.frame.scene_changed_at(now), pointer: (p.x, p.y), halo: halo.alpha(now) > 0.0, fading: halo.fading(now) }
    }

    /// A frame of recording `id` was captured (or not): to its writer.
    fn record_captured(&mut self, id: u64, result: Result<Captured, Failure>) {
        let now = Instant::now();
        let Some(rec) = self.record.live.get_mut(&id).filter(|r| !r.ending()) else { return };
        rec.gate.taken(now);
        let captured = match result {
            Ok(c) => c,
            Err(Failure::Stopped) => return self.record_end(id, Some("the output is gone".into())),
            Err(why) => {
                tracing::debug!(id, ?why, "recording: a frame failed, trying again with the next change");
                return;
            }
        };
        let Some(rgba) = captured.pixels else { return };
        let size = (captured.size.w as u32, captured.size.h as u32);
        let t = captured.time.saturating_sub(rec.clock).as_millis() as u64;
        let damage: Vec<(i32, i32, i32, i32)> = captured.damage.iter().map(|r| (r.loc.x, r.loc.y, r.size.w, r.size.h)).collect();
        let changed = frame::changed_box(&damage, size, size).map_or(1.0, |b| frame::share(b, size));
        let whole = rec.keys.whole(t, size, changed);
        // Only a recording that is not ending (see above) still has its writer.
        let Some(jobs) = rec.jobs.as_ref() else {
            tracing::warn!(id, "recording: a frame came for a recording without a writer, dropped");
            return;
        };
        match jobs.try_send(Shot { t, size, rgba, damage, whole }) {
            Ok(()) => rec.frames += 1,
            Err(TrySendError::Full(_)) => {
                rec.dropped += 1;
                rec.keys.force();
                tracing::debug!(id, dropped = rec.dropped, "recording: the writer lags, a frame dropped");
            }
            Err(TrySendError::Disconnected(_)) => return self.record_end(id, Some("its writer stopped".into())),
        }
        if !self.record.live.contains_key(&id) {
            tracing::warn!(id, "recording: gone while its frame was handed over");
            return;
        }
        self.record_at_limits(id, now);
    }

    /// Recording `id` against its limits: whether it ended. One whose video
    /// outlives its frames ([`Limits::video_outlives`]) stops asking for
    /// frames instead, once, and goes on.
    fn record_at_limits(&mut self, id: u64, now: Instant) -> bool {
        let Some(rec) = self.record.live.get_mut(&id) else { return true };
        match rec.limits.judge(now - rec.started, rec.shared.bytes.load(Ordering::Relaxed), rec.frames, rec.video.is_some()) {
            Verdict::Within => false,
            Verdict::FramesEnd(why) => {
                if !rec.frames_ended {
                    rec.frames_ended = true;
                    rec.gate.unqueue();
                    let session = rec.session;
                    self.capture.withdraw(session);
                    tracing::info!(id, %why, "recording: no more frames, its video goes on");
                }
                false
            }
            Verdict::End(why) => {
                self.record_end(id, Some(why));
                true
            }
        }
    }

    /// End recording `id`: no more captures, and its writer finishes what
    /// is queued. `stopped`: why it ended by itself.
    pub(crate) fn record_end(&mut self, id: u64, stopped: Option<String>) {
        let Some(rec) = self.record.live.get_mut(&id).filter(|r| !r.ending()) else { return };
        let ending = Ending { stopped: stopped.clone(), dropped: rec.dropped, duration_ms: rec.started.elapsed().as_millis() as u64 };
        if let Ok(mut e) = rec.shared.ending.lock() {
            *e = ending;
        }
        // Closing the queue lets the writer finish.
        rec.jobs = None;
        let session = rec.session;
        self.capture.withdraw(session);
        self.capture.end_session(session);
        self.record_video_stop(id, None);
        tracing::info!(id, ?stopped, "recording ends");
    }

    /// The writers' notes: one failed, one is done.
    fn record_note(&mut self, note: Note) {
        match note {
            Note::Failed(id, why) => self.record_end(id, Some(why)),
            Note::Finished(recorded) => {
                let id = recorded.id;
                if let Some(rec) = self.record.live.get_mut(&id) {
                    rec.written = Some(recorded);
                }
                self.record_video_done(id);
            }
        }
    }

    /// The frames or the video of recording `id` are done: once both are,
    /// its summary goes to whoever waits.
    fn record_video_done(&mut self, id: u64) {
        let ready = self.record.live.get(&id).is_some_and(|r| r.written.is_some() && r.video.as_ref().is_none_or(|v| v.done));
        if !ready {
            return;
        }
        let Some(rec) = self.record.live.remove(&id) else { return };
        let Some(mut recorded) = rec.written else { return };
        recorded.video = rec.video.map(|v| Box::new(v.result()));
        for client in rec.waiters {
            self.ipc_reply(client, Message::Recorded(recorded.clone()));
        }
        self.screencast_done(&recorded);
        if self.record.ended.len() >= KEEP_ENDED {
            self.record.ended.pop_front();
        }
        self.record.ended.push_back(recorded);
    }

    /// The channel the writers report on, made with the first recording.
    fn record_notes(&mut self) -> Result<Sender<Note>, String> {
        if let Some(notes) = &self.record.notes {
            return Ok(notes.clone());
        }
        let (sender, notes) = channel::channel();
        self.loop_handle
            .insert_source(notes, |event, _, state| {
                if let channel::Event::Msg(note) = event {
                    state.record_note(note);
                }
            })
            .map_err(|e| format!("recording: {}", e.error))?;
        self.record.notes = Some(sender.clone());
        Ok(sender)
    }
}

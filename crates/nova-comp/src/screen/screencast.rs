// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Screen recordings the user starts from the ⇧⊞5 panel, as on a Mac:
//! the screen or an area, with the sound chosen on the panel and the rest
//! as Settings → Снимки и запись экрана say ([`crate::settings::RecordSettings`]);
//! the top bar shows the time it runs and stops it
//! ([`nova_shell_ui::ShellInput::recording`]). It is a recording of
//! [`crate::screen::record`] with a video: its few frames go to a folder of the
//! cache, the video, once written, to the recordings' folder as
//! «Запись экрана 2026-10-30 в 21.15.32.mp4». The frames are thrown away,
//! or, when Settings keep them for agents, go beside the video as
//! «… — для агентов» with their timeline ([`nova_record::digest`]).
//! One at a time.

use crate::{
    frame::clock::Redraw,
    ipc::handlers::capture::ShotOf,
    screen::record::{Spec, VideoSpec},
    screen::shot::Take,
    state::NovaState,
};
use nova_ipc::{Frame, Recorded, RecordedVideo};
use nova_record::video::{self, Audio};
use nova_screenshot::files::Kind;
use nova_shell_ui::RecSound;
use smithay::reexports::calloop::{
    channel,
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// The frames beside the video when nobody keeps them: few and small.
const FRAMES_EVERY: Duration = Duration::from_secs(1);
const FRAMES_SIZE: u32 = 640;
/// The panel's sounds in Settings' order ([`nova_settings::REC_SOUNDS`]).
pub const SOUNDS: [RecSound; 4] = [RecSound::Off, RecSound::Mic, RecSound::System, RecSound::Both];
/// The recording's owner: no client of the control socket (theirs count
/// from 1), so it ends only when stopped, with no 20 minute limit of a
/// detached one.
const OWNER: u64 = 0;
/// The top bar's clock goes on by the second.
const TICK: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Screencast {
    live: Option<Live>,
    /// Redraws the top bar's clock while a recording runs.
    tick: Option<RegistrationToken>,
    /// Videos moved into place, made with the first one.
    moved: Option<channel::Sender<Moved>>,
}

struct Live {
    id: u64,
    began: Instant,
    /// Ended: its video is being written.
    stopping: bool,
}

struct Moved {
    result: Result<PathBuf, String>,
    /// The frames kept for agents, or why they are not.
    frames: Option<Result<PathBuf, String>>,
}

/// What becomes of a recording's frames.
struct Keep {
    /// The title of their timeline.
    title: String,
    /// While the screen keeps changing, a frame at most this often.
    every_ms: u64,
    /// The video, as it came out: the frames' summary was written before it.
    video: RecordedVideo,
}

/// The panel's sound of the setting `name`.
pub fn sound_of(name: &str) -> RecSound {
    match Audio::parse(name) {
        Ok(Some(Audio::Mic)) => RecSound::Mic,
        Ok(Some(Audio::System)) => RecSound::System,
        Ok(Some(Audio::Both)) => RecSound::Both,
        _ => RecSound::Off,
    }
}

/// The setting's name of the panel's `sound`.
pub fn sound_name(sound: RecSound) -> String {
    audio(sound).map_or("off", Audio::name).into()
}

fn audio(sound: RecSound) -> Option<Audio> {
    match sound {
        RecSound::Off => None,
        RecSound::Mic => Some(Audio::Mic),
        RecSound::System => Some(Audio::System),
        RecSound::Both => Some(Audio::Both),
    }
}

/// «Запись экрана 2026-10-30 в 21.15.32.mp4», as the Mac names them.
fn file_name(time: jiff::civil::DateTime) -> String {
    time.strftime("Запись экрана %Y-%m-%d в %H.%M.%S.mp4").to_string()
}

/// `name` in `dir`, or with « (2)», « (3)»… before the extension if taken.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "mp4"));
    std::iter::once(dir.join(name)).chain((2..).map(|n| dir.join(format!("{stem} ({n}).{ext}")))).find(|p| !p.exists()).expect("an unending list")
}

/// The video of the frames folder `frames` into `dir` as `name`; the frames
/// away, or beside it for agents when `keep` says so.
fn move_video(frames: &Path, dir: &Path, name: &str, keep: Option<&Keep>) -> Moved {
    let from = frames.join(video::FILE);
    let moved = std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display())).and_then(|()| {
        let to = free_path(dir, name);
        if std::fs::rename(&from, &to).is_err() {
            // Another file system: copied over.
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
            let _ = std::fs::remove_file(&from);
        }
        Ok(to)
    });
    let kept = match (&moved, keep) {
        (Ok(video), Some(keep)) => Some(keep_frames(frames, video, keep)),
        _ => None,
    };
    // Moved for agents but not told (no timeline): the frames stay there.
    if !matches!(kept, Some(Ok(_))) && frames.exists() {
        if let Err(e) = std::fs::remove_dir_all(frames) {
            tracing::warn!(error = %e, dir = %frames.display(), "screen recording: its frames stay");
        }
    }
    Moved { result: moved, frames: kept }
}

/// The frames folder beside `video` as «\<video> — для агентов», with the
/// pictures and timeline a model reads.
fn keep_frames(frames: &Path, video: &Path, keep: &Keep) -> Result<PathBuf, String> {
    let stem = video.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned());
    let dir = video.with_file_name(format!("{stem} — для агентов"));
    if std::fs::rename(frames, &dir).is_err() {
        copy_dir(frames, &dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let _ = std::fs::remove_dir_all(frames);
    }
    point_summary(&dir, video, &keep.video);
    let rules = nova_record::digest::Rules { every_ms: keep.every_ms.max(1000), ..Default::default() };
    let opts = nova_record::digest::Options { title: keep.title.clone(), rules };
    nova_record::digest::digest(&dir, &dir, &opts)?;
    Ok(dir)
}

/// The summary of the frames moved to `dir` names where they are now, not
/// the cache they were written to, and the video at `video` (`made`).
fn point_summary(dir: &Path, video: &Path, made: &RecordedVideo) {
    let file = dir.join(nova_record::index::SUMMARY);
    let Ok(mut recorded) = std::fs::read(&file).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<Recorded>(&b).map_err(|e| e.to_string())) else { return };
    recorded.path = dir.display().to_string();
    recorded.video = Some(Box::new(RecordedVideo { path: video.display().to_string(), ..made.clone() }));
    if let Err(e) = serde_json::to_string_pretty(&recorded).map_err(|e| e.to_string()).and_then(|s| std::fs::write(&file, s).map_err(|e| e.to_string())) {
        tracing::warn!(error = %e, "screen recording: its summary keeps the old paths");
    }
}

/// `from`'s files into a new folder `to` (frames folders have no others).
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

impl NovaState {
    /// Seconds the user's recording runs, for the top bar.
    pub fn screencast_seconds(&self) -> Option<u64> {
        self.screencast.live.as_ref().map(|l| l.began.elapsed().as_secs())
    }

    /// Record `take` (the screen or an area) as the panel says.
    pub fn screencast_start(&mut self, take: Take) {
        if self.screencast.live.is_some() {
            return self.toast("Запись экрана уже идёт");
        }
        let of = match take {
            Take::Output(o) => ShotOf::Output(o),
            Take::Region(o, r) => ShotOf::Region(o, Frame { x: r.x, y: r.y, w: r.w, h: r.h }),
            Take::Window { .. } => return,
        };
        let now = nova_time::local_now();
        let frames = nova_paths::xdg::cache_home().join("nova").join("screencast").join(now.strftime("%Y%m%d-%H%M%S").to_string());
        let sound = sound_of(&self.settings.screenshots().sound);
        let rec = self.settings.recording();
        let (every, max_size) = match rec.frames {
            true => (Duration::from_secs(rec.frames_every.into()), rec.frames_size),
            false => (FRAMES_EVERY, FRAMES_SIZE),
        };
        let spec = Spec {
            every,
            max_size,
            path: frames,
            detach: false,
            video_outlives: true,
            video: Some(VideoSpec { fps: rec.fps, max_size: 0, codec: video::Codec::parse(&rec.codec), audio: audio(sound), cursor: rec.cursor }),
        };
        let started = self.shot_source(&of).and_then(|source| self.record_start(OWNER, source, spec));
        match started {
            Ok(id) => {
                tracing::info!(id, ?sound, "screen recording started");
                self.screencast.live = Some(Live { id, began: Instant::now(), stopping: false });
                self.screencast_arm();
                self.frame.redraw(Redraw::Shot);
            }
            Err(why) => {
                tracing::warn!(%why, "screen recording did not start");
                self.toast(format!("Запись не началась: {why}"));
            }
        }
    }

    /// The top bar's stop button.
    pub fn screencast_stop(&mut self) {
        let Some(live) = self.screencast.live.as_mut().filter(|l| !l.stopping) else { return };
        live.stopping = true;
        let id = live.id;
        self.record_end(id, None);
    }

    /// Recording `id` is written, frames and video: the user's goes into place.
    pub(crate) fn screencast_done(&mut self, recorded: &Recorded) {
        if self.screencast.live.as_ref().is_none_or(|l| l.id != recorded.id) {
            return;
        }
        self.screencast.live = None;
        if let Some(token) = self.screencast.tick.take() {
            self.loop_handle.remove(token);
        }
        self.frame.redraw(Redraw::Shot);
        let frames = PathBuf::from(&recorded.path);
        let Some(v) = recorded.video.as_deref().filter(|v| v.frames > 0) else {
            let why = recorded.video.as_deref().and_then(|v| v.error.clone()).unwrap_or_else(|| "ни одного кадра".into());
            self.toast(format!("Видео не записалось: {why}"));
            let _ = nova_panic::spawn("nova-screencast-clean", move || {
                let _ = std::fs::remove_dir_all(frames);
            });
            return;
        };
        if let Some(e) = &v.audio_error {
            tracing::warn!(error = %e, "screen recording: its sound");
        }
        let Some(sender) = self.screencast_channel() else { return };
        let dir = Kind::Videos.folder(self.settings.recording().folder.as_deref());
        let name = file_name(nova_time::local_now());
        let rec = self.settings.recording();
        let keep = rec.frames.then(|| Keep { title: name.trim_end_matches(".mp4").to_string(), every_ms: u64::from(rec.frames_every) * 1000, video: v.clone() });
        let spawned = nova_panic::spawn("nova-screencast-move", move || {
            let _ = sender.send(move_video(&frames, &dir, &name, keep.as_ref()));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "screen recording: cannot move its video");
        }
    }

    fn screencast_moved(&mut self, m: Moved) {
        if let Some(Err(why)) = &m.frames {
            tracing::warn!(%why, "screen recording: no frames for agents");
        }
        match m.result {
            Ok(path) => {
                tracing::info!(path = %path.display(), "screen recording saved");
                let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                let agents = if matches!(m.frames, Some(Ok(_))) { " и кадры для агентов" } else { "" };
                self.toast(format!("Запись сохранена: {name}{agents}"));
            }
            Err(why) => {
                tracing::warn!(%why, "screen recording not saved");
                self.toast(format!("Запись не сохранилась: {why}"));
            }
        }
    }

    fn screencast_channel(&mut self) -> Option<channel::Sender<Moved>> {
        if self.screencast.moved.is_none() {
            let (sender, moved) = channel::channel();
            let inserted = self.loop_handle.insert_source(moved, |event, _, state| {
                if let channel::Event::Msg(m) = event {
                    state.screencast_moved(m);
                }
            });
            match inserted {
                Ok(_) => self.screencast.moved = Some(sender),
                Err(err) => tracing::warn!(error = %err.error, "screen recordings cannot be saved"),
            }
        }
        self.screencast.moved.clone()
    }

    /// The top bar's clock: a redraw each second while the recording runs.
    fn screencast_arm(&mut self) {
        if self.screencast.tick.is_some() {
            return;
        }
        let armed = self.loop_handle.insert_source(Timer::from_duration(TICK), |_, _, state| {
            if state.screencast.live.is_none() {
                state.screencast.tick = None;
                return TimeoutAction::Drop;
            }
            state.frame.redraw(Redraw::Shot);
            TimeoutAction::ToDuration(TICK)
        });
        match armed {
            Ok(token) => self.screencast.tick = Some(token),
            Err(err) => tracing::warn!(error = %err.error, "screen recording: the top bar's clock stands"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_go_to_the_settings_and_back() {
        for s in [RecSound::Off, RecSound::Mic, RecSound::System, RecSound::Both] {
            assert_eq!(sound_of(&sound_name(s)), s);
        }
        assert_eq!(sound_of(""), RecSound::Off);
        assert_eq!(sound_of("loud"), RecSound::Off);
    }

    #[test]
    fn a_video_is_named_as_on_a_mac_and_never_overwrites() {
        let t = jiff::civil::date(2026, 10, 30).at(21, 15, 2, 0);
        assert_eq!(file_name(t), "Запись экрана 2026-10-30 в 21.15.02.mp4");
        let dir = std::env::temp_dir().join(format!("nova-screencast-{}", std::process::id()));
        let frames = dir.join("frames");
        std::fs::create_dir_all(&frames).unwrap();
        std::fs::write(frames.join(video::FILE), b"mp4").unwrap();
        std::fs::write(dir.join("a.mp4"), b"old").unwrap();
        let m = move_video(&frames, &dir, "a.mp4", None);
        let to = m.result.unwrap();
        assert_eq!(to, dir.join("a (2).mp4"));
        assert_eq!(std::fs::read(&to).unwrap(), b"mp4");
        assert!(!frames.exists() && m.frames.is_none(), "the frames go");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn frames_kept_for_agents_go_beside_the_video_and_say_where_they_are() {
        let dir = std::env::temp_dir().join(format!("nova-screencast-keep-{}", std::process::id()));
        let frames = dir.join("cache");
        std::fs::create_dir_all(&frames).unwrap();
        std::fs::write(frames.join(video::FILE), b"mp4").unwrap();
        // Written before the video was done: no video in it.
        let summary = Recorded { path: frames.display().to_string(), ..Default::default() };
        std::fs::write(frames.join(nova_record::index::SUMMARY), serde_json::to_string(&summary).unwrap()).unwrap();
        let keep = Keep { title: "v".into(), every_ms: 2000, video: RecordedVideo { frames: 7, ..Default::default() } };
        let m = move_video(&frames, &dir, "v.mp4", Some(&keep));
        let kept = dir.join("v — для агентов");
        assert!(kept.is_dir() && !frames.exists(), "the frames moved beside the video");
        assert!(matches!(m.frames, Some(Err(_))), "no frames index here: no timeline, and it says so");
        let read: Recorded = serde_json::from_slice(&std::fs::read(kept.join(nova_record::index::SUMMARY)).unwrap()).unwrap();
        assert_eq!(read.path, kept.display().to_string());
        let v = read.video.expect("the video named");
        assert_eq!((v.path, v.frames), (dir.join("v.mp4").display().to_string(), 7));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Screenshots and recordings for scripts and agents: what is asked is
//! checked on the domain before a frame is spent ([`decide`]), then taken
//! with the next frame (`crate::ipc::shot`, `crate::screen::record`).

use super::{Answer, Asker, Handler};
use crate::ipc::handle::{output_id, window, View};
use crate::state::NovaState;
use nova_core::{OutputId, WindowId};
use nova_ipc::{Frame, Message, Request};
use nova_record::video::{self, Codec};
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub struct Shot {
    pub of: ShotOf,
    /// Where to write the PNG; without it the PNG goes into the reply.
    pub path: Option<PathBuf>,
    pub cursor: bool,
    /// Longest side of the PNG, scaled down to fit.
    pub max_size: Option<u32>,
    /// Also kept as the user's screenshots are, in their folder.
    pub save: bool,
}

#[derive(Debug, PartialEq)]
pub enum ShotOf {
    Output(OutputId),
    /// A part of an output, in the shared logical space.
    Region(OutputId, Frame),
    /// `framed`: with NovaOS's frame and shadow ([`crate::screen::capture::Source::Framed`]).
    Window { id: WindowId, framed: bool },
}

/// What is to be taken.
#[derive(Debug, PartialEq)]
pub enum Take {
    /// A screenshot: taken with the next frame, answered once its PNG is made.
    Shot(Shot),
    /// A recording of an output or a part of it ([`crate::screen::record`]).
    Record(ShotOf, crate::screen::record::Spec),
}

/// What capture needs of the compositor.
pub(crate) trait Captures: View {
    /// Take `shot`; its reply comes once its PNG is made.
    fn screenshot(&mut self, asker: Asker, shot: Shot) -> Result<(), String>;
    /// Start recording `of`: the recording's id.
    fn record(&mut self, asker: Asker, of: ShotOf, spec: crate::screen::record::Spec) -> Result<u64, String>;
    /// The summary now, `None` when it comes once every frame is written.
    fn stop_recording(&mut self, asker: Asker, id: u64) -> Result<Option<Message>, String>;
}

pub(crate) struct Capture;

impl<S: Captures> Handler<S> for Capture {
    fn name(&self) -> &'static str {
        "capture"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Screenshot { .. } | Request::Record { .. } | Request::StopRecording { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        if let Request::StopRecording { id } = req {
            return state.stop_recording(asker, id).map_or_else(Answer::error, Answer::now_or_later);
        }
        match decide(&*state, req) {
            Err(message) => Answer::error(message),
            Ok(Take::Shot(shot)) => Answer::later(state.screenshot(asker, shot)),
            Ok(Take::Record(of, spec)) => Answer::of(state.record(asker, of, spec).map(|id| Message::Recording { id })),
        }
    }
}

/// The pause between frames at `fps` a second.
fn per_second(fps: u32) -> std::time::Duration {
    std::time::Duration::from_secs(1) / fps.max(1)
}

/// Check `req`, a screenshot or a recording, against the desktop; an error
/// is the refusal sent back.
pub fn decide(view: &impl View, req: Request) -> Result<Take, String> {
    let d = view.desktop();
    match req {
        Request::Record { output, region, fps_max, max_size, path, detach, video } => {
            let output = output.map(|name| output_id(d, &name)).transpose()?;
            let of = match region {
                None => ShotOf::Output(output.unwrap_or(d.active_output())),
                Some(f) if [f.x, f.y, f.w, f.h].iter().all(|v| v.is_finite()) && f.w > 0.0 && f.h > 0.0 => {
                    let middle = d.output_at((f.x + f.w / 2.0) as f64, (f.y + f.h / 2.0) as f64);
                    ShotOf::Region(output.or(middle).unwrap_or(d.active_output()), f)
                }
                Some(_) => return Err("a region is four finite numbers with a positive size".into()),
            };
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err("the path must be absolute: the compositor runs in a directory of its own".into());
            }
            if max_size < 64 {
                return Err("max_size is the longest side of a frame: 64 px at least".into());
            }
            let video = video
                .map(|v| {
                    let codec = v.codec.as_deref().map(|c| Codec::parse(c).ok_or(format!("the video codec is h264 or hevc, not {c}"))).transpose()?;
                    let fps = if v.fps == 0 { video::DEFAULT_FPS } else { v.fps.min(video::MAX_FPS) };
                    let audio = v.audio.as_deref().map(video::Audio::parse).transpose()?.flatten();
                    Ok::<_, String>(crate::screen::record::VideoSpec { fps, max_size: v.max_size, codec, audio, cursor: true })
                })
                .transpose()?;
            Ok(Take::Record(of, {
                let every = per_second(fps_max.clamp(1, crate::screen::record::MAX_FPS));
                crate::screen::record::Spec { every, max_size, path, detach, video, video_outlives: false }
            }))
        }
        Request::Screenshot { window: id, frame, region, output, path, cursor, max_size, save } => {
            let output = output.map(|name| output_id(d, &name)).transpose()?;
            let of = match (id, region) {
                (Some(_), Some(_)) => return Err("a screenshot is of a window or of a region, not both".into()),
                (Some(id), None) => {
                    let w = window(d, id)?;
                    let shown = d.output(w.output).is_some_and(|o| o.active_workspace() == w.workspace);
                    if frame && !shown {
                        return Err(format!("window {id} is on desktop {}: its frame is drawn where it is shown, show it first", w.workspace + 1));
                    }
                    ShotOf::Window { id: w.id, framed: frame }
                }
                (None, Some(f)) if [f.x, f.y, f.w, f.h].iter().all(|v| v.is_finite()) && f.w > 0.0 && f.h > 0.0 => {
                    // The output under the region's middle, unless one is named.
                    let middle = d.output_at((f.x + f.w / 2.0) as f64, (f.y + f.h / 2.0) as f64);
                    ShotOf::Region(output.or(middle).unwrap_or(d.active_output()), f)
                }
                (None, _) if frame => return Err("frame is for a window".into()),
                (None, Some(_)) => return Err("a region is four finite numbers with a positive size".into()),
                (None, None) => ShotOf::Output(output.unwrap_or(d.active_output())),
            };
            let path = path.map(PathBuf::from);
            if path.as_ref().is_some_and(|p| !p.is_absolute()) {
                return Err("the path must be absolute: the compositor runs in a directory of its own".into());
            }
            if save && path.is_some() {
                return Err("a screenshot goes to a path or to the screenshots folder, not both".into());
            }
            Ok(Take::Shot(Shot { of, path, cursor, max_size, save }))
        }
        _ => Err("not a screenshot or a recording".into()),
    }
}

impl Captures for NovaState {
    fn screenshot(&mut self, asker: Asker, shot: Shot) -> Result<(), String> {
        self.ipc_screenshot(asker.id, shot)
    }

    fn record(&mut self, asker: Asker, of: ShotOf, spec: crate::screen::record::Spec) -> Result<u64, String> {
        self.shot_source(&of).and_then(|source| self.record_start(asker.id, source, spec))
    }

    fn stop_recording(&mut self, asker: Asker, id: u64) -> Result<Option<Message>, String> {
        self.record_stop(asker.id, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::handle::tests::{fake, Fake};
    use nova_core::{Command, Rect};

    #[test]
    fn recordings_are_checked_before_one_starts() {
        let f = fake();
        let out = f.desktop.active_output();
        let rec = |region: Option<Frame>, fps_max: u32, max_size: u32, path: &str| decide(&f, Request::Record { output: None, region, fps_max, max_size, path: path.into(), detach: false, video: None });
        let spec = |fps: u32| crate::screen::record::Spec { every: per_second(fps), max_size: 1280, path: "/tmp/rec".into(), detach: false, video: None, video_outlives: false };
        assert_eq!(rec(None, 8, 1280, "/tmp/rec"), Ok(Take::Record(ShotOf::Output(out), spec(8))));
        assert_eq!(rec(None, 500, 1280, "/tmp/rec"), Ok(Take::Record(ShotOf::Output(out), spec(crate::screen::record::MAX_FPS))), "the frame rate is capped");
        let part = Frame { x: 10.0, y: 10.0, w: 300.0, h: 200.0 };
        assert_eq!(rec(Some(part), 0, 1280, "/tmp/rec"), Ok(Take::Record(ShotOf::Region(out, part), spec(1))));
        assert!(rec(None, 8, 1280, "rec").unwrap_err().contains("absolute"));
        assert!(rec(None, 8, 10, "/tmp/rec").is_err());
        assert!(rec(Some(Frame { w: 0.0, ..part }), 8, 1280, "/tmp/rec").is_err());
        assert!(decide(&f, Request::Record { output: Some("NOPE-1".into()), region: None, fps_max: 8, max_size: 1280, path: "/tmp/r".into(), detach: true, video: None }).is_err());
        let with = |v: nova_ipc::RecordVideo| decide(&f, Request::Record { output: None, region: None, fps_max: 8, max_size: 1280, path: "/tmp/rec".into(), detach: false, video: Some(v) });
        let Ok(Take::Record(_, s)) = with(nova_ipc::RecordVideo::default()) else { panic!("a video with defaults") };
        assert_eq!(s.video, Some(crate::screen::record::VideoSpec { fps: 60, max_size: 0, codec: None, audio: None, cursor: true }));
        let Ok(Take::Record(_, s)) = with(nova_ipc::RecordVideo { fps: 500, codec: Some("hevc".into()), ..Default::default() }) else { panic!("a capped video") };
        assert_eq!(s.video, Some(crate::screen::record::VideoSpec { fps: 120, max_size: 0, codec: Some(Codec::Hevc), audio: None, cursor: true }));
        let Ok(Take::Record(_, s)) = with(nova_ipc::RecordVideo { audio: Some("both".into()), ..Default::default() }) else { panic!("a video with sound") };
        assert_eq!(s.video.and_then(|v| v.audio), Some(video::Audio::Both));
        assert!(with(nova_ipc::RecordVideo { audio: Some("loud".into()), ..Default::default() }).unwrap_err().contains("loud"));
        assert!(with(nova_ipc::RecordVideo { codec: Some("av1".into()), ..Default::default() }).unwrap_err().contains("av1"));
    }

    #[test]
    fn screenshots_are_checked_before_a_frame_is_spent() {
        let mut f = fake();
        let (files, _) = f.desktop.open("Файлы", "nova-files", None);
        let (foot, _) = f.desktop.open("~", "foot", None);
        fn shot(f: &Fake, window: Option<u64>, region: Option<Frame>, path: Option<&str>) -> Result<Take, String> {
            decide(f, Request::Screenshot { window, frame: false, region, output: None, path: path.map(Into::into), cursor: false, max_size: None, save: false })
        }
        let out = f.desktop.active_output();
        assert_eq!(shot(&f, None, None, None), Ok(Take::Shot(Shot { of: ShotOf::Output(out), path: None, cursor: false, max_size: None, save: false })));
        assert_eq!(
            shot(&f, Some(foot.0), None, Some("/tmp/foot.png")),
            Ok(Take::Shot(Shot { of: ShotOf::Window { id: foot, framed: false }, path: Some("/tmp/foot.png".into()), cursor: false, max_size: None, save: false }))
        );
        let region = Frame { x: 10.0, y: 20.0, w: 300.0, h: 200.0 };
        assert_eq!(shot(&f, None, Some(region), None), Ok(Take::Shot(Shot { of: ShotOf::Region(out, region), path: None, cursor: false, max_size: None, save: false })));
        assert!(shot(&f, Some(foot.0), Some(region), None).is_err(), "a window or a region");
        assert!(shot(&f, None, Some(Frame { w: 0.0, ..region }), None).is_err());
        assert!(shot(&f, None, Some(Frame { x: f32::INFINITY, ..region }), None).is_err());
        assert_eq!(shot(&f, Some(42), None, None), Err("no window 42".into()));
        assert!(shot(&f, None, None, Some("shot.png")).is_err(), "the compositor's directory is not the client's");
        f.desktop.apply(Command::MoveToWorkspace { id: files, workspace: 1 });
        assert!(shot(&f, Some(files.0), None, None).is_ok());
        let framed = Request::Screenshot { window: Some(files.0), frame: true, region: None, output: None, path: None, cursor: false, max_size: None, save: false };
        assert!(decide(&f, framed).unwrap_err().contains("desktop 2"));
        f.desktop.apply(Command::MoveToWorkspace { id: foot, workspace: 2 });
        assert!(shot(&f, Some(foot.0), None, None).is_ok(), "an app's window is drawn from its own surfaces, wherever it is");
    }

    #[test]
    fn a_region_is_taken_from_the_output_under_its_middle() {
        let mut f = fake();
        f.desktop.add_output("HDMI-A-1", Rect::new(0.0, 0.0, 1920.0, 1080.0), Rect::new(12.0, 50.0, 1896.0, 934.0));
        let (dp, _) = f.desktop.add_output("DP-1", Rect::new(1920.0, 0.0, 1280.0, 1024.0), Rect::new(1932.0, 50.0, 1256.0, 962.0));
        let region = Frame { x: 2000.0, y: 100.0, w: 200.0, h: 100.0 };
        let req = Request::Screenshot { window: None, frame: false, region: Some(region), output: None, path: None, cursor: false, max_size: None, save: false };
        assert!(matches!(decide(&f, req), Ok(Take::Shot(Shot { of: ShotOf::Region(o, _), .. })) if o == dp));
    }
}

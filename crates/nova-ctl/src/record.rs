// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Recording the screen from the command line ([`nova_ipc::Request::Record`]):
//! `record start` leaves a recording running in the compositor (it goes on
//! after `nova-ctl` exits), `record stop` ends it and turns its frames
//! into `player.html` and `session.apng` ([`nova_record::build`]) and a
//! timeline for a model, `timeline.md` with pictures in `llm/`
//! ([`nova_record::digest`]); `record digest` makes that one again.

use nova_ipc::{Frame, RecordVideo, Request, DEFAULT_RECORD_FPS, DEFAULT_RECORD_SIZE};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "       nova-ctl record start [--fps N] [--size PX] [--output NAME] [--region X,Y,W,H]
                             [--video [--video-fps N] [--video-size PX] [--codec h264|hevc]
                             [--audio mic|system|both]] DIR
                                            record the screen into DIR: a frame only when it changed, at most
                                            N a second (8), longest side PX (1280); goes on after nova-ctl
                                            exits, prints its ID; stops by itself after 20 min or 2 GB;
                                            --video: DIR/video.mp4 too, up to 60 frames a second, encoded on
                                            the GPU (nova-recd); --audio: with sound from the microphone, from
                                            what the machine plays, or both
       nova-ctl record stop ID [--frames-only]
                                            end it; DIR gets player.html, session.apng and timeline.md
       nova-ctl record digest DIR [--max N]
                                            timeline.md and llm/ for a model again: N pictures at most (40)";

pub const COMMANDS: [&str; 1] = ["record"];

#[derive(Debug, PartialEq)]
enum Op {
    Start { dir: PathBuf, fps: u32, size: u32, output: Option<String>, region: Option<Frame>, video: Option<RecordVideo> },
    Stop { id: u64, player: bool },
    Digest { dir: PathBuf, max: usize },
}

/// Pictures a timeline for a model has at most, unless asked.
const MAX_FRAMES: usize = 40;

fn parse(args: &[&str]) -> Result<Op, String> {
    let usage = || format!("usage: {}", USAGE.trim_start());
    let num = |s: &str| s.parse::<u32>().map_err(|_| format!("not a number: {s}"));
    match args {
        ["start", rest @ ..] => {
            let (mut fps, mut size, mut output, mut region, mut dir) = (DEFAULT_RECORD_FPS, DEFAULT_RECORD_SIZE, None, None, None);
            let (mut video, mut video_asked) = (RecordVideo::default(), false);
            let mut rest = rest;
            while let [word, more @ ..] = rest {
                rest = more;
                match (*word, more) {
                    ("--fps", [v, more @ ..]) => (fps, rest) = (num(v)?, more),
                    ("--size", [v, more @ ..]) => (size, rest) = (num(v)?, more),
                    ("--output", [v, more @ ..]) => (output, rest) = (Some(v.to_string()), more),
                    ("--region", [r, more @ ..]) => {
                        let v: Vec<f32> = r.split(',').map(|s| s.parse::<f32>().map_err(|_| format!("not a number: {s}"))).collect::<Result<_, _>>()?;
                        let [x, y, w, h] = v[..] else { return Err(format!("--region X,Y,W,H, not {r}")) };
                        (region, rest) = (Some(Frame { x, y, w, h }), more);
                    }
                    ("--video", _) => video_asked = true,
                    ("--video-fps", [v, more @ ..]) => (video.fps, rest) = (num(v)?, more),
                    ("--video-size", [v, more @ ..]) => (video.max_size, rest) = (num(v)?, more),
                    ("--codec", [v, more @ ..]) => (video.codec, rest) = (Some(v.to_string()), more),
                    ("--audio", [v, more @ ..]) => {
                        nova_record::video::Audio::parse(v)?;
                        (video.audio, rest) = (Some(v.to_string()), more);
                    }
                    (flag, _) if flag.starts_with("--") => return Err(usage()),
                    (path, _) if dir.is_none() => dir = Some(std::path::absolute(path).map_err(|e| format!("{path}: {e}"))?),
                    _ => return Err(usage()),
                }
            }
            let video = (video_asked || video != RecordVideo::default()).then_some(video);
            Ok(Op::Start { dir: dir.ok_or_else(usage)?, fps, size, output, region, video })
        }
        ["stop", id] => Ok(Op::Stop { id: id.parse().map_err(|_| usage())?, player: true }),
        ["stop", id, "--frames-only"] => Ok(Op::Stop { id: id.parse().map_err(|_| usage())?, player: false }),
        ["digest", dir] => Ok(Op::Digest { dir: dir.into(), max: MAX_FRAMES }),
        ["digest", dir, "--max", n] => Ok(Op::Digest { dir: dir.into(), max: n.parse().map_err(|_| format!("not a number: {n}"))? }),
        _ => Err(usage()),
    }
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let op = parse(args)?;
    if let Op::Digest { dir, max } = &op {
        return digest(dir, *max);
    }
    let mut c = crate::comp::connect()?;
    match op {
        Op::Start { dir, fps, size, output, region, video } => {
            let req = Request::Record { output, region, fps_max: fps, max_size: size, path: dir.to_string_lossy().into_owned(), detach: true, video };
            let id = c.record(&req).map_err(|e| e.to_string())?;
            println!("{id}");
            Ok(())
        }
        Op::Stop { id, player } => {
            let r = c.stop_recording(id).map_err(|e| e.to_string())?;
            let why = r.stopped.as_deref().map_or(String::new(), |s| format!(", stopped by itself: {s}"));
            println!("{} frame(s), {} dropped, {:.1} s, {}×{}, {} KB in {}{why}", r.frames, r.dropped, r.duration_ms as f64 / 1000.0, r.width, r.height, r.bytes / 1024, r.path);
            if let Some(v) = &r.video {
                let mut why = v.error.as_deref().map_or(String::new(), |e| format!(" ({e})"));
                if let Some(a) = &v.audio {
                    why.push_str(&format!(", sound {a}{}", v.audio_error.as_deref().map_or(String::new(), |e| format!(": {e}"))));
                }
                println!("video: {} frame(s), {} dropped, {} {}×{}, {} KB, {}{why}", v.frames, v.dropped, v.codec, v.width, v.height, v.bytes / 1024, v.path);
            }
            if player {
                let dir = Path::new(&r.path);
                let title = format!("Запись экрана · {}", dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()));
                let built = nova_record::build(dir, dir, &nova_record::Options { title, ..Default::default() })?;
                println!("{}", built.player.display());
                match built.apng {
                    Ok((path, bytes)) => println!("{} ({} KB)", path.display(), bytes / 1024),
                    Err(why) => println!("no APNG: {why}"),
                }
                digest(dir, MAX_FRAMES)?;
            }
            Ok(())
        }
        Op::Digest { .. } => unreachable!("answered above"),
    }
}

/// The timeline for a model of the frames folder `dir`, in it.
fn digest(dir: &Path, max: usize) -> Result<(), String> {
    let title = format!("Запись экрана · {}", dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()));
    let rules = nova_record::digest::Rules { max_frames: max, ..Default::default() };
    let d = nova_record::digest::digest(dir, dir, &nova_record::digest::Options { title, rules })?;
    println!("{} ({} pictures {}×{}, about {} tokens)", d.markdown.display(), d.images, d.size.0, d.size.1, d.tokens);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_become_recordings() {
        assert_eq!(
            parse(&["start", "/tmp/rec"]),
            Ok(Op::Start { dir: "/tmp/rec".into(), fps: 8, size: 1280, output: None, region: None, video: None })
        );
        assert_eq!(
            parse(&["start", "--fps", "4", "--size", "960", "--region", "0,0,800,600", "--output", "DP-1", "/tmp/rec"]),
            Ok(Op::Start { dir: "/tmp/rec".into(), fps: 4, size: 960, output: Some("DP-1".into()), region: Some(Frame { x: 0.0, y: 0.0, w: 800.0, h: 600.0 }), video: None })
        );
        let with = |codec: Option<&str>, fps| Some(RecordVideo { fps, max_size: 0, codec: codec.map(String::from), audio: None });
        assert!(matches!(parse(&["start", "--audio", "both", "/tmp/rec"]), Ok(Op::Start { video: Some(v), .. }) if v.audio.as_deref() == Some("both")));
        assert!(parse(&["start", "--audio", "loud", "/tmp/rec"]).is_err());
        assert!(matches!(parse(&["start", "--video", "/tmp/rec"]), Ok(Op::Start { video, .. }) if video == with(None, 0)));
        assert!(matches!(parse(&["start", "--codec", "hevc", "--video-fps", "30", "/tmp/rec"]), Ok(Op::Start { video, .. }) if video == with(Some("hevc"), 30)));
        assert!(matches!(parse(&["start", "rel"]), Ok(Op::Start { dir, .. }) if dir.is_absolute()));
        assert_eq!(parse(&["stop", "3"]), Ok(Op::Stop { id: 3, player: true }));
        assert_eq!(parse(&["stop", "3", "--frames-only"]), Ok(Op::Stop { id: 3, player: false }));
        assert_eq!(parse(&["digest", "/tmp/rec"]), Ok(Op::Digest { dir: "/tmp/rec".into(), max: 40 }));
        assert_eq!(parse(&["digest", "/tmp/rec", "--max", "5"]), Ok(Op::Digest { dir: "/tmp/rec".into(), max: 5 }));
        for bad in [&["start"][..], &["start", "--fps", "x", "/d"], &["start", "/a", "/b"], &["start", "--loud", "/d"], &["stop", "x"], &["pause"]] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}

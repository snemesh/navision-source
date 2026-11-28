// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-recd`: the video of a screen recording, encoded on the GPU's
//! video engine in a process apart from the compositor — an encoder that
//! hangs or crashes costs the video, not the session.
//!
//! The compositor starts it for a recording with its frame buffers as
//! descriptors 3, 4, … and speaks `nova_record::video` on stdin and
//! stdout: the start, then which buffer holds a new frame; it answers which
//! buffer is free again, and at the end how the file came out
//! ([`encode`]).

mod audio;
mod encode;

use encode::Encoder;
use nova_record::video::{Event, Request, Start, VERSION};
use std::io::{BufRead, BufReader, Write};

const HELP: &str = "\
nova-recd: encodes the video of a NovaOS screen recording (VAAPI).

Started by the compositor with the frame buffers as descriptors 3, 4, …:
requests come as JSON lines on stdin, answers go out as JSON lines on
stdout (nova_record::video); logs go to stderr (NOVA_LOG sets the filter).
It ends when the video is written or stdin closes.
";

fn main() {
    nova_panic::install_default();
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return;
    }
    nova_log::init(nova_log::SERVICE, "nova_recd=info");
    let (input, mut output) = match nova_child::take_stdio() {
        Ok(pipes) => pipes,
        Err(err) => {
            tracing::error!(%err, "cannot take stdin and stdout");
            std::process::exit(1);
        }
    };
    let mut say = |event: Event| nova_child::write_lines(&mut output, &[event]);
    if !say(Event::Hello { version: VERSION }) {
        return;
    }
    let mut lines = BufReader::new(input).lines();
    let start = match lines.next().map(|l| l.map(|l| serde_json::from_str::<Request>(&l))) {
        Some(Ok(Ok(Request::Start(start)))) => start,
        other => {
            tracing::error!(?other, "the first request must be a start");
            std::process::exit(1);
        }
    };
    let mut encoder = match open(start) {
        Ok(e) => e,
        Err(error) => {
            tracing::error!(%error, "no video");
            say(Event::Failed { error });
            std::process::exit(1);
        }
    };
    say(Event::Ready);
    let (mut failed, mut end) = (None, None);
    for line in lines.by_ref().map_while(Result::ok) {
        match serde_json::from_str::<Request>(&line) {
            Ok(Request::Frame { slot, t }) => match encoder.push(slot, t) {
                Ok(freed) => {
                    if !freed.into_iter().all(|slot| say(Event::Free { slot })) {
                        break;
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "encoding stopped");
                    failed = Some(error);
                    break;
                }
            },
            Ok(Request::Stop) => break,
            Ok(Request::End { t }) => {
                end = Some(t);
                break;
            }
            Ok(Request::Start(_)) => tracing::debug!("a second start passed over"),
            Err(err) => tracing::debug!(%err, "a request not understood"),
        }
    }
    let frames = encoder.frames;
    let (mut bytes, error) = match encoder.finish(end) {
        Ok(bytes) => (bytes, failed),
        Err(e) => (0, Some(failed.map_or(e.clone(), |f| format!("{f}; {e}")))),
    };
    if bytes > 0 && say(Event::Plain) {
        bytes = encoder.make_plain(bytes);
    }
    let audio_error = encoder.sound_error.take();
    tracing::info!(frames, bytes, ?error, ?audio_error, "video written");
    say(Event::Done { frames, bytes, error, audio_error });
    let _ = output.flush();
    // The compositor ends it once it has read that: an exit of its own
    // first would read to it as a crash.
    for _ in lines {}
}

fn open(start: Start) -> Result<Encoder, String> {
    let node = nova_record::video::render_node(start.device).ok_or_else(|| format!("no render node of device {:#x} in /dev/dri", start.device))?;
    Encoder::new(start, &node.display().to_string())
}

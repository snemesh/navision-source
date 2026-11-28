// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the speakers play, recorded beside a conversation's microphone for
//! its double-talk detector ([`crate::doubletalk`]): the transport's
//! recording of the output ([`Transport::speakers`]), started with the
//! conversation's session and killed with it. A transport that cannot
//! record the speakers, or a recording that will not start or ends, leaves
//! the conversation as it was: its words alone tell the user over the
//! speech. Beside it runs the watcher of the default output
//! ([`crate::output`]): the recording follows a new output by itself, and
//! [`Far::next`] says when it did, for the detector to learn it afresh.

use crate::{mic::Mic, output::Outputs, transport::Transport};
use tokio::io::AsyncReadExt;

pub struct Far {
    recording: Mic,
    buffer: [u8; 3200],
    /// Bytes of the last read, an odd one carried over at the front.
    held: usize,
    whole: usize,
    /// The default output's watcher; `None`: none, or it ended.
    outputs: Option<Outputs>,
    /// The default output changed since the last audio handed out.
    moved: bool,
}

impl Far {
    /// The speakers' recording of `transport`, running; `None` when it has none
    /// or it would not start (said in the journal).
    pub fn start(transport: &dyn Transport) -> Option<Self> {
        let command = transport.speakers()?;
        match Mic::start(command) {
            Ok(recording) => Some(Far { recording, buffer: [0; 3200], held: 0, whole: 0, outputs: Outputs::start(transport), moved: false }),
            Err(e) => {
                tracing::warn!(error = %e, "vox: the speakers cannot be recorded: the user's voice over them is told by words alone");
                None
            }
        }
    }

    /// The next of the speakers' audio, whole s16le samples, and whether the
    /// default output changed since the last (the audio may already be the
    /// new one's); `None` once the recording ended (said in the journal).
    pub async fn next(&mut self) -> Option<(&[u8], bool)> {
        // The odd byte of the last read goes first.
        if self.whole > 0 {
            self.held = crate::mic::carry(&mut self.buffer, self.held);
            self.whole = 0;
        }
        let read = loop {
            tokio::select! {
                read = self.recording.audio.read(&mut self.buffer[self.held..]) => break read,
                changed = async { self.outputs.as_mut().expect("guarded").changed().await }, if self.outputs.is_some() => {
                    if changed { self.moved = true } else { self.outputs = None }
                }
            }
        };
        let n = match read {
            Ok(n) if n > 0 => n,
            _ => {
                tracing::warn!("vox: the speakers' recording ended: the user's voice over them is told by words alone");
                return None;
            }
        };
        self.held += n;
        self.whole = self.held & !1;
        Some((&self.buffer[..self.whole], std::mem::take(&mut self.moved)))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{duck::OnAir, echo::Canceller, echo::SpeechTarget, speech::play::Player};
    use std::sync::Arc;
    use tokio::process::Command;

    /// A transport whose speakers are a shell script's output (none: it has none).
    pub(crate) struct Speakers(pub Option<&'static str>);
    impl Transport for Speakers {
        fn microphone(&self, _: Option<&str>) -> Command {
            unreachable!()
        }
        fn sample(&self) -> Command {
            unreachable!()
        }
        fn play_file(&self, _: &str) -> Command {
            unreachable!()
        }
        fn player(&self, _: SpeechTarget) -> Arc<dyn Player> {
            unreachable!()
        }
        fn canceller(&self) -> Arc<dyn Canceller> {
            unreachable!()
        }
        fn on_air(&self) -> Arc<dyn OnAir> {
            unreachable!()
        }
        fn speakers(&self) -> Option<Command> {
            let mut sh = Command::new("sh");
            sh.args(["-c", self.0?]);
            Some(sh)
        }
        /// The same script watches the default output ([`crate::output`]).
        fn default_output(&self) -> Option<Command> {
            self.speakers()
        }
    }

    #[tokio::test]
    async fn the_speakers_come_in_whole_samples_until_their_recording_ends() {
        assert!(Far::start(&Speakers(None)).is_none(), "a transport with no speakers");
        let mut far = Far::start(&Speakers(Some("printf '\\001\\000\\002'; sleep 0.1; printf '\\000\\003\\000'"))).unwrap();
        let mut got = Vec::new();
        while let Some((audio, moved)) = far.next().await {
            assert!(!moved, "its watcher printed no output");
            assert_eq!(audio.len() % 2, 0);
            got.extend_from_slice(audio);
        }
        assert_eq!(got, [1, 0, 2, 0, 3, 0]);
    }

    #[tokio::test]
    async fn the_audio_after_a_new_default_output_says_so_once() {
        // The script is both the recording and the watcher: two lines of
        // two outputs, then audio, and the watcher reads the same lines.
        let script = "printf '%s\\n' \"update: id:0 key:'default.audio.sink' value:'{\\\"name\\\":\\\"a\\\"}' type:'S'\" \
            \"update: id:0 key:'default.audio.sink' value:'{\\\"name\\\":\\\"b\\\"}' type:'S'\"; sleep 0.2; printf '\\001\\000'; sleep 0.2; printf '\\002\\000'";
        let mut far = Far::start(&Speakers(Some(script))).unwrap();
        let mut moved = Vec::new();
        while let Some((_, m)) = far.next().await {
            moved.push(m);
        }
        assert!(moved.iter().filter(|m| **m).count() == 1, "one change, told once: {moved:?}");
        assert!(!moved.last().unwrap(), "{moved:?}");
    }
}

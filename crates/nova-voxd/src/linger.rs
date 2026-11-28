// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Bluetooth headset's microphone held for a moment after a conversation
//! ends, so a conversation that begins again at once finds the headset as
//! it was.
//!
//! Why (#1451): while something records a headset's microphone the session
//! manager keeps the headset in its headset profile, and about two seconds
//! after the last recording ends it switches back to music. A conversation
//! that ends and begins again within seconds — the Помощник window
//! restarting, talk turned off and on — made the headset switch there and
//! back, and when speech was still playing through that (14.11.2026 04:47:
//! the window gone for 3 s under a 12 s answer) the output opened the
//! headset's channel before the microphone and PipeWire 1.6.2 sent it only
//! silence ([`crate::sounded`]). Held, the profile does not switch at all.
//!
//! The holder is the transport's ([`Transport::held_microphone`]): this
//! machine's records only when the default microphone is a Bluetooth one
//! and exits at once otherwise, so nothing runs for speakers and a USB
//! microphone. What it records is read and dropped.

use crate::{mic::Mic, transport::Transport};
use std::time::Duration;
use tokio::io::AsyncReadExt;

/// How long the microphone is held after a conversation. The window
/// restarts in 3–5 s (14.11: 3 s and 4 s) and the headset switches back
/// after 2 s; 10 s covers a restart on a loaded machine. What it costs: a
/// headset stays in its headset profile (mono, 16 kHz) that much longer
/// after the user ends a conversation. When it is over the recording is
/// killed; nothing waits for it.
pub const HOLD: Duration = Duration::from_secs(10);

/// The holder of `transport`, started now, before the conversation's own
/// recording goes: it records a fraction of a second later (its program
/// looks at the microphone first), well within the two seconds the session
/// manager waits. `None` when the transport has none or it would not start.
pub fn start(transport: &dyn Transport) -> Option<Mic> {
    Mic::start(transport.held_microphone()?).ok()
}

/// Reads and drops what `holder` records until `hold` is over or it ends
/// by itself (nothing to hold).
pub async fn run(mut holder: Mic, hold: Duration) {
    let mut buffer = [0u8; 3200];
    let held = async { while matches!(holder.audio.read(&mut buffer).await, Ok(n) if n > 0) {} };
    match tokio::time::timeout(hold, held).await {
        Ok(()) => {}
        Err(_) => tracing::info!(held_ms = hold.as_millis() as u64, "vox: the headset's microphone was held after the conversation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::far::tests::Speakers;
    use tokio::process::Command;

    fn sh(script: &str) -> Mic {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        Mic::start(command).unwrap()
    }

    #[tokio::test]
    async fn the_holder_is_read_for_the_hold_and_then_killed() {
        // More than a pipe holds: it would block if nothing read it.
        let started = std::time::Instant::now();
        run(sh("while :; do head -c 65536 /dev/zero; done"), Duration::from_millis(200)).await;
        assert!(started.elapsed() >= Duration::from_millis(200));
        assert!(started.elapsed() < Duration::from_secs(5), "ended by the hold, not by the program");
    }

    #[tokio::test]
    async fn a_holder_with_nothing_to_hold_ends_at_once() {
        let started = std::time::Instant::now();
        run(sh("exit 0"), Duration::from_secs(60)).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(start(&Speakers(None)).is_none(), "a transport with no holder");
    }
}

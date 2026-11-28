// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How long a [`crate::Client`] waits for the reply to each request, and
//! what it says when one does not come.
//!
//! Three kinds of request: those the compositor answers in its loop, at
//! once ([`REPLY_TIMEOUT`] only tells a hung compositor); those answered
//! later, off its main loop — a PNG, a service, a program started, the
//! apps read ([`DEFERRED_REPLY`], a backstop well above every limit the
//! compositor and its services keep themselves, so a busy machine never
//! cuts a reply that is on its way); and those that wait for the user (a
//! gesture they may take over, a pick, an agent's change the user is
//! asked about), which have no limit: a compositor that goes closes the
//! socket, and that ends the wait.

use crate::{Request, SystemChange};
use std::{io, time::Duration};

/// How long a reply the compositor makes in its loop may take: it answers
/// within a frame, so silence this long means it is hung.
pub(crate) const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a reply made off the compositor's main loop may take. Each is
/// bounded where it is made (nova-sysd and the tray 4 s, a restart of the
/// agents' service up to ~90 s for systemd to stop it and 30 s for the new
/// one to answer, nova-voxd's voices 30 s, a recording's last frames, a PNG
/// of an 8K desktop on a machine busy with a build); this only ends the
/// wait on one that was lost, and never before the compositor's own error.
pub(crate) const DEFERRED_REPLY: Duration = Duration::from_secs(300);

/// How long the reply to `req` may take; `None`: as long as the user takes.
pub(crate) fn reply_limit(req: &Request) -> Option<Duration> {
    match req {
        Request::Gesture { .. } | Request::Pick | Request::PickShot { .. } => None,
        // What an agent asks the user waits for their click in NovaOS's
        // window (`nova-comp/src/agent/ask.rs`); for anyone else it is answered at once.
        Request::SetFocus { on: true, .. } | Request::SetShortcut { .. } | Request::ResetShortcut { .. } => None,
        Request::SetSystem { change: SystemChange::Wifi(false) } => None,
        // The user's own desktop for an agent: their click, however long it takes.
        Request::UserDesk { .. } => None,
        Request::WaitWindowReady { timeout_ms, .. } => Some(Duration::from_millis(*timeout_ms) + REPLY_TIMEOUT),
        // The compositor answers by `timeout_ms` (after `quiet_ms` at least).
        Request::WaitSettled { quiet_ms, timeout_ms, .. } => Some(Duration::from_millis(timeout_ms.saturating_add(*quiet_ms)) + REPLY_TIMEOUT),
        Request::Screenshot { .. }
        | Request::StopRecording { .. }
        | Request::RestartAgents
        | Request::System
        | Request::SetSystem { .. }
        | Request::Tray
        | Request::TrayAction { .. }
        | Request::Apps
        | Request::AppList
        | Request::Launch { .. }
        | Request::HideApp { .. }
        | Request::RemoveApp { .. }
        | Request::OpenFolder { .. }
        | Request::CopyImage { .. }
        | Request::OpenShot { .. }
        | Request::Spawn { .. }
        | Request::Speak { .. }
        | Request::StopSpeech { .. }
        | Request::HoldSpeech { .. }
        | Request::Voices
        | Request::SpeechStatus
        | Request::Listen { .. } => Some(DEFERRED_REPLY),
        _ => Some(REPLY_TIMEOUT),
    }
}

/// The request's name on the wire (`screenshot`, `windows`…).
pub(crate) fn op(req: &Request) -> String {
    serde_json::to_value(req).ok().and_then(|v| v["op"].as_str().map(str::to_owned)).unwrap_or_else(|| "request".into())
}

/// Whether `err` is a read that ran out of time.
pub(crate) fn timed_out(err: &io::Error) -> bool {
    matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// What an agent or a user reads when the reply to `op` did not come in `limit`.
pub(crate) fn no_reply(op: &str, limit: Duration) -> io::Error {
    let why = if limit > REPLY_TIMEOUT { "the work behind it was lost or hangs" } else { "the compositor is hung or far too busy" };
    io::Error::new(io::ErrorKind::TimedOut, format!("NovaOS did not answer «{op}» within {} s: {why}; this connection is dropped, connect again", limit.as_secs()))
}

/// What a connection that lost a reply says to a request after it.
pub(crate) fn lost(op: &str) -> io::Error {
    io::Error::other(format!("this connection to NovaOS lost the reply to «{op}» (it came too late): connect again"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Gesture, Pace};

    #[test]
    fn replies_made_off_the_loop_wait_long_and_the_user_without_a_limit() {
        let shot = Request::Screenshot { window: None, frame: false, region: None, output: None, path: None, cursor: false, max_size: None, save: false };
        for req in [shot, Request::System, Request::Spawn { command: "x".into() }, Request::RemoveApp { name: "x".into() }, Request::StopRecording { id: 1 }, Request::RestartAgents] {
            assert_eq!(reply_limit(&req), Some(DEFERRED_REPLY), "{req:?}");
        }
        assert_eq!(reply_limit(&Request::Windows), Some(REPLY_TIMEOUT));
        assert_eq!(reply_limit(&Request::Pick), None);
        assert_eq!(reply_limit(&Request::SetFocus { on: true, mode: None }), None, "the user may be asked");
        assert_eq!(reply_limit(&Request::SetSystem { change: SystemChange::Wifi(false) }), None);
        assert_eq!(reply_limit(&Request::SetSystem { change: SystemChange::Wifi(true) }), Some(DEFERRED_REPLY));
        assert_eq!(reply_limit(&Request::Gesture { gesture: Gesture::Keys { combo: "a".into() }, pace: Pace::Fast, profile: None, seed: None }), None);
        assert_eq!(reply_limit(&Request::WaitSettled { quiet_ms: 400, timeout_ms: 60_000, own: false, window: None, area: None, min_px: None }), Some(Duration::from_millis(60_400) + REPLY_TIMEOUT));
    }

    #[test]
    fn a_missing_reply_is_named_with_its_wait() {
        assert_eq!(op(&Request::Windows), "windows");
        let e = no_reply("screenshot", DEFERRED_REPLY).to_string();
        assert!(e.contains("«screenshot» within 300 s") && e.contains("connect again"), "{e}");
        assert!(no_reply("windows", REPLY_TIMEOUT).to_string().contains("hung"));
    }
}

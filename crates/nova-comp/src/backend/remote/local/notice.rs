// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's banner, for a client that draws it itself: where the
//! shell put it in a screen's scene, what it says and when it came
//! ([`NoticeNow`]), so the client slides a new one in on its own clock and
//! news joining the one that shows does not slide it again. The
//! compositor's own banner rests in place meanwhile
//! (`agent/service/notices`): a click on it is the server's to take.

use super::port::{NoticeNow, Shell};
use super::{serial, PartNow};
use nova_core::OutputId;
use nova_remote_protocol::scene::local::notice::{NoticeHead as Head, NoticeModel};
use nova_remote_protocol::scene::local::Model;
use nova_shell_ui::{NoticeHead, Scene};

/// The banner of `output`'s `scene`, while it shows there.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let span = scene.parts.notice.clone()?;
    let (screen, zone) = shell.place(output);
    let zone = nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h);
    Some(PartNow { span, model: Model::Notice(model(shell.notice(output)?, zone)), pictures: Vec::new() })
}

/// The wire's banner of `now`, laid out in `zone`.
fn model(now: NoticeNow, zone: nova_anim::RectF) -> NoticeModel {
    let head = match now.head {
        NoticeHead::Finished => Head::Finished,
        NoticeHead::Failed => Head::Failed,
        // The system's offer waits for the person's answer as an approval does.
        NoticeHead::Gpu => Head::Approval,
        // The wire has no word of its own for a question in words: it waits for the person as an approval does.
        NoticeHead::Approval | NoticeHead::Asks | NoticeHead::Question => Head::Approval,
    };
    NoticeModel { came: serial(now.came), head, title: now.title, task: now.task, text: now.text, more: now.more, top: now.top, zone }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn the_banner_says_what_the_shell_shows_and_when_it_came() {
        let t0 = Instant::now();
        let zone = nova_anim::RectF::new(0.0, 32.0, 1280.0, 768.0);
        let now = |came, more| NoticeNow { head: NoticeHead::Failed, title: "сборка".into(), task: false, text: "cargo test: 2 failed".into(), more, came, top: false };
        let first = model(now(t0, 0), zone);
        assert_eq!((first.head, first.title.as_str(), first.text.as_str(), first.more), (Head::Failed, "сборка", "cargo test: 2 failed", 0));
        let joined = model(now(t0, 1), zone);
        assert_eq!((joined.came, joined.more), (first.came, 1), "news joining it: the same banner, a line more");
        assert!(model(now(t0 + Duration::from_secs(3), 0), zone).came > first.came, "a banner that came again slides in again");
    }
}

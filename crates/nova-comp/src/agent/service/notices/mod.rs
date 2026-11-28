// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's banner at the top right: a session finished, failed,
//! waits for an approval or asks a question while the person looks elsewhere (as Claude Code
//! desktop and VS Code say so when their window is not in front). The news
//! comes from the service's watcher ([`super::Agents`]), which reports it
//! as it happens; which of it shows is [`rules`]; a click opens the
//! Помощник on the session (`nova-brain --session ID`, which a running
//! window takes over). Nothing ticks while a banner rests: it slides in on
//! a spring, then one deadline takes away news that needs nothing.

use nova_agent_shell::notices as rules;

use crate::{frame::clock::Motion, state::NovaState};
use nova_agent::wire::{Notice, NoticeKind};
use nova_remote_protocol::scene::local::Part;
use nova_shell_live::{notice::Slide, Live};
use nova_shell_ui::{NoticeAction, NoticeHead, NoticeView};
pub use rules::{Banners, Looking};
use std::time::Instant;

#[derive(Debug, Default)]
pub struct Notices {
    banners: Banners,
    /// The banner sliding in, from when it came; none while nothing shows.
    slide: Option<Slide>,
}

impl Notices {
    /// Start the slide when a banner comes, end it when none is left;
    /// `system`: the system's own banner shows ([`crate::system::gpu_check`]).
    fn settle(&mut self, now: Instant, motion: bool, system: bool) {
        match (self.banners.is_empty() && !system, &self.slide) {
            (false, None) => self.slide = Some(Slide::new(now, motion)),
            (true, Some(_)) => self.slide = None,
            _ => {}
        }
    }

    /// Move the slide to `now`: whether it still moves.
    fn slide(&mut self, now: Instant) -> bool {
        self.slide.as_mut().is_some_and(|s| s.step(now))
    }

    /// When the banner showing came.
    fn came(&self) -> Option<Instant> {
        self.slide.as_ref().map(Slide::came)
    }
}

impl NovaState {
    /// The system's own banner shows: the graphics driver's check at login.
    fn system_notice(&self) -> bool {
        self.system.gpu().view().is_some()
    }

    /// The system's banner came, changed or went.
    pub fn notices_changed(&mut self) {
        let (motion, system) = (self.notice_motion(), self.system_notice());
        self.shell.agents_mut().notices.settle(Instant::now(), motion, system);
        self.frame.redraw(crate::frame::clock::Redraw::Agents);
    }

    /// What the person looks at now, for the banner's rules.
    fn looking(&self) -> Looking {
        let brain = self.wm.desktop().focused().filter(|id| self.wm.app_id(*id) == "nova-brain").and_then(|id| self.window_pid(id));
        Looking { wanted: self.settings.agent_notices(), brain, quiet: self.settings.focus_mode().is_some() }
    }

    /// Whether the banner slides in here: not while a client draws it
    /// itself (Remote Navision), whose own banner slides on its clock while
    /// this one rests in place.
    fn notice_motion(&self) -> bool {
        self.settings.motion() && !self.client_draws(Part::Notice)
    }

    /// The watcher's news, as it came.
    pub(super) fn notices_heard(&mut self, heard: Vec<Notice>, now: Instant) {
        if heard.is_empty() {
            return;
        }
        let (looking, motion) = (self.looking(), self.notice_motion());
        let notices = &mut self.shell.agents_mut().notices;
        let mut changed = false;
        for notice in heard {
            // A task's news, when it came: set against what the conversation did then (a speech
            // stopped, a voice on the microphone); a few a minute at most.
            tracing::info!(id = notice.id, kind = ?notice.kind, spoken = notice.spoken, "agent notice");
            changed |= notices.banners.heard(notice, looking, now);
        }
        if changed {
            let system = self.system.gpu().view().is_some();
            let notices = &mut self.shell.agents_mut().notices;
            notices.settle(now, motion, system);
            self.frame.redraw(crate::frame::clock::Redraw::Agents);
            // Its sound goes through the speakers, the conversation's microphone hears it too.
            tracing::info!(sounds = self.settings.sounds().on, "agent notice: a banner shown, its sound with the sounds on");
            self.ui_sound(nova_sound::Sound::Notice, 0);
        }
    }

    /// After dispatch: the news of what the person turned to goes, and
    /// news whose time is up; a frame per vblank while the banner slides.
    pub fn notices_tick(&mut self, now: Instant) {
        let quiet = self.shell.agents().notices.banners.is_empty() && self.shell.agents().notices.slide.is_none();
        let sliding = !quiet && {
            let (looking, motion, system) = (self.looking(), self.notice_motion(), self.system_notice());
            let notices = &mut self.shell.agents_mut().notices;
            let changed = notices.banners.look(looking) | notices.banners.expire(now);
            notices.settle(now, motion, system);
            if changed {
                self.frame.redraw(crate::frame::clock::Redraw::Agents);
            }
            self.shell.agents_mut().notices.slide(now)
        };
        // Said every tick, also once the banner went mid-slide: the clock
        // stops waking for it as soon as nothing moves.
        let at = self.active_where();
        self.frame.animate_on(Motion::Notice, at, sliding);
    }

    /// When news goes by itself, waking the loop.
    pub fn notices_next(&self) -> Option<Instant> {
        self.shell.agents().notices.banners.next()
    }

    /// What the banner shows, while there is one.
    pub fn notice_view(&self) -> Option<NoticeView<'_>> {
        let notices = &self.shell.agents().notices;
        let shown = notices.slide.as_ref().map_or(1.0, Slide::shown);
        // The system's banner first: it comes once a login, and waits for an answer.
        if let Some((title, text)) = self.system.gpu().view() {
            return Some(NoticeView { head: NoticeHead::Gpu, title, task: false, text, more: 0, shown, top: None });
        }
        let (lead, more) = notices.banners.lead()?;
        let (head, text) = head(lead.kind, &lead.text);
        Some(NoticeView { head, title: &lead.title, task: lead.task, text, more, shown, top: None })
    }

    /// When the banner showing came (news joining it keeps the moment).
    pub fn notice_came(&self) -> Option<Instant> {
        self.shell.agents().notices.came()
    }

    /// A click on the banner.
    pub fn notice_action(&mut self, action: NoticeAction) {
        if self.system_notice() {
            crate::system::gpu_check::act(self, action == NoticeAction::Open);
            return;
        }
        let banners = &mut self.shell.agents_mut().notices.banners;
        match action {
            NoticeAction::Open => {
                if let Some(id) = banners.open() {
                    self.open_brain(&["--session".into(), id.to_string()]);
                }
            }
            NoticeAction::Close => banners.close(),
        }
        let motion = self.notice_motion();
        self.shell.agents_mut().notices.settle(Instant::now(), motion, false);
        self.frame.redraw(crate::frame::clock::Redraw::Agents);
    }

    /// «Уведомления» changed in Settings, or «Фокус»: off, or a mode on,
    /// what no longer shows goes.
    pub fn notices_setting(&mut self) {
        let looking = self.looking();
        if self.shell.agents_mut().notices.banners.look(looking) {
            let (motion, system) = (self.notice_motion(), self.system_notice());
            self.shell.agents_mut().notices.settle(Instant::now(), motion, system);
        }
        self.frame.redraw(crate::frame::clock::Redraw::Agents);
    }
}

/// The banner's first line for news of `kind`, and what it says under it:
/// a question is asked, not a permission (its text without «Вопрос: »).
fn head(kind: NoticeKind, text: &str) -> (NoticeHead, &str) {
    match kind {
        NoticeKind::Approval => match text.strip_prefix(nova_agent::words::question("").as_str()) {
            Some(asked) => (NoticeHead::Question, asked),
            None => (NoticeHead::Approval, text),
        },
        NoticeKind::Asks => (NoticeHead::Asks, text),
        NoticeKind::Failed => (NoticeHead::Failed, text),
        _ => (NoticeHead::Finished, text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role as SessionRole;

    #[test]
    fn a_question_is_asked_not_a_permission() {
        assert_eq!(head(NoticeKind::Approval, "Вопрос: Какой формат? (варианты: PDF / PNG)"), (NoticeHead::Question, "Какой формат? (варианты: PDF / PNG)"));
        assert_eq!(head(NoticeKind::Approval, "$ sudo apt install rg"), (NoticeHead::Approval, "$ sudo apt install rg"));
        assert_eq!(head(NoticeKind::Finished, "Вопрос: решён"), (NoticeHead::Finished, "Вопрос: решён"), "only an approval asks");
        assert_eq!(head(NoticeKind::Asks, "Жду вашего решения"), (NoticeHead::Asks, "Жду вашего решения"));
        for lang in nova_words::lang::ALL {
            nova_words::lang::with(lang, || {
                let text = nova_agent::words::question("PDF / PNG?");
                assert_eq!(head(NoticeKind::Approval, &text), (NoticeHead::Question, "PDF / PNG?"));
            });
        }
    }

    #[test]
    fn the_banner_slides_in_once_and_rests() {
        let mut n = Notices::default();
        let t0 = Instant::now();
        let notice = Notice { id: 1, kind: NoticeKind::Finished, title: String::new(), text: String::new(), role: SessionRole::Chat, task: false, spoken: false, seen_by: vec![] };
        n.banners.heard(notice.clone(), Looking { wanted: true, brain: None, quiet: false }, t0);
        n.settle(t0, true, false);
        assert_eq!(n.slide.as_ref().map(Slide::shown), Some(0.0));
        let mut moving = true;
        for ms in (16..=800).step_by(16) {
            moving = n.slide(t0 + std::time::Duration::from_millis(ms));
        }
        assert!(!moving, "at rest: no more frames");
        assert_eq!(n.slide.as_ref().map(Slide::shown), Some(1.0));
        n.banners.heard(Notice { id: 2, ..notice }, Looking { wanted: true, brain: None, quiet: false }, t0);
        let came = n.came();
        n.settle(t0 + std::time::Duration::from_secs(1), true, false);
        assert_eq!(n.came(), came, "news joining a banner that shows does not slide it again");
        assert!(!n.slide(t0 + std::time::Duration::from_millis(1016)));
        n.banners.close();
        n.settle(t0, true, false);
        assert!(n.slide.is_none() && n.came().is_none());
        let mut still = Notices::default();
        still.banners.heard(Notice { id: 3, kind: NoticeKind::Approval, title: String::new(), text: String::new(), role: SessionRole::Chat, task: false, spoken: false, seen_by: vec![] }, Looking { wanted: true, brain: None, quiet: false }, t0);
        still.settle(t0, false, false);
        assert_eq!((still.slide.as_ref().map(Slide::shown), still.slide(t0)), (Some(1.0), false), "reduced motion: there at once");
    }
}

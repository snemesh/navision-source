// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a person should hear of a session while looking elsewhere
//! ([`crate::wire::Message::Notice`]): its turn ended, it failed, or it waits
//! for an approval — and when that news is old again. The service tells it
//! to the clients that watch ([`crate::wire::Request::Watch`]); the shell
//! decides whether it is worth a banner (`nova-comp`'s `agents::notices`).
//!
//! As with Claude Code's `Stop` / `PermissionRequest` hooks and VS Code's
//! `chat.notifyWindowOnResponseReceived` / `chat.notifyWindowOnConfirmation`,
//! these are the two moments the person is needed: the work is done, or it
//! cannot go on without them.

use crate::{wire::Role, Brief};
use serde::{Deserialize, Serialize};

/// A notice's text is cut to this many characters: two lines of a banner.
/// Longer answers are read in the Помощник, which the banner opens.
pub const NOTICE_TEXT: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// The turn ended: the agent answered and waits for the next message.
    Finished,
    /// The turn stopped on an error, or the agent died during it.
    Failed,
    /// The agent waits for the person to answer an approval.
    Approval,
    /// The turn ended asking the person in words ([`crate::wire::SessionInfo::asks`],
    /// #1280): it waits for their answer as an approval does. An older
    /// shell reads it as [`NoticeKind::Unknown`] and shows nothing.
    Asks,
    /// The session moved on (an approval answered, a new turn, closed):
    /// whatever was told of it before is old news.
    Over,
    /// A kind this build does not know: a newer service.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// The session.
    pub id: u64,
    pub kind: NoticeKind,
    /// The session's title; empty before its first message.
    #[serde(default)]
    pub title: String,
    /// What to say: the answer's start, the error, what the approval would
    /// do. Cut to [`NOTICE_TEXT`].
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub role: Role,
    /// A task a dispatcher started.
    #[serde(default)]
    pub task: bool,
    /// A dispatcher someone listens to will tell this aloud: the shell need
    /// not say it a second time.
    #[serde(default)]
    pub spoken: bool,
    /// The processes attached to the session now (the windows that show
    /// it), as the kernel named them when they connected.
    #[serde(default)]
    pub seen_by: Vec<u32>,
}

impl Notice {
    /// The notice of `kind` for a session from its `brief`.
    pub fn of(brief: &Brief, kind: NoticeKind, role: Role, task: bool) -> Notice {
        let text = match kind {
            NoticeKind::Finished => brief.text.trim(),
            NoticeKind::Failed => brief.error.as_deref().unwrap_or(""),
            NoticeKind::Approval => brief.pending.last().map_or("", |w| w.what.as_str()),
            NoticeKind::Asks => brief.asks.as_deref().unwrap_or(""),
            NoticeKind::Over | NoticeKind::Unknown => "",
        };
        Notice { id: brief.id, kind, title: brief.title.clone(), text: crate::cut(&one_line(text), NOTICE_TEXT), role, task, spoken: false, seen_by: Vec::new() }
    }
}

/// `text` on one line and without the Markdown marks a banner does not
/// draw (emphasis, code ticks, headings' `#`): a banner has no room for
/// Markdown.
fn one_line(text: &str) -> String {
    let words = text.split_whitespace().filter(|w| !w.chars().all(|c| c == '#'));
    words.map(|w| w.replace("**", "").replace("__", "").replace('`', "")).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{wire::State, Waiting};

    fn brief() -> Brief {
        let text = "Готово.\n\nВсе **12** тестов\tзелёные.".into();
        let (error, resume_at, asks) = (None, None, None);
        let (title, last) = ("тесты".into(), String::new());
        let (text_cut, stopped, queued) = (false, false, false);
        let earlier = String::new();
        Brief { id: 4, title, state: State::Idle, plan: vec![], text, text_cut, earlier, pending: vec![], error, stopped, stalled: false, last, queued, resume_at, asks, goal: None, shots: vec![], shot_count: 0 }
    }

    #[test]
    fn a_notice_says_what_its_kind_is_about_on_one_line() {
        let n = Notice::of(&brief(), NoticeKind::Finished, Role::Chat, true);
        assert_eq!((n.id, n.title.as_str(), n.text.as_str(), n.task), (4, "тесты", "Готово. Все 12 тестов зелёные.", true));
        let mut marked = brief();
        marked.text = "## Итог\nВы выбрали формат **Markdown**, файл `report.md`.".into();
        assert_eq!(Notice::of(&marked, NoticeKind::Finished, Role::Chat, false).text, "Итог Вы выбрали формат Markdown, файл report.md.", "no Markdown marks");
        let mut b = brief();
        b.error = Some("API error 529".into());
        assert_eq!(Notice::of(&b, NoticeKind::Failed, Role::Chat, false).text, "API error 529");
        b.pending = vec![Waiting::new("a", "$ ls", None), Waiting::new("b", "$ sudo apt install rg", None)];
        assert_eq!(Notice::of(&b, NoticeKind::Approval, Role::Chat, false).text, "$ sudo apt install rg", "the latest ask");
        assert_eq!(Notice::of(&b, NoticeKind::Over, Role::Chat, false).text, "");
        b.asks = Some("По #1209 жду вашего решения:\n\nчинить тест здесь?".into());
        assert_eq!(Notice::of(&b, NoticeKind::Asks, Role::Chat, true).text, "По #1209 жду вашего решения: чинить тест здесь?", "#1280");
        let asks = serde_json::to_string(&Notice::of(&b, NoticeKind::Asks, Role::Chat, true)).unwrap();
        assert!(asks.contains(r#""kind":"asks""#), "{asks}");
        b.text = "слово ".repeat(100);
        let cut = Notice::of(&b, NoticeKind::Finished, Role::Chat, false).text;
        assert!(cut.ends_with("слово…") && cut.chars().count() <= NOTICE_TEXT + 1, "cut between words, with an ellipsis: {cut}");
    }

    #[test]
    fn old_and_new_builds_read_each_other() {
        let n = Notice { spoken: true, seen_by: vec![42], ..Notice::of(&brief(), NoticeKind::Approval, Role::Dispatcher, false) };
        assert_eq!(serde_json::from_str::<Notice>(&serde_json::to_string(&n).unwrap()).unwrap(), n);
        let old: Notice = serde_json::from_str(r#"{"id":1,"kind":"finished"}"#).unwrap();
        assert_eq!((old.role, old.spoken, old.seen_by.len()), (Role::Chat, false, 0));
        let newer: Notice = serde_json::from_str(r#"{"id":1,"kind":"blocked","later":1}"#).unwrap();
        assert_eq!(newer.kind, NoticeKind::Unknown);
    }
}

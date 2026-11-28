// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The composer while talking stays the user's field, and what it holds
//! reaches the chat it is for. Typed text waits in the draft for Enter, to
//! the chat shown. Files dropped or pasted into it go with the next phrase:
//! to the dispatcher together with the phrase, or, while talking about a
//! chat, to that chat itself together with the phrase. A chat's voice
//! companion cannot hand files on (the tasks' door refuses them), so files
//! given to it were lost to the chat (#1169). The companion hears of such a
//! phrase from the chat's news, as of any turn of its chat. A phrase that
//! did not reach the service never lands in the draft, where it would stand
//! before what the user typed: its files go back to the composer, and the
//! chat's status line says which phrase was not heard and why.

use super::target::Target;
use crate::{io::Req, BrainApp};

impl BrainApp {
    /// Phrase `text`, said to session `talked` (the dispatcher, or the
    /// chat's companion), with the composer's files it takes.
    pub(super) fn say_phrase(&mut self, talked: u64, text: String) {
        let attachments = self.talk_attachments();
        let id = match self.talk.target {
            // The files are the chat's: they go to it, with what was said of them.
            Target::Chat(chat) if !attachments.is_empty() => chat,
            _ => talked,
        };
        // Said while it works: as a typed message is ([`crate::queue`]).
        let follow = self.follow_in(id, false);
        let look = self.look_before_saying(id);
        self.caption_sent(id, &text);
        self.ask(Req::Phrase { id, text, attachments, follow, look });
    }

    /// The composer's files for a phrase: only while the chat talked
    /// about (or the dispatcher's) is the one shown (another chat opened
    /// meanwhile keeps its own), and none while a pasted picture is still
    /// being written — it goes with the next phrase or with Enter.
    fn talk_attachments(&mut self) -> Vec<String> {
        let a = &self.composer.attachments;
        if self.current.is_none() || self.current != self.talk_shown() || a.is_empty() || a.writing() {
            return Vec::new();
        }
        self.composer.attachments.take()
    }

    /// Phrase `text` did not reach the service (`error`): its files are the
    /// composer's again, the draft is left as the user typed it, and the
    /// status line says what to say again.
    pub(crate) fn phrase_unsent(&mut self, text: &str, attachments: Vec<String>, error: &str) {
        tracing::warn!(%error, chars = text.chars().count(), files = attachments.len(), "talk: a phrase did not reach the service");
        self.talk.state.unsent();
        self.talk.caption.unsent(text);
        for path in attachments {
            self.composer.attachments.add(path.into());
        }
        self.status = Some(crate::words::chat::phrase_unsent(text, error));
    }
}

#[cfg(test)]
mod tests {
    use crate::io::Req;
    use crate::talk::app::fake::FakeVoice;
    use crate::{Autonomy, BrainApp, NewChat, Provider, Role, SessionInfo, State};
    use nova_ipc::{Event as V, ListenState, Message};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn info(id: u64, role: Role, parent: Option<u64>) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_str(r#"{"id":0,"provider":"claude","cwd":"/","state":"idle"}"#).unwrap();
        (s.id, s.role, s.parent, s.state) = (id, role, parent, State::Idle);
        s
    }

    /// A window with the dispatcher (12), the user's chat 5 and its voice
    /// companion 40; talk on in the chat `shown`, the microphone listening.
    /// Its waker counts the times its threads woke it.
    fn talking(name: &str, shown: u64) -> (BrainApp, FakeVoice, Arc<AtomicUsize>) {
        use nova_agent::profiles::{MemoryKeyring, Profiles};
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let store = Profiles::new(format!("/nonexistent/nova-brain-field-{name}.json").into(), Arc::new(MemoryKeyring::default()));
        let woke = Arc::new(AtomicUsize::new(0));
        let wake: crate::Waker = Arc::new({
            let woke = woke.clone();
            move || {
                woke.fetch_add(1, Ordering::Relaxed);
            }
        });
        let mut a = BrainApp::with_profiles(PathBuf::from(format!("/nonexistent/nova-brain-field-{name}.sock")), chat, wake, store);
        let voice = FakeVoice::default();
        let prefs = std::env::temp_dir().join(format!("nova-brain-field-{name}-{}/talk.json", std::process::id()));
        a.set_voice(Box::new(voice.clone()), crate::talk::prefs::Prefs { hint_seen: true }, prefs);
        a.sessions = vec![info(12, Role::Dispatcher, None), info(5, Role::Chat, None)];
        // The voice talks with the dispatcher itself, as with a service that makes no secretary (`talk/secretary.rs`).
        a.talk.found.no_secretaries = true;
        a.talk.companions.push(info(40, Role::Companion, Some(5)));
        a.select(shown);
        a.toggle_talk();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        a.pump();
        (a, voice, woke)
    }

    /// What the window asked of the service: phrases as (session, text, files).
    fn phrases(asked: &std::sync::mpsc::Receiver<crate::io::Asked>) -> Vec<(u64, String, Vec<String>)> {
        asked
            .try_iter()
            .filter_map(|(r, _job)| match r {
                Req::Phrase { id, text, attachments, .. } => Some((id, text, attachments)),
                Req::Say { id, text, attachments, .. } => Some((id, format!("Say: {text}"), attachments)),
                _ => None,
            })
            .collect()
    }

    /// The field takes keys, ⌘V and files in every phase of talk, not only
    /// while the microphone starts (as the window's test has it).
    #[test]
    fn in_every_phase_the_field_takes_typing_pastes_and_files() {
        use crate::talk::Phase;
        use crate::{Effect, Entry, Event, Item, Key, Lines, Mods};
        let (mut a, voice, _) = talking("phases", 12);
        let _asked = a.tap_requests();
        let mut typed = String::new();
        let mut check = |a: &mut BrainApp, phase: Phase, c: char| {
            assert_eq!(a.talk_phase(), phase);
            let lines = Lines::plain(a.composer.draft.text());
            a.key(Key::Char(c), Mods::default(), &lines);
            assert_eq!(a.key(Key::Char('v'), Mods { cmd: true, ..Mods::default() }, &lines), Some(Effect::Paste), "{phase:?}: ⌘V pastes");
            a.attach_files(vec![format!("/tmp/{c}.png").into()]);
            typed.push(c);
            assert_eq!(a.composer.draft.text(), typed, "{phase:?}: typed");
            assert!(a.composer.attachments.list().iter().any(|f| f.path.as_path() == std::path::Path::new(&format!("/tmp/{c}.png"))), "{phase:?}: attached");
        };
        check(&mut a, Phase::Listening, 'a');
        voice.event(V::Heard { text: "Покажи диски".into() });
        a.pump();
        check(&mut a, Phase::Thinking, 'b');
        let at = crate::talk::app::now_ms();
        a.talk.follow.transcript.push(Entry { seq: 1, at, item: Item::user("Покажи диски") });
        a.talk.follow.transcript.push(Entry { seq: 2, at, item: Item::Agent { event: Event::Text { id: "m".into(), delta: "Вот диски этой машины, их два. Первый".into() } } });
        a.pump();
        voice.reply(Message::Speech { utterance: 3 });
        a.pump();
        voice.reply(Message::Speech { utterance: 3 });
        voice.event(V::SpeechStarted { utterance: 3 });
        a.pump();
        check(&mut a, Phase::Speaking, 'c');
        voice.event(V::Heard { text: "Подожди".into() });
        a.pump();
        check(&mut a, Phase::Held, 'd');
    }

    /// #1169: a screenshot dropped in the chat talked about went with the
    /// phrase to its voice companion, which has no way to hand files on: the
    /// chat never got it. The typed «точное название» waits for Enter.
    #[test]
    fn talking_about_a_chat_its_files_go_to_the_chat_with_the_phrase() {
        let (mut a, voice, _) = talking("chat", 5);
        let asked = a.tap_requests();
        a.composer.draft.paste("точное название");
        a.attach_files(vec!["/tmp/скрин.png".into()]);
        voice.event(V::Heard { text: "Посмотри на этот скрин".into() });
        a.pump();
        assert_eq!(phrases(&asked), [(5, "Посмотри на этот скрин".to_string(), vec!["/tmp/скрин.png".to_string()])], "to the chat, not its voice (40)");
        assert!(a.composer.attachments.is_empty() && a.composer.draft.text() == "точное название");
        // No files: the phrase is the companion's, as before.
        voice.event(V::Heard { text: "Как там дела".into() });
        a.pump();
        assert_eq!(phrases(&asked), [(40, "Как там дела".to_string(), Vec::new())]);
    }

    /// #816 kept: with the dispatcher, the files go with the phrase to it.
    #[test]
    fn with_the_dispatcher_the_files_go_with_the_phrase_to_it() {
        let (mut a, voice, _) = talking("dispatcher", 12);
        let asked = a.tap_requests();
        a.attach_files(vec!["/tmp/скрин.png".into()]);
        voice.event(V::Heard { text: "Что на скрине".into() });
        a.pump();
        assert_eq!(phrases(&asked), [(12, "Что на скрине".to_string(), vec!["/tmp/скрин.png".to_string()])]);
    }

    /// #1169: a phrase the service did not take came back into the draft,
    /// before what the user was typing; now the draft stays theirs, the
    /// files come back, and the status line names the phrase.
    #[test]
    fn a_phrase_not_delivered_leaves_the_draft_as_typed_and_gives_the_files_back() {
        // No service at this socket: the phrase cannot go.
        let (mut a, voice, woke) = talking("unsent", 12);
        a.rest();
        a.composer.draft.paste("точное название");
        a.attach_files(vec!["/tmp/скрин.png".into()]);
        let before = woke.load(Ordering::Relaxed);
        voice.event(V::Heard { text: "Вот этот файл".into() });
        a.pump();
        // Every answer of the window's threads taken in: the phrase's too.
        a.rest();
        assert!(woke.load(Ordering::Relaxed) > before, "the phrase's answer woke the window");
        let named = |a: &BrainApp| a.status.as_deref().is_some_and(|s| s.contains("Вот этот файл"));
        assert_eq!(a.composer.draft.text(), "точное название", "the phrase is not put in the draft");
        let files: Vec<_> = a.composer.attachments.list().iter().map(|f| f.path.clone()).collect();
        assert_eq!(files, [PathBuf::from("/tmp/скрин.png")], "the files are the composer's again");
        assert!(named(&a), "{:?}", a.status);
    }
    /// #1699: said while the dispatcher thinks, runs a tool or writes, the
    /// user's words show in the composer's line at once (partial, then the
    /// phrase accepted); the service keeps the phrase until the agent's words
    /// end and journals it after them, and then the line lets it go — it is
    /// in the chat once, never in both places, in the order it was said.
    #[test]
    fn words_said_while_the_agent_works_show_in_the_line_until_they_land_once() {
        use crate::talk::caption::Shown;
        use crate::{Entry, Event, Item, State};
        let (mut a, voice, _) = talking("caption", 12);
        let asked = a.tap_requests();
        a.sessions[0].state = State::Working;
        let at = crate::talk::app::now_ms();
        let agent = |seq, event| Entry { seq, at, item: Item::Agent { event } };
        a.talk.follow.transcript.push(Entry { seq: 1, at, item: Item::user("Проверь, почему падает сборка") });
        a.talk.follow.transcript.push(agent(2, Event::Thinking { id: "t".into(), delta: "Смотрю журнал".into() }));
        a.pump();
        assert_eq!(a.talk.caption.shown(), None, "nothing said yet: the line says where talk is");
        // «Думает»: the words show as they are heard, the tail apart.
        voice.event(V::Hearing { text: "а если там тот же тест что вчера".into(), tail: " что вчера".into() });
        a.pump();
        assert_eq!(a.talk.caption.shown(), Some(Shown::Hearing { settled: "а если там тот же тест", tail: " что вчера", waiting: 0 }));
        let first = "А если там тот же тест, что вчера падал?";
        voice.event(V::Heard { text: first.into() });
        a.pump();
        assert_eq!(phrases(&asked), [(12, first.to_string(), Vec::new())], "sent once, as said");
        assert_eq!(a.talk.caption.shown(), Some(Shown::Accepted { text: first, more: 0 }), "accepted, not in the chat yet");
        // A tool runs, then the agent writes; the second phrase comes near the turn's end.
        a.talk.follow.transcript.push(agent(3, Event::ToolStarted { id: "c".into(), tool: nova_agent::Tool::Command { command: "cargo build".into(), cwd: None } }));
        a.talk.follow.transcript.push(agent(4, Event::Text { id: "m".into(), delta: "Сборка падает на check-hygiene".into() }));
        a.pump();
        let second = "И посмотри заодно поезд.";
        voice.event(V::Heard { text: second.into() });
        a.pump();
        assert_eq!(phrases(&asked), [(12, second.to_string(), Vec::new())]);
        assert_eq!(a.talk.caption.shown(), Some(Shown::Accepted { text: second, more: 1 }));
        // The words end: both land after them, each once; the line is as before.
        a.talk.follow.transcript.push(Entry { seq: 5, at, item: Item::user(first) });
        a.pump();
        assert_eq!(a.talk.caption.shown(), Some(Shown::Accepted { text: second, more: 0 }));
        a.talk.follow.transcript.push(Entry { seq: 6, at, item: Item::user(second) });
        a.pump();
        assert_eq!(a.talk.caption.shown(), None);
        let again = phrases(&asked);
        assert!(again.is_empty(), "nothing sent again: {again:?}");
    }

    /// #1721: said while the agent works, the phrase went to the session's queue; «Стоп» holds the queue and the
    /// session rests with it not empty — the chat shows the phrase as the queue's card, the line lets it go.
    #[test]
    fn a_phrase_that_went_to_the_queue_leaves_the_line_when_the_queue_is_held() {
        use crate::{State, Entry, Item};
        let (mut a, voice, _) = talking("caption-queue", 12);
        let _asked = a.tap_requests();
        a.sessions[0].state = State::Working;
        let at = crate::talk::app::now_ms();
        a.talk.follow.transcript.push(Entry { seq: 1, at, item: Item::user("Проверь сборку") });
        a.pump();
        let phrase = "А если там тот же тест?";
        voice.event(V::Heard { text: phrase.into() });
        a.pump();
        assert!(a.talk.caption.shown().is_some(), "accepted");
        a.sessions[0].queued = vec![nova_agent::follow::Queued { delivery: None, n: 1, text: phrase.into(), attachments: vec![], aside: None, reaction: None }];
        a.sessions[0].state = State::Idle;
        a.sessions[0].queue_held = true;
        a.pump();
        assert_eq!(a.talk.caption.shown(), None, "the queue's card shows it");
    }

    /// Echo or a cough the engine shows as words and takes back is not the
    /// user's: the line never says it heard them.
    #[test]
    fn words_taken_back_leave_the_line() {
        let (mut a, voice, _) = talking("caption-back", 12);
        voice.event(V::Hearing { text: "кхм".into(), tail: "кхм".into() });
        a.pump();
        assert!(a.talk.caption.shown().is_some());
        voice.event(V::Hearing { text: String::new(), tail: String::new() });
        a.pump();
        assert_eq!(a.talk.caption.shown(), None);
    }

}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The conversation on the compositor's control socket: «Голос NovaOS»
//! speaks and listens for it (`docs/VOICE.md`). The window starts no voice
//! service of its own.
//!
//! [`Voice`] is the socket as the conversation uses it — requests out,
//! replies and events in, never waiting; [`Socket`] is the real one, on
//! threads of its own that wake the window. [`Desk`] is the pure part
//! between [`super::Talk`] and the socket: the conversation's speech
//! tickets and the socket's utterance ids (a speech's id comes with the
//! reply to its first `speak`, so text added before it waits), what each
//! reply answers, and the events turned into [`Heard`] and [`Spoke`].

use super::{Do, EchoStatus, Heard, Spoke};
use nova_agent::Waker;
use nova_ipc::{Event, ListenMode, Message, Request, SpeechPriority};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
};

/// What came from the socket.
#[derive(Debug, Clone, PartialEq)]
pub enum Got {
    /// A reply (in the order of the requests) or an event.
    Message(Message),
    /// The connection could not be made, or broke.
    Lost(String),
}

/// The control socket, as the conversation uses it.
pub trait Voice {
    /// Send `req`; connects on first use.
    fn send(&mut self, req: Request);
    /// What came since the last call. Never waits.
    fn received(&mut self) -> Vec<Got>;
    /// Let the connection go once what was sent is written: nothing of the
    /// system's comes to a window that does not talk.
    fn close(&mut self) {}
}

/// The compositor's control socket: a thread reads it and wakes the
/// window, another writes to it. Connected with the first request and
/// subscribed at once (speech events come to subscribers); after a loss
/// the next request connects again.
pub struct Socket {
    path: PathBuf,
    wake: Waker,
    link: Option<(Sender<Request>, Receiver<Got>)>,
}

impl Socket {
    /// The socket of the compositor this window runs on.
    pub fn new(wake: Waker) -> Self {
        Self::at(nova_ipc::socket_path(), wake)
    }

    pub fn at(path: PathBuf, wake: Waker) -> Self {
        Self { path, wake, link: None }
    }

    fn connect(&mut self) -> Result<(), String> {
        let stream = UnixStream::connect(&self.path).map_err(|e| crate::words::chat::no_link_to_nova(&self.path.display(), &e))?;
        let reader = stream.try_clone().map_err(|e| e.to_string())?;
        let (req_tx, req_rx) = mpsc::channel::<Request>();
        let (got_tx, got_rx) = mpsc::channel();
        let (wake, got) = (self.wake.clone(), got_tx.clone());
        std::thread::Builder::new()
            .name("nova-brain-voice-in".into())
            .spawn(move || {
                for line in BufReader::new(reader).lines() {
                    let got = match line {
                        Ok(line) => match serde_json::from_str::<Message>(&line) {
                            Ok(msg) => Got::Message(msg),
                            Err(err) => {
                                tracing::warn!(%err, "talk: a line of the control socket this build does not read");
                                continue;
                            }
                        },
                        Err(err) => Got::Lost(crate::words::chat::nova_link_lost_for(&err)),
                    };
                    let lost = matches!(got, Got::Lost(_));
                    if got_tx.send(got).is_err() || lost {
                        break;
                    }
                    wake();
                }
                let _ = got_tx.send(Got::Lost(crate::words::chat::nova_link_lost().into()));
                wake();
            })
            .map_err(|e| e.to_string())?;
        let wake = self.wake.clone();
        std::thread::Builder::new()
            .name("nova-brain-voice-out".into())
            .spawn(move || {
                let mut stream = stream;
                for req in std::iter::once(Request::Subscribe).chain(req_rx) {
                    if let Err(err) = stream.write_all(&nova_ipc::to_line(&req)) {
                        let _ = got.send(Got::Lost(crate::words::chat::nova_link_lost_for(&err)));
                        wake();
                        break;
                    }
                }
                // The window let go: the reader sees the end too.
                let _ = stream.shutdown(std::net::Shutdown::Both);
            })
            .map_err(|e| e.to_string())?;
        self.link = Some((req_tx, got_rx));
        Ok(())
    }
}

impl Voice for Socket {
    fn send(&mut self, req: Request) {
        if self.link.is_none() {
            if let Err(why) = self.connect() {
                tracing::warn!(%why, "talk: no control socket");
                // Said through `received`, like any loss.
                let (tx, rx) = mpsc::channel();
                let _ = tx.send(Got::Lost(why));
                self.link = Some((mpsc::channel().0, rx));
                (self.wake)();
                return;
            }
        }
        if let Some((tx, _)) = &self.link {
            let _ = tx.send(req);
        }
    }

    fn close(&mut self) {
        // The writer sends what it has, then shuts the socket; the reader ends with it.
        self.link = None;
    }

    fn received(&mut self) -> Vec<Got> {
        let Some((_, rx)) = &self.link else { return Vec::new() };
        let got: Vec<Got> = rx.try_iter().collect();
        if got.iter().any(|g| matches!(g, Got::Lost(_))) {
            // The next request connects anew.
            self.link = None;
        }
        got
    }
}

/// What a reply answers.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    Subscribe,
    Listen(bool),
    /// The microphone asked to doze or listen in full ([`Do::Doze`]): a
    /// refusal (a desktop of an older build) changes nothing — it listens
    /// in full, and the pause is the conversation's all the same.
    Doze,
    /// The first `speak` of speech `ticket` (its id comes with the reply);
    /// `text`: what it said, `more`: whether it stayed open.
    Speak { ticket: u64, text: String, more: bool },
    /// Text added to speech `ticket`.
    Append { ticket: u64, text: String, more: bool },
    Stop,
    /// Speech `ticket` asked to pause (or to go on): a desktop of an older
    /// build refuses, and the conversation cuts it off instead.
    Hold { ticket: u64, paused: bool },
    Settings,
}

/// What the conversation gets from the voice.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Heard(Heard),
    Spoke(u64, Spoke),
    /// The socket went away: the conversation is over.
    Lost(String),
    /// Settings could not be shown.
    Refused(String),
    /// The desktop could not pause speech ([`Do::Pause`]): an older build.
    PauseRefused,
    /// Text added to speech `ticket` was refused: the speech had ended (the
    /// voice closed it after a long wait) before the text reached it, and
    /// its end has come already. The conversation says it otherwise.
    Unsaid { ticket: u64, text: String, more: bool },
}

/// Speeches stopped whose last word — how much of them was heard
/// ([`Event::SpeechHeard`]) — is still to come, at most: it comes within
/// moments of the stop, so the last few are plenty (a count, not a clock).
const STOPPED_KEPT: usize = 16;

/// How the desktop refuses a speech it does not have (`nova-voice-shell`'s
/// `Speech::hold`): over already, not a desktop that cannot pause.
const GONE: &str = "no speech ";

/// Speech tickets and utterance ids, and what each reply answers.
#[derive(Debug, Default)]
pub struct Desk {
    pending: VecDeque<Pending>,
    /// Ticket → utterance id, and back.
    ids: HashMap<u64, u64>,
    tickets: HashMap<u64, u64>,
    /// Text added before the speech's id came, in order.
    held: HashMap<u64, Vec<(String, bool)>>,
    /// Silenced before its id came: stopped when it comes.
    hushed: HashSet<u64>,
    /// Paused (`true`) or let go on before its id came: asked when it comes.
    holds: HashMap<u64, bool>,
    /// Stopped: utterance id, ticket, and whether the ticket was said in
    /// more than one speech ([`STOPPED_KEPT`]).
    stopped: VecDeque<(u64, u64, bool)>,
    /// Tickets said in more than one speech (text added after the voice
    /// closed the first went as a speech of its own): the voice counts the
    /// characters heard from each speech's start, not the ticket's, so what
    /// it says of them is not taken. Emptied when no speech is left.
    split: HashSet<u64>,
    connected: bool,
}

impl Desk {
    /// The requests `effect` makes (none for the window's own effects).
    pub fn order(&mut self, effect: &Do) -> Vec<Request> {
        self.subscribed();
        let mut out = Vec::new();
        match effect {
            Do::Listen | Do::Unlisten => {
                let on = *effect == Do::Listen;
                self.pending.push_back(Pending::Listen(on));
                out.push(Request::Listen { on, mode: Default::default() });
            }
            // A refusal is the listening's: talk goes off saying why.
            Do::ListenDozing => {
                self.pending.push_back(Pending::Listen(true));
                out.push(Request::Listen { on: true, mode: ListenMode::Wake });
            }
            Do::Speak { ticket, text, more } => out.push(self.speak(*ticket, text.clone(), *more)),
            Do::Append { ticket, text, more } => match self.ids.get(ticket) {
                Some(&utterance) => {
                    self.pending.push_back(Pending::Append { ticket: *ticket, text: text.clone(), more: *more });
                    out.push(Request::Speak { text: text.clone(), voice: None, priority: SpeechPriority::Conversation, utterance: Some(utterance), more: *more, agent: false });
                }
                None => self.held.entry(*ticket).or_default().push((text.clone(), *more)),
            },
            Do::Pause(tickets) | Do::Resume(tickets) => {
                let paused = matches!(effect, Do::Pause(_));
                for ticket in tickets {
                    match self.ids.get(ticket) {
                        Some(&utterance) => out.push(self.hold(*ticket, utterance, paused)),
                        None => drop(self.holds.insert(*ticket, paused)),
                    }
                }
            }
            Do::Hush(tickets) => {
                for ticket in tickets {
                    self.held.remove(ticket);
                    self.holds.remove(ticket);
                    match self.ids.remove(ticket) {
                        Some(utterance) => {
                            self.tickets.remove(&utterance);
                            self.stopped(utterance, *ticket);
                            self.pending.push_back(Pending::Stop);
                            out.push(Request::StopSpeech { utterance: Some(utterance) });
                        }
                        None => {
                            self.hushed.insert(*ticket);
                        }
                    }
                }
            }
            Do::Doze(on) => {
                // The microphone goes on in the other mode: never off.
                self.pending.push_back(Pending::Doze);
                out.push(Request::Listen { on: true, mode: if *on { ListenMode::Wake } else { ListenMode::Conversation } });
            }
            Do::Send(_) | Do::Interrupt | Do::QuickSaid { .. } | Do::Unheard { .. } | Do::AnswerAloud { .. } | Do::AnswerTask { .. } => {}
        }
        out
    }

    /// Show Settings → Голос.
    pub fn settings(&mut self) -> Vec<Request> {
        self.of_settings(Request::OpenSettings { section: Some("speech".into()) })
    }

    /// `req`, one of Settings' (a section to show, a control to press):
    /// its refusal is told.
    pub fn of_settings(&mut self, req: Request) -> Vec<Request> {
        self.subscribed();
        self.pending.push_back(Pending::Settings);
        vec![req]
    }

    /// A new connection subscribes before anything ([`Socket`] does it by
    /// itself): its reply comes first.
    fn subscribed(&mut self) {
        if !self.connected {
            self.connected = true;
            self.pending.push_back(Pending::Subscribe);
        }
    }

    /// Speech `utterance` of `ticket` is stopped: how much of it was heard is still to come.
    fn stopped(&mut self, utterance: u64, ticket: u64) {
        if self.stopped.len() == STOPPED_KEPT {
            self.stopped.pop_front();
        }
        self.stopped.push_back((utterance, ticket, self.split.contains(&ticket)));
        self.over();
    }

    fn hold(&mut self, ticket: u64, utterance: u64, paused: bool) -> Request {
        self.pending.push_back(Pending::Hold { ticket, paused });
        Request::HoldSpeech { utterance, paused }
    }

    /// A speech of `ticket` is asked for and its id has not come yet.
    fn speaking(&self, ticket: u64) -> bool {
        self.pending.iter().any(|p| matches!(p, Pending::Speak { ticket: t, .. } if *t == ticket))
    }

    fn speak(&mut self, ticket: u64, text: String, more: bool) -> Request {
        self.pending.push_back(Pending::Speak { ticket, text: text.clone(), more });
        Request::Speak { text, voice: None, priority: SpeechPriority::Conversation, utterance: None, more, agent: false }
    }

    /// What came: more requests to send, and what the conversation is told.
    pub fn take(&mut self, got: Got) -> (Vec<Request>, Vec<Input>) {
        let mut out = (Vec::new(), Vec::new());
        match got {
            Got::Lost(why) => {
                *self = Desk::default();
                out.1.push(Input::Lost(why));
            }
            Got::Message(Message::Event { event }) => {
                if let Some(input) = self.event(event) {
                    out.1.push(input);
                }
            }
            Got::Message(reply) => {
                let Some(pending) = self.pending.pop_front() else { return out };
                let refused = match &reply {
                    Message::Error { message } => Some(message.clone()),
                    _ => None,
                };
                match (pending, reply) {
                    (Pending::Speak { ticket, .. }, Message::Speech { utterance }) => {
                        if self.hushed.remove(&ticket) {
                            self.stopped(utterance, ticket);
                            self.pending.push_back(Pending::Stop);
                            out.0.push(Request::StopSpeech { utterance: Some(utterance) });
                            return out;
                        }
                        // The speech service's id of it: its lines in the journal (`speech: … id=`) are this ticket's.
                        tracing::info!(ticket, utterance, "talk: speech ticket is the service's utterance");
                        self.ids.insert(ticket, utterance);
                        self.tickets.insert(utterance, ticket);
                        for (text, more) in self.held.remove(&ticket).unwrap_or_default() {
                            self.pending.push_back(Pending::Append { ticket, text: text.clone(), more });
                            out.0.push(Request::Speak { text, voice: None, priority: SpeechPriority::Conversation, utterance: Some(utterance), more, agent: false });
                        }
                        if let Some(paused) = self.holds.remove(&ticket) {
                            out.0.push(self.hold(ticket, utterance, paused));
                        }
                    }
                    (Pending::Speak { ticket, .. }, _) => {
                        self.held.remove(&ticket);
                        if !self.hushed.remove(&ticket) {
                            out.1.push(Input::Spoke(ticket, Spoke::Refused(refused.unwrap_or_else(|| crate::words::talk::voice_silent().into()))));
                        }
                    }
                    // The speech no longer takes text (it waited too long and
                    // was closed as it was): the rest goes as a speech of its own.
                    (Pending::Append { ticket, text, more }, Message::Error { .. }) if self.ids.contains_key(&ticket) => {
                        if let Some(old) = self.ids.remove(&ticket) {
                            self.tickets.remove(&old);
                        }
                        self.split.insert(ticket);
                        if !text.trim().is_empty() || more {
                            out.0.push(self.speak(ticket, text.trim_start().to_string(), more));
                        }
                    }
                    // Sent before the speech it went to was said again as one of its own: it follows that.
                    (Pending::Append { ticket, text, more }, Message::Error { .. }) if self.speaking(ticket) => {
                        self.held.entry(ticket).or_default().push((text, more));
                    }
                    // The speech's end came before this refusal (the desktop forgets
                    // a speech once it ends): the conversation says the text anew.
                    (Pending::Append { ticket, text, more }, Message::Error { message }) => {
                        tracing::info!(ticket, %message, "talk: text came after its speech ended");
                        out.1.push(Input::Unsaid { ticket, text, more });
                    }
                    // The speech was over by the time the pause came (its end is on its way): nothing
                    // to pause, and the others paused with it stay paused (#1382).
                    (Pending::Hold { ticket, paused: true }, Message::Error { message }) if message.starts_with(GONE) => {
                        tracing::info!(ticket, %message, "talk: a speech was over before its pause");
                    }
                    (Pending::Hold { paused: true, .. }, Message::Error { message }) => {
                        tracing::info!(%message, "talk: the desktop does not pause speech");
                        out.1.push(Input::PauseRefused);
                    }
                    // Gone at the service, or never paused there (an older
                    // build plays it on): either way nothing to go on with.
                    (Pending::Hold { ticket, paused: false }, Message::Error { message }) => {
                        tracing::info!(ticket, %message, "talk: a paused speech could not go on");
                    }
                    (Pending::Listen(true), Message::Error { message }) => out.1.push(Input::Heard(Heard::Refused(message))),
                    (Pending::Settings, Message::Error { message }) => out.1.push(Input::Refused(message)),
                    _ => {}
                }
            }
        }
        out
    }

    /// A speech is over: with none left, no ticket is in several any more.
    fn over(&mut self) {
        if self.ids.is_empty() && !self.pending.iter().any(|p| matches!(p, Pending::Speak { .. })) {
            self.split.clear();
        }
    }

    fn event(&mut self, event: Event) -> Option<Input> {
        let ticket = |desk: &Desk, utterance: u64| desk.tickets.get(&utterance).copied();
        Some(match event {
            Event::SpeechStarted { utterance } => Input::Spoke(ticket(self, utterance)?, Spoke::Started),
            Event::SpeechEnded { utterance, reason } => {
                let t = self.tickets.remove(&utterance)?;
                self.ids.remove(&t);
                self.over();
                Input::Spoke(t, Spoke::Ended(reason))
            }
            Event::SpeechFailed { utterance, reason } => {
                let t = self.tickets.remove(&utterance)?;
                self.ids.remove(&t);
                self.over();
                Input::Spoke(t, Spoke::Failed(reason))
            }
            // Of a speech paused, or the last word of one stopped.
            Event::SpeechHeard { utterance, chars, exact } => {
                let (t, split) = match self.tickets.get(&utterance) {
                    Some(t) => (*t, self.split.contains(t)),
                    None => {
                        let at = self.stopped.iter().position(|(u, ..)| *u == utterance)?;
                        let (_, t, split) = self.stopped.remove(at)?;
                        (t, split)
                    }
                };
                if split {
                    tracing::info!(ticket = t, utterance, chars, "talk: heard of a ticket said in several speeches: not counted from its start, not taken");
                    return None;
                }
                Input::Spoke(t, Spoke::Heard(chars as usize, exact))
            }
            Event::Heard { text } => Input::Heard(Heard::Phrase(text)),
            Event::Hearing { text, tail } => Input::Heard(Heard::Hearing { text, tail }),
            Event::Level { level } => Input::Heard(Heard::Level(level)),
            Event::Voice { on } => Input::Heard(Heard::Voice(on)),
            Event::Near { on } => Input::Heard(Heard::Near(on)),
            Event::Listening { state, echo, reason } => Input::Heard(Heard::Listening { state, echo: EchoStatus::of(echo.as_deref()), reason }),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_ipc::{ListenState, SpeechEnd};

    fn reply(msg: Message) -> Got {
        Got::Message(msg)
    }
    fn event(event: Event) -> Got {
        Got::Message(Message::Event { event })
    }
    fn speak(text: &str, utterance: Option<u64>, more: bool) -> Request {
        Request::Speak { text: text.into(), voice: None, priority: SpeechPriority::Conversation, utterance, more, agent: false }
    }

    #[test]
    fn a_streamed_answer_is_one_utterance_and_text_added_early_waits_for_its_id() {
        let mut d = Desk::default();
        assert_eq!(d.order(&Do::Listen), [Request::Listen { on: true, mode: Default::default() }]);
        assert_eq!(d.order(&Do::Speak { ticket: 1, text: "Сейчас.".into(), more: true }), [speak("Сейчас.", None, true)]);
        // Added before the id came: held.
        assert!(d.order(&Do::Append { ticket: 1, text: " Смотрю.".into(), more: true }).is_empty());
        assert_eq!(d.take(reply(Message::Ok)), (vec![], vec![]), "subscribed");
        assert_eq!(d.take(reply(Message::Ok)), (vec![], vec![]), "listening");
        let (reqs, inputs) = d.take(reply(Message::Speech { utterance: 40 }));
        assert_eq!((reqs, inputs), (vec![speak(" Смотрю.", Some(40), true)], vec![]));
        assert_eq!(d.order(&Do::Append { ticket: 1, text: String::new(), more: false }), [speak("", Some(40), false)]);
        d.take(reply(Message::Speech { utterance: 40 }));
        d.take(reply(Message::Speech { utterance: 40 }));
        // Its events come back as the ticket's.
        assert_eq!(d.take(event(Event::SpeechStarted { utterance: 40 })).1, [Input::Spoke(1, Spoke::Started)]);
        assert_eq!(d.take(event(Event::SpeechStarted { utterance: 41 })).1, [], "somebody else's speech");
        assert_eq!(d.take(event(Event::SpeechEnded { utterance: 40, reason: SpeechEnd::Done })).1, [Input::Spoke(1, Spoke::Ended(SpeechEnd::Done))]);
    }

    #[test]
    fn a_speech_pauses_and_goes_on_by_its_id_and_an_older_desktop_s_refusal_is_told() {
        let mut d = Desk::default();
        d.order(&Do::Speak { ticket: 1, text: "Сейчас.".into(), more: false });
        // Paused before its id came: asked as soon as it comes.
        assert!(d.order(&Do::Pause(vec![1])).is_empty());
        d.take(reply(Message::Ok));
        let (reqs, _) = d.take(reply(Message::Speech { utterance: 40 }));
        assert_eq!(reqs, [Request::HoldSpeech { utterance: 40, paused: true }]);
        assert_eq!(d.take(reply(Message::Ok)).1, [], "paused");
        assert_eq!(d.order(&Do::Resume(vec![1])), [Request::HoldSpeech { utterance: 40, paused: false }]);
        assert_eq!(d.take(reply(Message::Ok)).1, []);
        // A desktop of an older build does not know the request: the conversation hears it.
        assert_eq!(d.order(&Do::Pause(vec![1])), [Request::HoldSpeech { utterance: 40, paused: true }]);
        let refusal = Message::Error { message: "bad request: unknown variant `hold_speech`".into() };
        assert_eq!(d.take(reply(refusal.clone())).1, [Input::PauseRefused]);
        // A speech over before its pause came: not a refusal (#1382).
        assert_eq!(d.order(&Do::Pause(vec![1])), [Request::HoldSpeech { utterance: 40, paused: true }]);
        assert!(d.take(reply(Message::Error { message: "no speech 40".into() })).1.is_empty());
        assert_eq!(d.order(&Do::Resume(vec![1])), [Request::HoldSpeech { utterance: 40, paused: false }]);
        assert_eq!(d.take(reply(refusal)).1, [], "nothing paused to go on with");
        // Hushed: a pause asked before its id is forgotten with it.
        d.order(&Do::Speak { ticket: 2, text: "Ещё.".into(), more: false });
        d.order(&Do::Pause(vec![2]));
        d.order(&Do::Hush(vec![2]));
        assert_eq!(d.take(reply(Message::Speech { utterance: 41 })).0, [Request::StopSpeech { utterance: Some(41) }]);
    }

    #[test]
    fn a_paused_microphone_dozes_and_an_older_desktop_s_refusal_changes_nothing() {
        let mut d = Desk::default();
        d.order(&Do::Listen);
        assert_eq!(d.order(&Do::Doze(true)), [Request::Listen { on: true, mode: ListenMode::Wake }]);
        assert_eq!(d.order(&Do::Doze(false)), [Request::Listen { on: true, mode: ListenMode::Conversation }]);
        for _ in 0..2 {
            d.take(reply(Message::Ok));
        }
        // A desktop that knows no dozing refuses it: the talk goes on, listening in full.
        assert_eq!(d.take(reply(Message::Error { message: "unknown variant `wake`".into() })), (Vec::new(), Vec::new()));
    }

    #[test]
    fn talk_resumed_paused_listens_dozing_from_the_start_and_a_refusal_ends_it() {
        let mut d = Desk::default();
        assert_eq!(d.order(&Do::ListenDozing), [Request::Listen { on: true, mode: ListenMode::Wake }]);
        d.take(reply(Message::Ok));
        let (_, inputs) = d.take(reply(Message::Error { message: "another client listens to the user".into() }));
        assert!(matches!(inputs.as_slice(), [Input::Heard(Heard::Refused(_))]), "{inputs:?}");
    }

    #[test]
    fn hushing_stops_by_id_or_as_soon_as_the_id_comes() {
        let mut d = Desk::default();
        d.order(&Do::Speak { ticket: 1, text: "Раз.".into(), more: true });
        d.order(&Do::Speak { ticket: 2, text: "Два.".into(), more: false });
        d.take(reply(Message::Ok));
        d.take(reply(Message::Speech { utterance: 7 }));
        // Ticket 1 is known, ticket 2 not yet.
        assert_eq!(d.order(&Do::Hush(vec![1, 2])), [Request::StopSpeech { utterance: Some(7) }]);
        assert_eq!(d.take(reply(Message::Speech { utterance: 8 })).0, [Request::StopSpeech { utterance: Some(8) }]);
        d.take(reply(Message::Ok));
        d.take(reply(Message::Ok));
        assert!(d.take(event(Event::SpeechEnded { utterance: 7, reason: SpeechEnd::Stopped })).1.is_empty(), "forgotten when hushed");
    }

    /// How much of a speech was heard comes while it is paused, and after
    /// its end for one stopped: both reach the conversation by its ticket.
    #[test]
    fn how_much_was_heard_reaches_the_ticket_of_a_paused_and_of_a_stopped_speech() {
        let mut d = Desk::default();
        d.order(&Do::Speak { ticket: 1, text: "Раз два три.".into(), more: false });
        d.take(reply(Message::Ok));
        d.take(reply(Message::Speech { utterance: 7 }));
        assert_eq!(d.take(event(Event::SpeechHeard { utterance: 7, chars: 4, exact: true })).1, [Input::Spoke(1, Spoke::Heard(4, true))], "paused");
        d.order(&Do::Hush(vec![1]));
        d.take(reply(Message::Ok));
        assert!(d.take(event(Event::SpeechEnded { utterance: 7, reason: SpeechEnd::Stopped })).1.is_empty());
        assert_eq!(d.take(event(Event::SpeechHeard { utterance: 7, chars: 8, exact: true })).1, [Input::Spoke(1, Spoke::Heard(8, true))], "stopped: its last word");
        assert!(d.take(event(Event::SpeechHeard { utterance: 7, chars: 8, exact: true })).1.is_empty(), "once");
        assert!(d.take(event(Event::SpeechHeard { utterance: 99, chars: 1, exact: true })).1.is_empty(), "another client's speech");
        // Hushed before its id came: stopped when it comes, and still heard of.
        d.order(&Do::Speak { ticket: 2, text: "Два.".into(), more: false });
        d.order(&Do::Hush(vec![2]));
        d.take(reply(Message::Speech { utterance: 8 }));
        assert_eq!(d.take(event(Event::SpeechHeard { utterance: 8, chars: 0, exact: true })).1, [Input::Spoke(2, Spoke::Heard(0, true))]);
        // Only the last few stopped are kept.
        for ticket in 10..10 + 2 * STOPPED_KEPT as u64 {
            d.order(&Do::Speak { ticket, text: "Ещё.".into(), more: false });
            d.take(reply(Message::Speech { utterance: 100 + ticket }));
            d.order(&Do::Hush(vec![ticket]));
            d.take(reply(Message::Ok));
        }
        assert_eq!(d.stopped.len(), STOPPED_KEPT);
        assert!(d.take(event(Event::SpeechHeard { utterance: 110, chars: 1, exact: true })).1.is_empty(), "long forgotten");
    }

    /// A ticket whose text went on as a speech of its own (the voice closed
    /// the first): the voice counts each speech from its own start, so what
    /// it says was heard is not the ticket's place and is not taken.
    #[test]
    fn what_was_heard_of_a_ticket_said_in_two_speeches_is_not_taken() {
        let mut d = Desk::default();
        d.order(&Do::Speak { ticket: 3, text: "Начало.".into(), more: true });
        d.take(reply(Message::Ok));
        d.take(reply(Message::Speech { utterance: 9 }));
        d.order(&Do::Append { ticket: 3, text: " Дальше.".into(), more: true });
        d.take(reply(Message::Error { message: "speech 9 takes no more text".into() }));
        d.take(reply(Message::Speech { utterance: 10 }));
        assert!(d.take(event(Event::SpeechHeard { utterance: 10, chars: 3, exact: true })).1.is_empty(), "paused");
        d.order(&Do::Hush(vec![3]));
        assert!(d.take(event(Event::SpeechHeard { utterance: 10, chars: 3, exact: true })).1.is_empty(), "stopped");
        assert!(d.split.is_empty(), "no speech left: forgotten");
        // Review 14.11: another speech stopped while the ticket's second one is still on its way
        // (asked for, its id not here yet) must not forget that the ticket is in two.
        let mut d = Desk::default();
        d.order(&Do::Speak { ticket: 3, text: "Начало.".into(), more: true });
        d.order(&Do::Speak { ticket: 4, text: "Другое.".into(), more: false });
        d.take(reply(Message::Ok));
        d.take(reply(Message::Speech { utterance: 9 }));
        d.take(reply(Message::Speech { utterance: 11 }));
        d.order(&Do::Append { ticket: 3, text: " Дальше.".into(), more: true });
        d.take(reply(Message::Error { message: "speech 9 takes no more text".into() }));
        d.order(&Do::Hush(vec![4]));
        assert!(d.split.contains(&3), "its second speech is asked for: still in two");
        d.take(reply(Message::Speech { utterance: 10 }));
        d.take(reply(Message::Ok));
        assert!(d.take(event(Event::SpeechHeard { utterance: 10, chars: 3, exact: true })).1.is_empty());
    }

    #[test]
    fn a_closed_speech_goes_on_as_a_new_one_and_refusals_are_said() {
        let mut d = Desk::default();
        d.order(&Do::Speak { ticket: 3, text: "Начало.".into(), more: true });
        d.take(reply(Message::Ok));
        d.take(reply(Message::Speech { utterance: 9 }));
        d.order(&Do::Append { ticket: 3, text: " Дальше.".into(), more: true });
        let (reqs, inputs) = d.take(reply(Message::Error { message: "speech 9 takes no more text".into() }));
        assert_eq!((reqs, inputs), (vec![speak("Дальше.", None, true)], vec![]));
        assert_eq!(d.take(reply(Message::Speech { utterance: 10 })).0, []);
        assert_eq!(d.take(event(Event::SpeechStarted { utterance: 10 })).1, [Input::Spoke(3, Spoke::Started)]);
        // A refused first speak and a refused listen are told.
        d.order(&Do::Speak { ticket: 4, text: "Тест.".into(), more: false });
        assert_eq!(d.take(reply(Message::Error { message: "the session is locked".into() })).1, [Input::Spoke(4, Spoke::Refused("the session is locked".into()))]);
        d.order(&Do::Listen);
        assert_eq!(d.take(reply(Message::Error { message: "another client listens to the user".into() })).1, [Input::Heard(Heard::Refused("another client listens to the user".into()))]);
    }

    /// Review 13.11: the speech's end came before the refusal of text sent
    /// to it (the desktop forgets a speech once it ends): the text is told
    /// to the conversation, not dropped; a second one on its way, sent
    /// before the speech was said again, follows that new speech.
    #[test]
    fn text_refused_after_its_speech_ended_is_told_and_one_behind_it_follows() {
        let mut d = Desk::default();
        d.order(&Do::Speak { ticket: 3, text: "Начало.".into(), more: true });
        d.take(reply(Message::Ok));
        d.take(reply(Message::Speech { utterance: 9 }));
        d.order(&Do::Append { ticket: 3, text: " Дальше.".into(), more: true });
        assert_eq!(d.take(event(Event::SpeechEnded { utterance: 9, reason: SpeechEnd::Done })).1, [Input::Spoke(3, Spoke::Ended(SpeechEnd::Done))]);
        let (reqs, inputs) = d.take(reply(Message::Error { message: "speech 9 takes no more text".into() }));
        assert!(reqs.is_empty());
        assert_eq!(inputs, [Input::Unsaid { ticket: 3, text: " Дальше.".into(), more: true }]);
        // Two on their way, no end yet: the first is said again, the second follows it.
        d.order(&Do::Speak { ticket: 5, text: "Раз.".into(), more: true });
        d.take(reply(Message::Speech { utterance: 11 }));
        d.order(&Do::Append { ticket: 5, text: " Два.".into(), more: true });
        d.order(&Do::Append { ticket: 5, text: " Три.".into(), more: false });
        assert_eq!(d.take(reply(Message::Error { message: "speech 11 takes no more text".into() })).0, [speak("Два.", None, true)]);
        assert_eq!(d.take(reply(Message::Error { message: "speech 11 takes no more text".into() })), (vec![], vec![]));
        assert_eq!(d.take(reply(Message::Speech { utterance: 12 })).0, [speak(" Три.", Some(12), false)]);
    }

    #[test]
    fn the_microphone_s_events_and_a_lost_socket() {
        let mut d = Desk::default();
        let listening = Event::Listening { state: ListenState::On, echo: Some("cancelled".into()), reason: None };
        assert_eq!(d.take(event(listening)).1, [Input::Heard(Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::Cancelled), reason: None })]);
        assert_eq!(d.take(event(Event::Hearing { text: "Который".into(), tail: "Который".into() })).1, [Input::Heard(Heard::Hearing { text: "Который".into(), tail: "Который".into() })]);
        assert_eq!(d.take(event(Event::Heard { text: "Который час?".into() })).1, [Input::Heard(Heard::Phrase("Который час?".into()))]);
        assert_eq!(d.take(event(Event::Level { level: 0.3 })).1, [Input::Heard(Heard::Level(0.3))]);
        assert_eq!(d.take(event(Event::Voice { on: true })).1, [Input::Heard(Heard::Voice(true))]);
        assert_eq!(d.take(event(Event::Near { on: true })).1, [Input::Heard(Heard::Near(true))]);
        assert!(d.take(event(Event::WindowClosed { id: 3 })).1.is_empty());
        assert_eq!(d.settings(), [Request::OpenSettings { section: Some("speech".into()) }]);
        assert_eq!(d.take(Got::Lost("нет".into())).1, [Input::Lost("нет".into())]);
        assert_eq!(d.order(&Do::Speak { ticket: 5, text: "Снова.".into(), more: false }), [speak("Снова.", None, false)], "a new connection");
    }

    /// A control socket that answers as the compositor does: `ok` to
    /// `subscribe` and `listen`, an id to `speak`, then a phrase and the
    /// speech's start; it hangs up after a `stop_speech`.
    fn fake_compositor(path: PathBuf, asked: std::sync::Arc<std::sync::Mutex<Vec<Request>>>) {
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut out = stream.try_clone().unwrap();
            let mut say = |m: Message| out.write_all(&nova_ipc::to_line(&m)).is_ok();
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let req: Request = serde_json::from_str(&line).unwrap();
                asked.lock().unwrap().push(req.clone());
                match req {
                    Request::Speak { utterance, .. } => {
                        say(Message::Speech { utterance: utterance.unwrap_or(21) });
                        say(Message::Event { event: Event::SpeechStarted { utterance: 21 } });
                    }
                    Request::Listen { .. } => {
                        say(Message::Ok);
                        say(Message::Event { event: Event::Heard { text: "Привет".into() } });
                    }
                    Request::StopSpeech { .. } => return,
                    _ => drop(say(Message::Ok)),
                }
            }
        });
    }

    #[test]
    fn the_window_starts_no_voice_service_of_its_own() {
        // Without the voice service's crate the window cannot start or speak
        // to a `nova-voxd`: the compositor's one voice does it all.
        for toml in [include_str!("../../Cargo.toml"), include_str!("../../../nova-brain-app/Cargo.toml")] {
            assert!(!toml.contains("nova-voice"), "{toml}");
        }
    }

    #[test]
    fn the_socket_subscribes_first_and_wakes_the_window_with_what_comes() {
        use std::sync::{atomic::AtomicUsize, atomic::Ordering, Arc, Mutex};
        let dir = std::env::temp_dir().join(format!("nova-brain-voice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("comp.sock");
        let asked = Arc::new(Mutex::new(Vec::new()));
        fake_compositor(path.clone(), asked.clone());
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let mut socket = Socket::at(path, Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        }));
        let mut desk = Desk::default();
        let mut inputs = Vec::new();
        for effect in [Do::Listen, Do::Speak { ticket: 1, text: "Здравствуйте.".into(), more: true }] {
            for req in desk.order(&effect) {
                socket.send(req);
            }
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while inputs.len() < 2 {
            assert!(std::time::Instant::now() < deadline, "{inputs:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
            for got in socket.received() {
                let (reqs, more) = desk.take(got);
                assert!(reqs.is_empty());
                inputs.extend(more);
            }
        }
        assert_eq!(inputs, [Input::Heard(Heard::Phrase("Привет".into())), Input::Spoke(1, Spoke::Started)]);
        assert!(woken.load(Ordering::Relaxed) > 0, "the window was woken");
        assert_eq!(asked.lock().unwrap()[0], Request::Subscribe, "speech events come to subscribers");
        // The compositor goes away: the conversation hears of it.
        for req in desk.order(&Do::Hush(vec![1])) {
            socket.send(req);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
            if socket.received().into_iter().any(|g| matches!(desk.take(g).1.as_slice(), [Input::Lost(_)])) {
                break;
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

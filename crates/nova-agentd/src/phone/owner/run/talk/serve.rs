// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One admitted `Intent::Talk` connection, run: the session's talk is taken in a release turn (a session that does
//! not talk by voice gets a signed `Error(Unsupported)`, never a lease), the session's journal is followed live
//! (Attach after its end), `nova-voxd` hears the phone's audio and speaks to the phone (`Source::Client`,
//! `Sink::Client`), and every Hub request goes in its own release turn — so a revoke cuts it like any other. One
//! thread waits in `poll` on the TLS socket, `nova-voxd`'s pipe and a wake socket the Hub's lines and the talk's loss
//! arrive by; nothing ticks while nothing happens (the deadlines are `nova-voxd`'s acknowledgement, `Link::tick`, and a
//! streamed reply's words waiting for their clause, `direct::FLUSH`).
//! The lease ends on the phone's `Release`, its connection's end, the talk taken by another client (`Replaced`),
//! a cut binding, or `nova-voxd` failing; the talk is given back unless someone else holds it.
use super::direct::{self, Direct};
use super::lease::{self, Lease, Out};
use crate::phone::owner::ports::Respond;
use crate::{actor::Msg, phone::owner::{admission::Admitted, gate::Release, tls::Channel}, server::Client};
use super::super::{client_id, consume::{self, failed, turn}, exchange, End, Owner};
use nova_agent::{follow::Follow, wire::{Message, Request}};
use nova_phone::app::{voice::{Down, LostReason, Up, MAX_VOICE_FRAME, VOICE_MAGIC}, Document, Intent, Payload, ResultBody, Target};
use nova_phone::app::voice_direct::{DirectRefusal, Key, Purpose, Region};
use nova_voice::{audio::{Sink, Source}, wire::{Event, Priority, SessionOptions, Usage}, KeyJob, Link, Program, Voice, Watch};
use std::{cell::RefCell, collections::HashMap, io::{Read, Write}, os::{fd::AsRawFd, unix::net::UnixStream}, rc::Rc,
    sync::{mpsc, Arc}, thread, time::{Duration, Instant}};

/// A phrase ends after this much silence: the window's conversation's own pause (`nova-comp` voice service).
const PHRASE_PAUSE: Duration = Duration::from_millis(1200);
/// A temporary key must open its connection within this (the phone asks right before it connects); a key not used
/// by then is worth nothing to anyone who copies it.
const KEY_OPENS: u32 = 30;
/// How long the connection a key opened may last: a recognition socket for half an hour of talk (the phone asks a new
/// key to go on), one reply's speech for two minutes (`MAX_REPLY` read aloud takes well under that).
const STT_SESSION: u32 = 1800;
const TTS_SESSION: u32 = 120;
/// A streamed lease's speech key opens its connection when the turn is taken and keeps it while the agent writes
/// (thinking, tools, more messages) and the phone speaks: a turn's whole length, not one finished text's, so half an
/// hour as recognition's. A turn longer than that is rare; its speech ends there and the phone shows the rest.
const STREAM_SESSION: u32 = 1800;
/// The region of the owner's Soniox project: `nova-voxd` talks to `api.soniox.com` (`speech::soniox::API`), the US one.
const REGION: Region = Region::Us;

/// `nova-voxd` beside this program, or `NOVA_VOXD` (as the compositor finds it); `NOVA_VOXD_FAKE` runs it with
/// `--fake` (tests: no network, no keys).
pub(in super::super) fn voxd() -> Program {
    let program = match std::env::var_os("NOVA_VOXD").filter(|p| !p.is_empty()) {
        Some(path) => Program { path: path.into(), args: Vec::new() },
        None => Program::find("nova-voxd"),
    };
    if std::env::var_os("NOVA_VOXD_FAKE").is_some() { program.arg("--fake") } else { program }
}

/// The voice chosen in Settings → Голос (`settings.json` → `speech`), as the window's talk speaks.
pub(in super::super) fn voice() -> Voice {
    let read = std::fs::read(nova_agent::roles::settings_path()).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let speech = read.and_then(|v| v.get("speech").cloned()).and_then(|s| serde_json::from_value::<nova_voice::settings::SpeechSettings>(s).ok());
    speech.map(|mut s| { s.fix(); s.voice(None) }).unwrap_or_default()
}

/// One Hub talk request of the lease, in a release turn; its answer.
fn ask(owner: &Owner, admitted: &Admitted, client: &Client, target: &Target, req: Request) -> Result<(Release, Message), End> {
    let (reply, rx) = mpsc::channel();
    let (client, project) = (client.clone(), target.project.clone());
    let (release, ()) = turn(owner, admitted, move |hub| hub.phone(&client, &project, req, reply, Instant::now()))?;
    Ok((release, rx.recv().map_err(failed)?))
}

pub(in super::super) fn serve(owner: &Owner, admitted: &Admitted, channel: &mut Channel, id: u64, raw: &Arc<UnixStream>)
    -> Result<&'static str, End> {
    let Intent::Talk { target } = &admitted.intent else { return Err(failed("not a talk")) };
    let (tx, lines) = mpsc::sync_channel(crate::server::QUEUE);
    let (taken_tx, taken) = mpsc::channel();
    let mut client = Client::new(client_id(), tx, Some(raw.clone()));
    client.talk_taken = Some(taken_tx);
    client.not_said = true;
    let talk = Request::Talk { id: target.session, on: true, paused: false };
    let (release, answer) = ask(owner, admitted, &client, target, talk)?;
    if let Message::Error { message } = answer {
        tracing::info!(session = target.session, %message, "phone: the session does not talk by voice");
        let _ = owner.hub.send(Msg::Gone(client.id));
        let payload = Payload::Result { proof: admitted.proof, body: ResultBody::Error(nova_phone::ErrorCode::Unsupported) };
        let answer = owner.key.sign(Document { context: admitted.context.clone(), payload }).map_err(failed)?;
        let writer = exchange::gated(owner, channel, &release, id, raw)?;
        let sent = channel.send(&answer).and_then(|_| channel.close()).and_then(|_| channel.expect_clean_end());
        exchange::finish(owner, &writer);
        return sent.map(|_| "talk").map_err(failed);
    }
    // Live only: Attach after the journal's end replays nothing (an answer under way goes on in its pieces).
    let attached = consume::attach(owner, admitted, &client, target, u64::MAX);
    let writer = match attached.and_then(|_| exchange::gated(owner, channel, &release, id, raw)) {
        Ok(w) => w,
        Err(e) => { let _ = owner.hub.send(Msg::Gone(client.id)); return Err(e); }
    };
    let ran = run(owner, admitted, channel, &client, target, lines, taken, raw);
    // The talk goes back unless another client took it (then the Hub moved it already).
    if !matches!(ran, Ok(Some(LostReason::Replaced))) {
        let _ = ask(owner, admitted, &client, target, Request::Talk { id: target.session, on: false, paused: false });
    }
    let _ = owner.hub.send(Msg::Gone(client.id));
    let _ = channel.close();
    exchange::finish(owner, &writer);
    if exchange::cut(owner, &release) { return Err(End::Cut); }
    ran.map(|_| "talk").map_err(failed)
}

/// What wakes the lease besides the socket and `nova-voxd`.
enum Woke { Line(String), Taken }

/// Forwards `rx` into the lease's queue and wakes its `poll` by one byte on `wake`.
fn forward<T: Send + 'static>(rx: mpsc::Receiver<T>, to: mpsc::Sender<Woke>, mut wake: UnixStream, map: fn(T) -> Woke) -> std::io::Result<()> {
    thread::Builder::new().name("nova-phone-talk-wake".into()).spawn(move || {
        for item in rx { if to.send(map(item)).is_err() || wake.write_all(&[1]).is_err() { break; } }
    })?;
    Ok(())
}

#[allow(clippy::too_many_arguments)] // The lease's parts, each used once; a struct would only rename them.
fn run(owner: &Owner, admitted: &Admitted, channel: &mut Channel, client: &Client, target: &Target, lines: mpsc::Receiver<String>,
    taken: mpsc::Receiver<u64>, raw: &Arc<UnixStream>) -> std::io::Result<Option<LostReason>> {
    let (wake_rx, wake_tx) = UnixStream::pair()?;
    let (woke_tx, woke) = mpsc::channel();
    forward(lines, woke_tx.clone(), wake_tx.try_clone()?, Woke::Line)?;
    forward(taken, woke_tx, wake_tx, |_| Woke::Taken)?;
    let watched: Rc<RefCell<Option<Watch>>> = Rc::default();
    let w = watched.clone();
    let mut link = Link::new(voxd(), move |watch| { *w.borrow_mut() = Some(watch); true });
    link.start(SessionOptions { pause_after: Some(PHRASE_PAUSE), utterances: true, source: Source::Client, ..SessionOptions::default() });
    let spoken = voice();
    let mut lease = Lease::default();
    let lease_id = { use crate::phone::owner::ports::Fresh; super::super::Random.fresh() };
    channel.write_frame(&Down::encode(&Lease::granted(lease_id)).map_err(std::io::Error::other)?)?;
    let mut speeches: HashMap<u64, u32> = HashMap::new();
    let mut ids: HashMap<u32, u64> = HashMap::new();
    // Direct mode (`direct`): asked by the phone's first frame, granted once `nova-voxd` has a Soniox key; `streamed`:
    // asked with `DirectStream`.
    let (mut audio, mut asking, mut streamed, mut direct): (bool, bool, bool, Option<Direct>) = (false, false, false, None);
    let mut keys: HashMap<u64, u32> = HashMap::new();
    let reference: String = nova_phone::app::digest(&lease_id)[..8].iter().map(|b| format!("{b:02x}")).collect();
    let device = super::super::media::delivery(&admitted.registration.binding, &[0; 16]).device_id;
    let end = loop {
        let mut out = vec![];
        let mut said = vec![];
        let pipe = watched.borrow().as_ref().map(|w| w.lines.as_raw_fd()).unwrap_or(-1);
        let mut fds = [libc::pollfd { fd: raw.as_raw_fd(), events: libc::POLLIN | libc::POLLRDHUP, revents: 0 },
            libc::pollfd { fd: wake_rx.as_raw_fd(), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: pipe, events: libc::POLLIN, revents: 0 }];
        // Deadlines: `nova-voxd`'s acknowledgement, and a streamed reply's words waiting for their clause (`direct::FLUSH`).
        let now = Instant::now();
        let due = [link.ack_deadline(), direct.as_mut().and_then(|d| d.due(now))].into_iter().flatten().min();
        let timeout = due.map_or(-1, |at| at.saturating_duration_since(now).as_millis().min(i32::MAX as u128) as i32);
        // SAFETY: three initialized pollfds on descriptors this thread holds open for the call (-1 is ignored).
        if unsafe { libc::poll(fds.as_mut_ptr(), 3, timeout) } < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted { continue; }
            break Err(e);
        }
        if fds[0].revents != 0 || channel.buffered()? {
            loop {
                let frame = match channel.read_frame(MAX_VOICE_FRAME) {
                    Ok(f) => f,
                    // The phone's connection ended: the lease with it.
                    Err(_) => return Ok(None),
                };
                if !frame.starts_with(VOICE_MAGIC) { return Err(std::io::Error::other("not a voice frame")); }
                let up = Up::decode(&frame).map_err(std::io::Error::other)?;
                match (&mut direct, up) {
                    (Some(d), up) => said.extend(d.up(up, Instant::now())),
                    // Nothing goes before the owner answers `Direct`.
                    (None, _) if asking => out.push(Out::End(None)),
                    (None, Up::Direct | Up::DirectStream) if audio => out.extend(refuse(DirectRefusal::Late)),
                    (None, up @ (Up::Direct | Up::DirectStream)) => match direct::voiced(&voice()) {
                        None => out.extend(refuse(DirectRefusal::Voice)),
                        Some(_) => { link.cancel(); link.key_job(KeyJob::Check); asking = true; streamed = up == Up::DirectStream; }
                    },
                    (None, up) => { audio |= matches!(up, Up::Audio { .. }); out.extend(lease.up(up)); }
                }
                if !channel.buffered()? { break; }
            }
        }
        if fds[1].revents != 0 { let _ = (&wake_rx).read(&mut [0; 64]); }
        for woke in woke.try_iter() {
            match woke {
                Woke::Taken => out.push(Out::End(Some(LostReason::Replaced))),
                Woke::Line(line) => {
                    client.consumed(&line);
                    for line in line.lines() {
                        match (serde_json::from_str::<Message>(line), &mut direct) {
                            (Ok(Message::Entry { entry, .. }), Some(d)) => said.extend(d.entry(entry, &mut || direct::voiced(&voice()))),
                            (Ok(Message::Entry { entry, .. }), None) => out.extend(lease.entry(entry)),
                            (Ok(Message::NotSaid { delivery, .. }), Some(d)) => said.extend(d.not_said(&delivery)),
                            // A streamed direct lease is told the quick phrase on its phrase, as the window speaks it.
                            (Ok(Message::Quick { turn, text, about, .. }), Some(d)) => said.extend(d.quick(turn, &text, about)),
                            (Ok(Message::Quick { turn, text, .. }), None) => out.extend(lease.quick(turn, text)),
                            _ => {}
                        }
                    }
                }
            }
        }
        // A card the turn stops on, still waiting after all the lines of this look: said once (`waiting`).
        if let Some(d) = direct.as_mut() { said.extend(d.waited()); }
        if fds[2].revents != 0 {
            let generation = watched.borrow().as_ref().map(|w| w.generation);
            let keep = match (generation, watched.borrow().as_ref()) { (Some(g), Some(w)) => link.readable(g, &w.lines), _ => true };
            if !keep { *watched.borrow_mut() = None; }
        }
        link.tick(Instant::now());
        if let Some(d) = direct.as_mut() { said.extend(d.tick(Instant::now())); }
        for event in link.events().collect::<Vec<_>>() {
            if asking {
                match event {
                    Event::KeyReady(_) => {
                        asking = false;
                        direct = Some(if streamed { Direct::streaming(device.clone()) } else { Direct::new(device.clone()) });
                        let dictionary = nova_voice::Dictionary::load(&nova_voice::Dictionary::path());
                        let hints = direct::hints(nova_voice::SttEngine::Soniox.caps().languages, dictionary.context());
                        out.push(Out::Phone(Down::Direct { region: REGION, hints }));
                    }
                    Event::MissingKey(_) | Event::Error(_) => out.extend(refuse(DirectRefusal::Unavailable)),
                    _ => {}
                }
                continue;
            }
            if direct.is_some() { continue; }
            match event {
                Event::Hypothesis { final_text, tail } => out.extend(lease.hearing(format!("{final_text}{tail}"))),
                Event::Utterance(text) => out.extend(lease.heard(text)),
                Event::Error(message) => { tracing::warn!(%message, "phone: the voice session failed"); out.push(Out::End(None)); }
                _ => {}
            }
        }
        for (speech, event) in link.speech_events().collect::<Vec<_>>() {
            if let (Some(request), Some(d)) = (keys.get(&speech).copied(), direct.as_mut()) {
                match event {
                    Event::TemporaryKey { key, expires_at } => { keys.remove(&speech); said.extend(d.issued(request, Some((Key(key.0), expires_at)))); }
                    Event::Failed(why) => {
                        keys.remove(&speech);
                        tracing::info!(%why, "phone: no temporary key");
                        said.extend(d.issued(request, None));
                    }
                    _ => {}
                }
                continue;
            }
            let Some(&u) = speeches.get(&speech) else { continue };
            match event {
                Event::Chunk(c) => out.extend(lease.chunk(u, c)),
                Event::Spans(s) => lease.spans(u, s),
                Event::Spoken => out.extend(lease.spoken(u)),
                Event::Failed(message) => { tracing::warn!(%message, "phone: a speech failed"); out.extend(lease.spoken(u)); }
                _ => {}
            }
        }
        let mut ended = None;
        let mut said: std::collections::VecDeque<direct::Out> = said.into();
        while let (Some(o), Some(d)) = (said.pop_front(), direct.as_mut()) {
            match o {
                direct::Out::Phone(down) => channel.write_frame(&down.encode().map_err(std::io::Error::other)?)?,
                direct::Out::Say { turn, text } => {
                    let mut from = client.clone();
                    from.delivery = Some(d.delivery(&turn));
                    // Queued while the agent works: the phrase starts a turn of its own, which is what proves its reply.
                    let say = Request::Say { id: target.session, text, attachments: vec![], follow: Follow::Queue, aside: None, reaction: None, heard: true };
                    if !hub(owner, admitted, &from, target, say)? { said.extend(d.refused(turn)); }
                }
                direct::Out::Unheard { text, cut, rest } => { hub(owner, admitted, client, target, Request::Unheard { id: target.session, text, cut, rest })?; }
                direct::Out::QuickSaid { turn, text } => { hub(owner, admitted, client, target, Request::QuickSaid { id: target.session, turn, text })?; }
                direct::Out::Read { turn, entry } => {
                    // The agent's words of that entry, as the phone shows them; a journal not read is no words.
                    let words = crate::phone::serve::links::words(&owner.journals, target.session).ok()
                        .and_then(|all| all.into_iter().find(|(seq, _)| *seq == entry).map(|(_, words)| words));
                    said.extend(d.read_words(turn, words.as_deref(), &mut || direct::voiced(&voice())));
                }
                direct::Out::Issue { request, purpose } => {
                    let (usage, max_session) = match purpose {
                        Purpose::Stt => (Usage::TranscribeWebsocket, STT_SESSION),
                        Purpose::Tts { .. } => (Usage::TtsRt, if d.streams() { STREAM_SESSION } else { TTS_SESSION }),
                    };
                    let reference = reference.clone();
                    let id = link.ask(move |id| nova_voice::wire::Request::TemporaryKey { id, usage, expires_in: KEY_OPENS, max_session, reference });
                    keys.insert(id, request);
                }
                direct::Out::End(reason) => { ended = Some(reason); break; }
            }
        }
        for o in out {
            if ended.is_some() { break; }
            match o {
                Out::Phone(down) => channel.write_frame(&down.encode().map_err(std::io::Error::other)?)?,
                Out::Audio { seq, pcm } => link.audio(seq, pcm),
                Out::Gap { seq } => link.discontinuity(seq),
                Out::Speak { utterance, text, more } => {
                    let s = link.say_within(text, spoken.clone(), Priority::Conversation, more, Sink::Client, Some(lease::GIVEN));
                    speeches.insert(s, utterance); ids.insert(utterance, s);
                }
                Out::Append { utterance, text, more } => if let Some(&s) = ids.get(&utterance) { link.append(s, text, more) },
                Out::Hush { utterance } => if let Some(&s) = ids.get(&utterance) { link.hush(s) },
                Out::Took { utterance, through } => if let Some(&s) = ids.get(&utterance) { link.took(s, through) },
                Out::Say { text } => {
                    let say = Request::Say { id: target.session, text, attachments: vec![], follow: Follow::Direct, aside: None, reaction: None, heard: true };
                    hub(owner, admitted, client, target, say)?;
                }
                Out::Unheard { text, cut, rest } => { hub(owner, admitted, client, target, Request::Unheard { id: target.session, text, cut, rest })?; }
                Out::QuickSaid { turn, text } => { hub(owner, admitted, client, target, Request::QuickSaid { id: target.session, turn, text })?; }
                Out::End(reason) => { ended = Some(reason); break; }
            }
        }
        if let Some(reason) = ended {
            if let Some(reason) = reason { let _ = channel.write_frame(&Down::LeaseLost { reason }.encode().map_err(std::io::Error::other)?); }
            break Ok(reason);
        }
    };
    link.cancel();
    for s in link.speeches().to_vec() { link.hush(s); }
    end
}

/// The phone is told the lease is not direct, and the lease ends (no audio instead).
fn refuse(reason: DirectRefusal) -> [Out; 2] { [Out::Phone(Down::DirectRefused { reason }), Out::End(None)] }

/// A Hub request of the lease: whether the Hub took it; a refused release (revoked, cut) ends the lease.
fn hub(owner: &Owner, admitted: &Admitted, client: &Client, target: &Target, req: Request) -> std::io::Result<bool> {
    match ask(owner, admitted, client, target, req) {
        Ok((_, Message::Error { message })) => { tracing::info!(%message, "phone: the talk request was refused"); Ok(false) }
        Ok(_) => Ok(true),
        Err(e) => Err(std::io::Error::other(format!("{e:?}"))),
    }
}

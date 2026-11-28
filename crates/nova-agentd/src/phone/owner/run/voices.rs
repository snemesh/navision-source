// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The computer's voices for the phone (docs/phone/b2-voices.md): the voice its talk speaks with now (Settings → Голос,
//! as a direct lease names it) and the voices of its provider, asked of `nova-voxd` as the Settings page asks them. The
//! phone speaks a direct lease's replies itself and names the voice to the provider, so the person may choose another
//! of these for the phone alone; nothing of the computer changes, and the Hub is asked nothing — the release turn only
//! checks, after the list is here, that the device is still what it was admitted as.
//!
//! `Unsupported`: the computer's voice is not a Soniox one (a direct lease is refused `Voice` then, and there is nothing
//! to choose). `Unavailable`: the provider gave no list now (no key, no network, `nova-voxd` gone); asking again may.
use super::{consume::{failed, turn}, talk::{direct, serve::{voice, voxd}}, End, Owner};
use crate::phone::owner::{admission::Admitted, gate::Release};
use nova_phone::{app::{Intent, ResultBody, Spoken, VoiceGender, VoiceRow, MAX_VOICES, MAX_VOICE_LANGUAGES, MAX_VOICE_NAME, MAX_VOICE_NOTE}, ErrorCode};
use nova_voice::{wire::Event, Link, VoiceInfo, Watch};
use std::{cell::RefCell, os::fd::AsRawFd, rc::Rc, time::{Duration, Instant}};

/// How long the owner waits for the provider's list. Why: `nova-voxd` asks Soniox over the network, which answers in
/// well under a second or, without a network, not at all. What it guards: a person looking at a spinner in the phone's
/// picker, and a connection thread held for it. Why 12 s: the phone's own call gives up after 20 s (`CALL_WAIT` of its
/// core) and would then say «no connection»; the owner's signed «not now» must come first, with room for the release
/// turn and the answer's way back. Passed: the phone is told `Unavailable` and the log says how long was waited.
const LIST_WAIT: Duration = Duration::from_secs(12);

/// `Intent::Voices`, as the module says.
pub(super) fn voices(owner: &Owner, admitted: &Admitted) -> Result<(Release, ResultBody), End> {
    let Intent::Voices = &admitted.intent else { return Err(failed("not Voices")) };
    let chosen = voice();
    let body = match direct::voiced(&chosen) {
        None => ResultBody::Error(ErrorCode::Unsupported),
        Some(spoken) => match listed(chosen) {
            Ok(all) => answer(Spoken { model: spoken.model, voice: spoken.voice, language: language(&spoken.language) }, &all),
            Err(why) => {
                tracing::warn!(%why, "phone: no list of voices");
                ResultBody::Error(ErrorCode::Unavailable)
            }
        },
    };
    let (release, ()) = turn(owner, admitted, |_| ())?;
    Ok((release, body))
}

/// The speech's language as the contract names one; the computer's default when its settings name none.
fn language(chosen: &str) -> String { if chosen.is_empty() { "ru".into() } else { chosen.into() } }

/// The provider's voices of `voice`'s model, asked of a `nova-voxd` of this request's own and waited for.
fn listed(voice: nova_voice::Voice) -> Result<Vec<VoiceInfo>, String> {
    let watched: Rc<RefCell<Option<Watch>>> = Rc::default();
    let w = watched.clone();
    let mut link = Link::new(voxd(), move |watch| { *w.borrow_mut() = Some(watch); true });
    let job = link.voices(voice);
    let until = Instant::now() + LIST_WAIT;
    loop {
        for (id, event) in link.speech_events().collect::<Vec<_>>() {
            match event {
                Event::Voices(all) if id == job => return Ok(all),
                Event::Failed(why) if id == job => return Err(why),
                _ => {}
            }
        }
        let now = Instant::now();
        if now >= until { return Err(format!("nova-voxd gave no list in {} s", LIST_WAIT.as_secs())); }
        let pipe = watched.borrow().as_ref().map(|w| w.lines.as_raw_fd()).unwrap_or(-1);
        let due = link.ack_deadline().map_or(until, |at| at.min(until));
        let timeout = due.saturating_duration_since(now).as_millis().clamp(1, i32::MAX as u128) as i32;
        let mut fds = [libc::pollfd { fd: pipe, events: libc::POLLIN, revents: 0 }];
        // SAFETY: one initialized pollfd on a descriptor this thread holds open for the call (-1 is ignored).
        if unsafe { libc::poll(fds.as_mut_ptr(), 1, timeout) } < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted { continue; }
            return Err(e.to_string());
        }
        if fds[0].revents != 0 {
            let generation = watched.borrow().as_ref().map(|w| w.generation);
            let keep = match (generation, watched.borrow().as_ref()) { (Some(g), Some(w)) => link.readable(g, &w.lines), _ => true };
            if !keep { *watched.borrow_mut() = None; }
        }
        link.tick(Instant::now());
    }
}

/// The answer within the contract's bounds: voices that read with the model in force, each once, in the provider's
/// order; a list longer than an answer holds is cut and says so, the voice in force kept in it.
fn answer(spoken: Spoken, all: &[VoiceInfo]) -> ResultBody {
    let mut rows: Vec<VoiceRow> = Vec::new();
    for v in all.iter().filter(|v| v.reads_with(&spoken.model)) {
        let Some(row) = row(v) else { continue };
        if !rows.iter().any(|r| r.id == row.id) { rows.push(row); }
    }
    let complete = rows.len() <= MAX_VOICES;
    if !complete {
        let kept = rows.iter().position(|r| r.id == spoken.voice).filter(|&at| at >= MAX_VOICES).map(|at| rows.swap_remove(at));
        rows.truncate(MAX_VOICES - usize::from(kept.is_some()));
        rows.extend(kept);
    }
    ResultBody::Voices { spoken, voices: rows, complete }
}

/// One voice as the contract takes it; `None`: nothing to ask the provider for it by.
fn row(v: &VoiceInfo) -> Option<VoiceRow> {
    let id = v.id.trim();
    if id.is_empty() || id.len() > MAX_VOICE_NAME || id.chars().any(char::is_control) { return None; }
    let name = line(v.shown(), MAX_VOICE_NAME);
    let gender = match v.gender.as_str() { "male" => VoiceGender::Male, "female" => VoiceGender::Female, _ => VoiceGender::Unknown };
    let mut languages: Vec<String> = Vec::new();
    for l in &v.languages {
        let code = l.len() <= nova_phone::app::voice_direct::MAX_LANGUAGE && !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if code && !languages.contains(l) && languages.len() < MAX_VOICE_LANGUAGES { languages.push(l.clone()); }
    }
    Some(VoiceRow { id: id.into(), name: if name.is_empty() { id.into() } else { name }, gender, languages, note: line(&v.description, MAX_VOICE_NOTE) })
}

/// `text` on one line, within `limit` bytes, cut at a character.
fn line(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for c in text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if out.len() + c.len_utf8() > limit { break; }
        out.push(c);
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, gender: &str, description: &str) -> VoiceInfo {
        VoiceInfo { id: id.into(), gender: gender.into(), description: description.into(), languages: vec!["ru".into()], ..Default::default() }
    }
    fn spoken(voice: &str) -> Spoken { Spoken { model: "tts-rt-v2".into(), voice: voice.into(), language: "ru".into() } }
    fn ids(body: &ResultBody) -> (Vec<String>, bool) {
        let ResultBody::Voices { voices, complete, .. } = body else { panic!("{body:?}") };
        (voices.iter().map(|v| v.id.clone()).collect(), *complete)
    }

    #[test]
    fn the_providers_voices_go_as_they_are_each_once_within_the_bounds() {
        let other = VoiceInfo { models: vec!["tts-rt-v1".into()], ..info("Old", "male", "") };
        let named = VoiceInfo { name: "Мой голос".into(), ..info("5b1e", "", "two\nlines") };
        let all = [info("Nina", "female", "A warm Russian female voice."), info("Nina", "female", "again"), info(" ", "", ""), other, named,
            VoiceInfo { languages: vec!["ru".into(), "русский".into(), "ru".into(), "uk".into()], ..info("Andrei", "male", &"я".repeat(400)) }];
        let body = answer(spoken("Nina"), &all);
        assert_eq!(ids(&body), (vec!["Nina".to_string(), "5b1e".into(), "Andrei".into()], true), "once each; no blank id; of this model");
        let ResultBody::Voices { voices, spoken: s, .. } = &body else { panic!() };
        assert_eq!((s.voice.as_str(), voices[0].gender, voices[1].gender, voices[2].gender),
            ("Nina", VoiceGender::Female, VoiceGender::Unknown, VoiceGender::Male));
        assert_eq!((voices[0].name.as_str(), voices[1].name.as_str(), voices[1].note.as_str()), ("Nina", "Мой голос", "two lines"));
        assert_eq!(voices[2].languages, ["ru", "uk"], "codes only, each once");
        assert!(voices[2].note.len() <= MAX_VOICE_NOTE && voices[2].note.chars().all(|c| c == 'я'), "cut at a character");
    }

    #[test]
    fn a_list_longer_than_an_answer_is_cut_says_so_and_keeps_the_voice_in_force() {
        let all: Vec<_> = (0..MAX_VOICES + 20).map(|n| info(&format!("v{n}"), "", "")).collect();
        let last = format!("v{}", MAX_VOICES + 19);
        let (got, complete) = ids(&answer(spoken(&last), &all));
        assert_eq!((got.len(), complete, got.last() == Some(&last), got[0].as_str()), (MAX_VOICES, false, true, "v0"));
        let (got, complete) = ids(&answer(spoken("v3"), &all));
        assert_eq!((got.len(), complete, got[3].as_str()), (MAX_VOICES, false, "v3"), "already in the part kept: in its place");
        let (got, complete) = ids(&answer(spoken("gone"), &all[..MAX_VOICES]));
        assert_eq!((got.len(), complete), (MAX_VOICES, true), "exactly what an answer holds is whole");
    }

    #[test]
    fn a_language_named_by_nothing_is_the_computers_default() {
        assert_eq!((language(""), language("uk")), ("ru".to_string(), "uk".to_string()));
    }
}

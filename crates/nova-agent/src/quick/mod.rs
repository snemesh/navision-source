// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The quick voice («Быстрый голос»): in a voice talk, while the dispatcher
//! (or a chat's voice) thinks over what was just said or what its tasks
//! just told, a small fast model says one short live phrase at once —
//! «так, от задачи что-то пришло, сейчас гляну…» — and the big model's
//! answer goes on from it a moment later. Words are the model's, from the
//! talk; nothing is written in advance.
//!
//! What speaks is behind [`QuickVoice`]: a CLI's adapter makes one
//! ([`crate::providers::CliAdapter::quick_voice`]) — Claude Code a process
//! kept warm for the talk, Codex a short run per phrase. What it is asked
//! ([`prompt()`]) and what of its answer may be said ([`tidy()`]) are pure.

mod prompt;
mod tidy;

pub use prompt::{context, prompt, Context, Event, SYSTEM};
pub use tidy::tidy;

use crate::Endpoint;
use std::{path::PathBuf, time::Duration};

/// A quick voice for one talk: asked a phrase at a time, on a thread of its
/// own (it blocks); dropped when the talk ends, and what it runs with it.
pub trait QuickVoice: Send {
    /// The model's answer to `prompt` (a phrase, or [`crate::wire::SILENT`]);
    /// `Err`: it could not say, and why, for the log.
    fn phrase(&mut self, prompt: &str) -> Result<String, String>;
}

/// What a quick voice runs on.
#[derive(Debug, Clone, Default)]
pub struct Spec {
    pub program: PathBuf,
    /// The model; `None`: the CLI's quick one.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The user's own model server (an LLM profile), if it runs there.
    pub endpoint: Option<Endpoint>,
    /// The subscription's settings folder (its variable and path); none:
    /// the CLI's own login.
    pub login: Option<(String, String)>,
    /// Its standing instructions; `None`: the quick voice's ([`SYSTEM`]).
    /// The judge of whom a phrase was said to runs the same way with its
    /// own ([`crate::whom::SYSTEM`]).
    pub system: Option<&'static str>,
    /// How long an answer may take; `None`: [`PHRASE_WAIT`].
    pub wait: Option<Duration>,
    /// Each answer from a conversation of its own: what was asked before
    /// does not lean on it. A warm CLI starts the next process as soon as
    /// it answered, so the next answer comes as fast (the judge of whom a
    /// phrase was said to: after five «aside» in a row, a request to stop
    /// listening was taken for one too, 2026-11-16).
    pub fresh: bool,
}

impl Spec {
    /// The standing instructions it runs with.
    pub fn system(&self) -> &'static str {
        self.system.unwrap_or(SYSTEM)
    }

    /// How long an answer may take.
    pub fn wait(&self) -> Duration {
        self.wait.unwrap_or(PHRASE_WAIT)
    }
}

/// The rule every agent that talks by voice is given (the dispatchers, a
/// chat's voice): what the quick voice said comes into its turn as
/// [`note`] where its CLI can take that (Codex), else ahead of its next
/// message ([`said_before`]); its answer goes on from it. What the person
/// did not hear of an answer comes ahead of the next message too
/// ([`unheard`]).
pub const RULE: &str = "In a voice talk a quick voice may speak first for you: one short live phrase while you think; \
NovaOS tells you what it said, in your turn or ahead of the next message («[NovaOS: … the quick voice said aloud …]»). Go on from it as its next sentence — no \
greeting, no «Да,», never repeating it; it does not know what is true now, so set it right plainly if it got something \
wrong. If you were told nothing, begin with what matters. When NovaOS tells you the user did not hear an answer of yours \
(«[NovaOS: the user did not hear …]»), tell again what still matters to them in one short sentence of your own that \
says first what it is about — its gist; never replay the old words, and never say «как я уже сказала». When it tells you the user \
was away («[NovaOS: … were … ago]»), give the little context they need — the work by its name, what is new, what waits \
for them — never a retelling of the whole talk.";

/// What the agent is told in its running turn once the quick voice said
/// `phrase` ([`crate::Protocol::note`]).
pub fn note(phrase: &str) -> String {
    format!("[NovaOS: the quick voice said aloud: «{phrase}». Your answer is spoken a moment after it: go on from there.]")
}

/// What the agent is told ahead of its next message when its CLI could not
/// be told [`note`] in the turn (Claude Code): the phrase said for it then,
/// so the talk it remembers is the talk the person heard.
pub fn said_before(phrase: &str) -> String {
    format!("[NovaOS: in your last turn the quick voice said aloud for you, before your answer: «{phrase}».]")
}

/// How [`unheard`] asks for what is told again, right beside the quoted words: given only
/// [`RULE`] far above, a fast model read the quote out again (the eval of #1710 on 2026-11-16).
const RETELL: &str = "If it still matters to them, tell its gist in one short sentence of your own, not these words.";

/// What the agent is told when the person did not hear `text` of an answer
/// of its; `cut`: they heard its start and cut it off (or said «стоп»),
/// else none of it was said aloud — it came while they talked or the
/// microphone was paused. Told in its running turn or ahead of its next
/// message, perhaps a turn later: the answer is quoted, not «the last».
pub fn unheard(text: &str, cut: bool) -> String {
    match cut {
        true => format!("[NovaOS: the user cut this answer of yours off and did not hear its rest, about: «{text}». {RETELL}]"),
        false => format!(
            "[NovaOS: the user did not hear this answer of yours — it was not said aloud (they were talking, or the \
             microphone was paused): «{text}». {RETELL}]"
        ),
    }
}

/// What the agent is told ahead of the person's words in a voice talk when
/// their words before these were `minutes` ago, at `clock` (their local
/// time): they may have been away, and need the context back
/// ([`RULE`]). The real gap is told; how much to say is the agent's.
pub fn away(minutes: u64, clock: &str) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    let gap = match (h, m) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    };
    format!(
        "[NovaOS: the user's words to you before these were {gap} ago, at {clock}: they may not remember the talk and \
         the work since then.]"
    )
}

/// The notes ahead of the person's words in a voice talk, in the order the agent hears them: how long they
/// were [`away`] first, then what they missed ([`unheard`], [`said_before`]), closest to their words.
/// One place for the order: the service and the dispatcher's eval build the same message.
pub fn missed(away: Option<String>, untold: Vec<String>) -> Vec<String> {
    away.into_iter().chain(untold).collect()
}

/// What a Dispatcher is told right ahead of words the microphone heard (a window's voice talk or a phone's): its
/// answer is listened to once and cannot be read again, so it is a short gist and the details wait to be asked for
/// (asked 21.11.2026: «его ж не переслушаешь»). Beside the words and not only in the instructions: a fast model keeps
/// a rule from far above poorly (the audit of 14.11). It grants nothing and settles nothing of whom they were said to.
pub const SPOKEN: &str = "[NovaOS: heard by the microphone. Your answer is spoken, not read, and the user cannot hear it \
again. Find out what you need with your tools as always; then, unless the user asks for details, tell the gist of what is \
happening or what happened in at most three short sentences, the most important first, and leave the rest until they ask. \
Do not read out lists, code or names from code, paths, ids, line numbers or an error's text unless the user asks for exactly that.]";

/// The notes ahead of words heard aloud: `notes`, then [`SPOKEN`], closest to the words. One place for the order:
/// the service and the dispatcher's eval build the same message.
pub fn spoken(mut notes: Vec<String>) -> Vec<String> {
    notes.push(SPOKEN.to_string());
    notes
}

/// `text` with the service's `notes` ahead of it, as the agent hears it.
pub fn ahead(notes: &[String], text: &str) -> String {
    match notes.is_empty() {
        true => text.to_string(),
        false => format!("{}\n\n{text}", notes.join("\n")),
    }
}

/// How long one phrase may take before it is given up (and a warm process
/// killed, to start anew for the next).
///
/// - Why: a phrase is only of use before the dispatcher's own first words —
///   8.4 s after the user's phrase on average, 18 s at the 90th percentile
///   (its journal, 11–13.11.2026); one that comes later the window drops.
///   Haiku said a phrase in 1.1–2.3 s, Codex's luna in 2.6–3.8 s
///   (measured 13.11.2026).
/// - What it cuts: this phrase only; the talk goes on in silence until the
///   dispatcher answers, as without a quick voice.
/// - Under load: five times the slowest measured, enough for a cold start
///   of a Node CLI on a busy machine.
/// - Who sees it: nobody hears an error; the service's log says it.
pub const PHRASE_WAIT: Duration = Duration::from_secs(20);

/// A warm process answers this many phrases, then starts anew: its own
/// conversation grows with each (~1–1.5 thousand tokens) and is read again
/// every time, so a long talk would cost more and answer slower.
pub const PHRASES_PER_PROCESS: usize = 24;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_for_the_agent_and_what_was_not_heard_go_ahead_of_its_message() {
        assert_eq!(ahead(&[], "что нового?"), "что нового?");
        let notes = [said_before("Сейчас посмотрю."), unheard("Задачу запустила.", false)];
        let told = ahead(&notes, "что нового?");
        assert!(told.starts_with("[NovaOS: in your last turn the quick voice said aloud for you"), "{told}");
        assert!(told.contains("did not hear this answer of yours") && told.contains("«Задачу запустила.»"), "{told}");
        assert!(told.ends_with("\n\nчто нового?"), "{told}");
        assert!(unheard("остаток", true).contains("cut this answer of yours off"));
        assert!(RULE.contains("did not hear") && RULE.contains("ahead of the next message"));
        assert!(RULE.contains("what it is about") && RULE.contains("never replay"), "unheard news comes back as news, not as the old words");
        assert_eq!(away(135, "14:10"), "[NovaOS: the user's words to you before these were 2 h 15 min ago, at 14:10: they may not remember the talk and the work since then.]");
        assert!(away(40, "9:05").contains("were 40 min ago") && away(120, "9:05").contains("were 2 h ago"));
        assert!(RULE.contains("were … ago"), "the rule names the note it explains");
    }

    #[test]
    fn words_heard_aloud_hear_the_brief_note_last_closest_to_them() {
        let told = ahead(&spoken(vec![unheard("Задачу запустила.", false)]), "что нового?");
        assert!(told.starts_with("[NovaOS: the user did not hear"), "{told}");
        assert!(told.ends_with(&format!("{SPOKEN}\n\nчто нового?")), "{told}");
        assert!(SPOKEN.contains("at most three short sentences") && SPOKEN.contains("unless the user asks for details"));
    }
}

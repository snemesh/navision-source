// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whom a phrase heard in a voice talk was said to (#1771): one short
//! question to a small model, asked before the phrase goes to the agent.
//! The person may talk to someone in the room or on a call near the
//! microphone; a phrase confidently said to someone else
//! ([`Whom::Someone`]) never reaches the agent, and is kept in the chat
//! marked as such ([`crate::wire::Item::Aside`]). Anything else — a
//! request, a question, a request to stop listening, a doubt, no answer —
//! goes to the agent as before ([`Whom::Agent`]): the pause of the
//! microphone stays the agent's own call (`pause_microphone`), and a
//! bare «стоп» the window's.
//!
//! Why apart from the agent's turn: inside the dispatcher's long
//! instructions the same model answered words to a colleague in 1–2 of 6
//! tries, and every rule moved to make it keep silent made it silent on a
//! request to stop listening too (the evals of #1769 and #1771, Haiku,
//! 2026-11-16). Asked this one question alone, with the few words the
//! person last heard, it told them apart in every clear case tried; a
//! story of what they did with the microphone it still took for a pause
//! request at times — which is why only «someone else» is acted on.
//!
//! It is told what the assistant is called: without that, «Диспетчер, пожалуйста, поговори со мной» was «aside»
//! (a call by name, 26.11.2026, #2535), and so was «Ау» said into the silence of a voice that could not answer.
//!
//! What it is told: the phrase and what the person last heard from NovaOS
//! (a reply to the assistant's question is to the assistant). Not the
//! agent's instructions, its character or the tasks' news. Pure: the
//! service asks the model ([`crate::quick::QuickVoice`]) and acts.

use std::time::Duration;

/// The judge's standing instructions.
pub const SYSTEM: &str = "You hear one phrase the microphone of a voice conversation picked up: a person talks with \
their AI assistant at the computer, and others may be in the room with them or on a phone call. Decide whom the phrase \
was said to and answer with one word only:\n\
pause — the person asks the assistant to stop listening for a while, in any words (also when they say they are about to \
mute it).\n\
aside — the phrase is plainly said to someone else: it calls another person by their name or as a relative, or it is the \
person's side of a phone call.\n\
assistant — anything else: a request, question or remark for the assistant, also one about other people. A phrase that \
answers or goes on from what the assistant last said is for the assistant.\n\
The person calls the assistant by what it is, not by a person's name: «Диспетчер», «секретарь», «Помощник», «ассистент», \
dispatcher, assistant. A phrase that calls it so, or calls out to whoever listens with no name («ау», «алло», «ты тут?», \
«меня слышно?»), is for the assistant.\n\
Judge each phrase on its own. When you are not sure, answer assistant.";

/// How long the phrase waits for the verdict before it goes to the agent
/// all the same.
///
/// - Why: a verdict is only of use before the agent would have answered;
///   held longer, the person waits on a word to someone else being judged.
///   Claude Code's warm Haiku answered in about a second, a cold start
///   took 2.2–2.8 s, Codex's fast model 2.6–3.8 s (measured 13.11 and
///   16.11.2026).
/// - What it cuts: this verdict only; the phrase goes to the agent as it
///   did before the judge, and the process is started anew for the next.
/// - Under load: twice the slowest measured.
/// - Who sees it: nobody; the service's log says it.
pub const WAIT: Duration = Duration::from_secs(8);

/// What the phrase was, as far as it is acted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whom {
    /// Said to someone else, the model sure of it: kept from the agent.
    Someone,
    /// Anything else: to the agent, as before.
    Agent,
}

/// The message asking about `phrase`; `heard`: what the person last heard
/// from NovaOS before it («Диспетчер: …», [`crate::quick::Context::lines`]).
pub fn ask(phrase: &str, heard: &[String]) -> String {
    let before = match heard.is_empty() {
        true => String::new(),
        false => format!("The assistant last said aloud:\n{}\n\n", heard.join("\n")),
    };
    format!("{before}The phrase the microphone heard now: «{}»", phrase.trim())
}

/// The model's `answer`: only a plain «aside» keeps the phrase from the
/// agent; any other word, a sentence or nothing lets it through.
pub fn verdict(answer: &str) -> Whom {
    let word = answer.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    match word.as_str() {
        "aside" => Whom::Someone,
        _ => Whom::Agent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_aside_keeps_the_phrase_from_the_agent() {
        for a in ["aside", " Aside.\n", "**aside**"] {
            assert_eq!(verdict(a), Whom::Someone, "{a}");
        }
        for a in ["pause", "assistant", "", "aside or assistant", "I think aside", "[молчу]", "unsure"] {
            assert_eq!(verdict(a), Whom::Agent, "{a}");
        }
    }

    #[test]
    fn the_question_has_the_phrase_and_what_was_heard_before_it() {
        assert_eq!(ask(" Саш, я занят. ", &[]), "The phrase the microphone heard now: «Саш, я занят.»");
        let asked = ask("да, давай вечером", &["Диспетчер: Обсудим вечером?".into()]);
        assert!(asked.starts_with("The assistant last said aloud:\nДиспетчер: Обсудим вечером?\n\n"), "{asked}");
        assert!(asked.ends_with("The phrase the microphone heard now: «да, давай вечером»"));
    }

    /// 26.11 (#2535): «Диспетчер, пожалуйста, поговори со мной» and «Ау» were kept from the agent as said to someone
    /// else — the judge took the assistant's own name for a person's.
    #[test]
    fn the_judge_knows_what_the_assistant_is_called() {
        for name in ["«Диспетчер»", "«секретарь»", "«Помощник»", "«ау»"] {
            assert!(SYSTEM.contains(name), "{name}");
        }
    }

    #[test]
    fn the_judge_is_told_no_rule_of_the_agent_and_doubts_go_through() {
        assert!(SYSTEM.contains("When you are not sure, answer assistant"));
        assert!(SYSTEM.contains("pause") && SYSTEM.contains("aside") && SYSTEM.contains("assistant"));
        assert!(!SYSTEM.contains("[молчу]") && !SYSTEM.contains("pause_microphone"));
    }
}

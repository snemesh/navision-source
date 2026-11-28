// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a conversation that goes on is told of its instructions when they changed since it heard them (#1800).
//!
//! A CLI that keeps the instructions its thread began with ([`crate::providers::CliAdapter::renews_instructions`]
//! is false: Codex's `developerInstructions` count on `thread/start` alone, an ACP session's open its first message)
//! never hears NovaOS's instructions of a later launch: the Dispatcher's rules and «Дополнения», the built-in text of a
//! newer build, «Настройка души», the autopilot. The service keeps what each thread was last told ([`Held`], given as
//! [`crate::Config::held`]); the adapter of a launch that resumes the thread compares it with its final instructions
//! ([`of`]) and tells the thread the difference once — Codex as a `developer` message of the thread, so the rules keep
//! their standing and never become words of the user's; it says [`crate::Event::Instructed`] once the thread has them.
//! Nothing changed: nothing is told, the conversation does not grow.
use serde::{Deserialize, Serialize};

/// The instructions thread `thread` was last told, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub thread: String,
    pub text: String,
}

/// What this launch tells the thread it resumes ([`crate::Config::resume`]) of `config`'s instructions, by what the
/// service keeps of it ([`crate::Config::held`]): for an adapter whose CLI keeps its thread's first instructions, once it
/// has them final. `None`: a new thread (it hears them whole as it begins), no instructions, or nothing changed.
pub fn of(config: &crate::Config) -> Option<String> {
    let thread = config.resume.as_deref()?;
    let now = config.instructions.as_deref().filter(|t| !t.trim().is_empty())?;
    update(config.held.as_ref(), thread, now)
}

/// What the thread `thread` holds once it has `config`'s instructions ([`crate::Event::Instructed`]).
pub fn held(config_instructions: Option<&str>, thread: &str) -> Option<Held> {
    config_instructions.filter(|t| !t.trim().is_empty()).map(|text| Held { thread: thread.into(), text: text.into() })
}

/// When the paragraphs that changed are more than this share of the instructions now, they are told whole instead:
/// a list of changes as long as the text is harder to follow than the text.
const WHOLE_ABOVE: f32 = 0.5;

/// What thread `thread`, resumed, is told of its instructions `now`: `None` when `held` is what it has already.
/// A thread NovaOS kept no record of (begun before this build, another thread's record) hears them whole.
pub fn update(held: Option<&Held>, thread: &str, now: &str) -> Option<String> {
    let held = held.filter(|h| h.thread == thread);
    if held.is_some_and(|h| h.text == now) {
        return None;
    }
    let Some(held) = held else { return Some(whole(now)) };
    let (gone, added) = changes(&held.text, now);
    if gone.is_empty() && added.is_empty() {
        // Only the order of paragraphs moved: nothing new to obey.
        return None;
    }
    let changed: usize = gone.iter().chain(&added).map(|p| p.len()).sum();
    if changed as f32 > now.len() as f32 * WHOLE_ABOVE {
        return Some(whole(now));
    }
    let mut text = String::from(
        "[NovaOS: your developer instructions changed since this conversation heard them. From now on the paragraphs under \
         «No longer in force» do not apply — whatever they allowed is not allowed any more — and those under «Now in force» \
         are part of your instructions. Everything else stays as it was. This is NovaOS's, not the user's.]",
    );
    for (title, paragraphs) in [("No longer in force", &gone), ("Now in force", &added)] {
        if paragraphs.is_empty() {
            continue;
        }
        text.push_str(&format!("\n\n{title}:"));
        for p in paragraphs {
            text.push_str("\n\n");
            text.push_str(p);
        }
    }
    Some(text)
}

/// The instructions now, in place of every earlier version the conversation heard.
fn whole(now: &str) -> String {
    format!(
        "[NovaOS: your developer instructions as they are now. They replace in full every earlier version of them in this \
         conversation: what an earlier version said and this one does not — a permission, the autopilot, a manner — no longer \
         applies. This is NovaOS's, not the user's.]\n\n{now}"
    )
}

/// The paragraphs of `before` that `now` has no more, and those of `now` that `before` had not, each in its order;
/// a paragraph said twice counts twice.
fn changes<'a>(before: &'a str, now: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let mut now = paragraphs(now);
    // Each paragraph of `before` found in `now` leaves it: what is left of `now` is new.
    let gone = paragraphs(before).into_iter().filter(|p| take(&mut now, p).is_none()).collect();
    (gone, now)
}

/// Remove the first `p` of `list`.
fn take<'a>(list: &mut Vec<&'a str>, p: &str) -> Option<&'a str> {
    let at = list.iter().position(|q| *q == p)?;
    Some(list.remove(at))
}

/// The text's paragraphs: what blank lines part, trimmed, empty ones left out.
fn paragraphs(text: &str) -> Vec<&str> {
    text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(text: &str) -> Held {
        Held { thread: "t1".into(), text: text.into() }
    }

    #[test]
    fn the_same_instructions_tell_nothing() {
        assert_eq!(update(Some(&held("A\n\nB")), "t1", "A\n\nB"), None);
        assert_eq!(update(Some(&held("A\n\nB")), "t1", "B\n\nA"), None, "only the order moved");
    }

    #[test]
    fn a_thread_kept_no_record_of_hears_them_whole() {
        let told = update(None, "t1", "Rule one.\n\nRule two.").unwrap();
        assert!(told.contains("replace in full") && told.ends_with("Rule one.\n\nRule two."), "{told}");
        let other = update(Some(&held("Rule one.\n\nRule two.")), "t2", "Rule one.\n\nRule two.").unwrap();
        assert!(other.contains("replace in full"), "another thread's record says nothing of this one: {other}");
    }

    #[test]
    fn a_small_change_is_told_as_what_goes_and_what_comes() {
        let rules = "You are the Dispatcher of the project: you lead its tasks to their end and tell the user what they need.\n\n\
            Be brief: a sentence or two, a table for lists.\n\nTell errors and refusals first, plainly.";
        let before = format!("{rules}\n\nAUTOPILOT IS ON: answer the task cards yourself.");
        let now = format!("{rules}\n\nArchive only by the card.");
        let (before, now) = (before.as_str(), now.as_str());
        let told = update(Some(&held(before)), "t1", now).unwrap();
        let (gone, new) = told.split_once("Now in force:").unwrap();
        assert!(gone.contains("No longer in force:\n\nAUTOPILOT IS ON") && gone.contains("is not allowed any more"), "{told}");
        assert!(new.trim() == "Archive only by the card.", "{told}");
        assert!(!told.contains("Be brief") && !told.contains("You are the Dispatcher of"), "what stays is not told again: {told}");
    }

    #[test]
    fn a_big_change_is_told_whole() {
        let told = update(Some(&held("Old one.\n\nOld two.")), "t1", "New one.\n\nNew two.").unwrap();
        assert!(told.contains("replace in full") && told.ends_with("New one.\n\nNew two."), "{told}");
    }

    #[test]
    fn a_paragraph_said_twice_counts_twice() {
        let (gone, added) = changes("A\n\nA\n\nB", "A\n\nB\n\nC");
        assert_eq!((gone, added), (vec!["A"], vec!["C"]));
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rest of a turn nobody hears (#1402). In a voice talk the person's
//! new words silence the answer under way, and what the turn still writes
//! is not said aloud either. The window tells the service so at once
//! ([`Request::Unheard`]'s `rest`) and names that text only when it sees
//! the turn's end — after the service, which at that very end sends the
//! words that waited (a CLI that queues them: Claude Code). The agent then
//! answered the new words not knowing its last answer went unheard. So the
//! service takes the rest itself, from its own journal, as the turn ends
//! and before anything goes; the window's later word for the same text is
//! known for a repeat ([`same`]) and not journaled twice.
//!
//! [`Request::Unheard`]: nova_agent::wire::Request::Unheard

use super::{Hub, UNHEARD_CHARS};
use nova_agent::{
    wire::{is_silent, Entry, Item},
    Event,
};

/// A note says an answer again when this share of the shorter one's
/// meaningful words are in the other (the window names the text as spoken,
/// without markup; the journal has it as written).
const SAME: f32 = 0.6;

impl Hub {
    /// Session `id`'s turn is over: what it wrote after the person's new
    /// words silenced it is journaled as unheard, ahead of what goes next.
    pub(crate) fn unheard_rest(&mut self, id: u64) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let before = slot.talk.unheard_before.take();
        let after = slot.talk.deaf.take().and_then(|from| rest(slot.journal.entries(), from));
        let Some(text) = join(before, after) else { return };
        // A rest: the turn's start may have been heard, and the question with it; only a rest that asks owes.
        let asked = super::super::asks::put(&text);
        tracing::info!(id, chars = text.chars().count(), "quick: the turn's rest was not heard; the agent is told with its next message");
        let text = nova_agent::cut(&text, UNHEARD_CHARS);
        slot.talk.rest = Some(text.clone());
        slot.record(Item::Unheard { text, cut: false, noted: false });
        self.unheard_turn(id);
        if asked {
            self.owe_unheard(id);
        }
    }
}

impl super::Talk {
    /// The talk came back on while the turn's rest was not heard: what was written meanwhile stays unheard, what
    /// comes from now the window hears (#1717: everything after the mark was told the agent as unheard).
    pub(super) fn heard_again(&mut self, entries: &[Entry]) {
        let Some(from) = self.deaf.take() else { return };
        self.unheard_before = join(self.unheard_before.take(), rest(entries, from));
    }
}

/// Two parts of a rest not heard, either may be none.
fn join(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    }
}

/// Where the journal stands at its last entry `e`: its seq, and how much of
/// it is written if it is the answer's text — the journal keeps one message
/// as one entry that grows, so what the message goes on to say after this
/// place is that entry's tail, not an entry after it (the live check of
/// 14.11: an answer of one message left no rest at all).
pub(super) fn place(e: &Entry) -> (u64, usize) {
    let written = match &e.item {
        Item::Agent { event: Event::Text { delta, .. } } => delta.len(),
        _ => 0,
    };
    (e.seq, written)
}

/// What the agent wrote after the place `from` ([`place`]) and before the
/// next message to it (a message steered into the turn is heard by the
/// window, which listens again from there); `None`: nothing worth telling.
fn rest(entries: &[Entry], from: (u64, usize)) -> Option<String> {
    let (seq, written) = from;
    let text: String = entries
        .iter()
        // The entry of the place only for its tail: a message there is the one being answered.
        .filter(|e| e.seq > seq || (e.seq == seq && written > 0))
        .take_while(|e| !matches!(e.item, Item::User { .. }))
        .filter_map(|e| match &e.item {
            // The entry the place is in: what it grew by since.
            Item::Agent { event: Event::Text { delta, .. } } if e.seq == seq => delta.get(written..),
            Item::Agent { event: Event::Text { delta, .. } } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    let text = text.trim();
    (!text.is_empty() && !is_silent(text)).then(|| text.to_string())
}

/// The meaningful words of `t`: four letters and more, in lower case.
fn words(t: &str) -> Vec<String> {
    t.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 4).map(str::to_lowercase).collect()
}

/// Whether `text`, the window's word for what was not heard, is the note
/// `own` the service journaled itself.
pub(super) fn same(own: &str, text: &str) -> bool {
    let (old, new) = (words(own), words(text));
    let (short, long) = if new.len() <= old.len() { (&new, &old) } else { (&old, &new) };
    !short.is_empty() && short.iter().filter(|w| long.contains(w)).count() as f32 / short.len() as f32 >= SAME
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(seq: u64, item: Item) -> Entry {
        Entry { seq, at: 0, item }
    }

    fn text(seq: u64, delta: &str) -> Entry {
        entry(seq, Item::Agent { event: Event::Text { id: "m".into(), delta: delta.into() } })
    }

    #[test]
    fn the_rest_is_what_was_written_after_the_words_and_before_a_message_heard() {
        let mut entries = vec![entry(1, Item::user("что нового?")), text(2, "Сначала о сборке. "), text(3, "Потом о **тестах**."), text(4, " И всё.")];
        assert_eq!(rest(&entries, place(&entries[1])).as_deref(), Some("Потом о **тестах**. И всё."));
        assert_eq!(rest(&entries, (2, "Сначала ".len())).as_deref(), Some("о сборке. Потом о **тестах**. И всё."), "the entry itself grew");
        assert_eq!(rest(&entries, place(&entries[3])), None, "nothing after");
        entries.insert(3, entry(4, Item::user("подожди")));
        entries[4].seq = 5;
        assert_eq!(rest(&entries, place(&entries[1])).as_deref(), Some("Потом о **тестах**."), "from a steered message on the window listens again");
        assert_eq!(rest(&[text(2, "[молчу]")], (1, 0)), None);
    }

    #[test]
    fn the_windows_word_for_the_same_text_is_a_repeat() {
        let own = "Потом о **тестах**: все прошли. И всё готово к установке.";
        assert!(same(own, "Потом о тестах: все прошли. И всё готово к установке."));
        assert!(!same(own, "Задача про звук спрашивает, какой выход выбрать."));
        assert!(!same("", "Потом о тестах."));
    }
}

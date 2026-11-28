// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Finding a conversation by what was said in it ([`Request::Find`]): the
//! sidebar's search finds a chat by its words, not only by its title and
//! folder (2026-11-01: a chat about a Rust program, titled with its first
//! spoken phrase, could not be found by «rust»). The journals are read on a
//! thread of its own, never the actor's; a line is parsed only when it has
//! the text at all, and only the user's messages and the agent's answers
//! count (not tool output, not the journal's own keys). Closed sessions
//! are looked in too: the archive is searched as the list is.
//!
//! [`Request::Find`]: nova_agent::wire::Request::Find

use super::Hub;
use nova_agent::{
    wire::{Entry, Item, Message, FIND_MIN},
    Event,
};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
};

impl Hub {
    /// Request::Find: the answer goes to `reply` once the journals are read.
    pub(super) fn find(&self, text: String, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let wanted = text.trim().to_lowercase();
        if wanted.chars().count() < FIND_MIN {
            return Ok(Some(Message::Found { text, ids: Vec::new() }));
        }
        let journals: Vec<(u64, PathBuf)> = self.sessions.keys().map(|&id| (id, self.store.journal_path(id))).collect();
        let closed = self.store.closed_journals();
        std::thread::Builder::new()
            .name("nova-agentd-find".into())
            .spawn(move || {
                let all = journals.into_iter().chain(closed());
                let ids = all.filter(|(_, path)| said(path, &wanted)).map(|(id, _)| id).collect();
                let _ = reply.send(Message::Found { text, ids });
            })
            .map_err(|err| crate::words::chat::search_failed(&err))?;
        Ok(None)
    }
}

/// Whether the journal at `path` has `wanted` (lower case) in what the
/// user or the agent said.
fn said(path: &Path, wanted: &str) -> bool {
    let Ok(file) = File::open(path) else { return false };
    // The words as a line of the journal spells them: in JSON a quote and a backslash are escaped.
    let spelled = serde_json::to_string(wanted).unwrap_or_default();
    let spelled = spelled.trim_matches('"').to_string();
    nova_child::read::lines(BufReader::new(file), nova_agent::wire::MAX_LINE).any(|line| {
        let nova_child::read::Line::Text(line) = line else { return false };
        if !line.to_lowercase().contains(&spelled) {
            return false;
        }
        match serde_json::from_str::<Entry>(&line).map(|e| e.item) {
            Ok(Item::User { text, .. }) => text.to_lowercase().contains(wanted),
            Ok(Item::Agent { event: Event::Text { delta, .. } }) => delta.to_lowercase().contains(wanted),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request},
        Event,
    };

    fn found(w: &mut World, text: &str) -> Vec<u64> {
        match w.ask(Request::Find { text: text.into() }) {
            Message::Found { mut ids, .. } => {
                ids.sort();
                ids
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_chat_is_found_by_what_was_said_in_it() {
        let mut w = World::new(scratch());
        let rust = w.create();
        let other = w.create();
        w.ask(Request::say(rust, "А можешь написать короткую программу на Расте?"));
        w.agent(Event::Text { id: "t".into(), delta: "Готово: калькулятор на Rust, тесты проходят.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.ask(Request::say(other, r#"Сколько места на диске? Переименуй "Parser" в C:\\Lexer"#));
        w.hub.sessions.values_mut().for_each(|s| s.flush());
        w.hub.store.sync();
        assert_eq!(found(&mut w, r#""parser""#), [other], "words with a quote, which the journal escapes");
        assert_eq!(found(&mut w, r#"c:\\lexer"#), [other], "and with a backslash");
        assert_eq!(found(&mut w, "RUST"), [rust], "the agent's answer, any case");
        assert_eq!(found(&mut w, "расте"), [rust], "the user's words");
        assert_eq!(found(&mut w, "диске"), [other]);
        assert_eq!(found(&mut w, "item"), Vec::<u64>::new(), "not the journal's own words");
        assert_eq!(found(&mut w, "на"), Vec::<u64>::new(), "too short to look for");
        assert_eq!(w.ask(Request::Close { id: rust }), Message::Ok);
        w.hub.store.sync();
        assert_eq!(found(&mut w, "калькулятор"), [rust], "a closed chat is found in the archive");
    }
}

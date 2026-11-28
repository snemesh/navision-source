// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl agent waiting`: what waits for the person now, as the
//! service lists it ([`nova_agent::decisions`]) — a line per session that
//! waits on a permission, a question card or a question in words.

use nova_agent::{
    decisions::{Decision, Source},
    wire::{Message, Request},
};

/// Ask the service and print the list.
pub fn run() -> Result<(), String> {
    let (mut client, _) = super::connect()?;
    let Message::Decisions { decisions } = super::request(&mut client, Request::Decisions)? else { return Err("unexpected reply".into()) };
    if decisions.is_empty() {
        println!("nothing waits for you");
    }
    for d in &decisions {
        println!("{}", line(d));
    }
    Ok(())
}

/// «377  words     имена подписок: Влить его?».
fn line(d: &Decision) -> String {
    let source = match d.source {
        Source::Permission => "allow?",
        Source::Question => "card",
        Source::Words | Source::Unknown => "words",
    };
    let later = if d.deferred.is_some() { " (put off)" } else { "" };
    let text = d.text.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{:>4}  {source:<7}{later} {}: {text}", d.id, if d.title.is_empty() { "—" } else { &d.title })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_is_one_line_with_where_it_comes_from() {
        let d = Decision {
            id: 377,
            title: "имена подписок".into(),
            source: Source::Words,
            text: "Нужен PR.\nВлить его?".into(),
            approval: None,
            since: 0,
            parent: None,
            yours: true,
            deferred: None,
            told: 0,
            unheard: false,
            dispatcher: false,
        };
        assert_eq!(line(&d), " 377  words   имена подписок: Нужен PR. Влить его?");
        assert!(line(&Decision { deferred: Some(1), source: Source::Permission, ..d }).starts_with(" 377  allow?  (put off) "));
    }
}

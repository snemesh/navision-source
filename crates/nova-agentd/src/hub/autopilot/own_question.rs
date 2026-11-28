// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Read an autopilot turn's closing question, including the first, spoken request.
//! A continuation prompt is a request for work, never permission to perform an action.
//! A missing requirement or personal decision remains visible while other tasks run.

use super::super::{
    asks::read::{self, Reading},
    Hub,
};
use crate::words::autopilot as say;
use nova_agent::wire::{is_silent, Role};

/// A narrow match for permission to *continue already requested work*. A question about
/// a named transfer, deletion, recipient or credential must keep its ordinary consent path.
pub(in crate::hub) fn continuation(text: &str) -> bool {
    let Some(last) = text.trim().strip_suffix('?') else { return false };
    let words = last.rsplit(['.', '!', '?', '\n']).next().unwrap_or(last).trim().to_lowercase();
    let question = words.strip_prefix("вопрос:").or_else(|| words.strip_prefix("question:")).unwrap_or(&words).trim();
    matches!(question, "продолжать" | "продолжить" | "продолжаем" | "начинать" | "начинаем" | "приступать" | "приступить"
        | "можно начинать" | "можно продолжать" | "мне продолжать" | "продолжать работу" | "продолжать реализацию"
        | "мне приступать к работе" | "можно приступать" | "приступать к работе" | "можно начать работу"
        | "продолжать реализацию приложения" | "перейти к реализации" | "начать работу" | "продолжать дальше"
        | "continue" | "proceed" | "shall i continue" | "should i continue" | "shall i proceed" | "should i proceed"
        | "shall i start" | "should i start" | "працювати далі" | "продовжувати" | "продовжити" | "pokračovať" | "mám pokračovať")
}

pub(in crate::hub) enum End { Ordinary, Recover, Ask }

impl Hub {
    pub(in crate::hub) fn own_question(&mut self, id: u64, now: std::time::Instant) -> End {
        let Some(slot) = self.sessions.get_mut(&id) else { return End::Ordinary };
        if slot.info.role != Role::Dispatcher || !slot.info.autopilot || slot.heard.stopped {
            return End::Ordinary;
        }
        let said = slot.turn_said();
        if said.trim().is_empty() || is_silent(&said) {
            return End::Ordinary;
        }
        let question = match read::read(&said) {
            Reading::Asks(question) | Reading::Maybe(question, true) => question,
            Reading::No | Reading::Maybe(..) => {
                slot.round.pressed = false;
                slot.round.retry_question = None;
                return End::Ordinary;
            }
        };
        let routine = continuation(&question);
        let explicit = question.lines().any(|line| ["Вопрос:", "Question:"].iter().any(|prefix| line.trim_start().starts_with(prefix)));
        let question = nova_agent::cut(&question, read::QUESTION_CHARS);
        if !routine && (explicit || slot.round.pressed) {
            slot.round.retry_question = None;
            // A background turn cannot answer or replace a previous request for the user.
            if slot.info.asks.is_none() {
                slot.info.asks = Some(question);
                self.store.save(&slot.info, false);
                return End::Ask;
            }
            return End::Ordinary;
        }
        if slot.round.pressed && routine {
            // A stubborn model needs another attempt even at intake, before there are tasks
            // for a normal round. Reuse the round clock and its quiet backoff, never a hot loop.
            slot.round.retry_continuation(question, now);
        } else {
            slot.round.pressed = true;
            slot.updates.own_question(say::own_question(&question));
        }
        End::Recover
    }
}

#[cfg(test)]
mod tests;

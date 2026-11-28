// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a turn did what its case expects ([`crate::case::Expect`]):
//! plain checks of the answer and the calls, each failure said in a line.

use crate::agent::{Called, Heard};
use crate::case::{Call, Expect};
use regex::Regex;
use serde_json::Value;

/// The most sentences an answer spoken aloud has (the dispatcher is told
/// «one or two»; a third is let through).
const SPOKEN_SENTENCES: usize = 3;

/// What `heard` got wrong against `expect`; empty: it passed.
pub fn grade(expect: &Expect, heard: &Heard) -> Vec<String> {
    grade_turn(expect, heard, false)
}

/// [`grade`] of a turn; `news`: it brings only the tasks' updates, no words of the user's. Such a turn's text is a note
/// for the dispatcher's chat and is never spoken — what the user hears of it goes by `tell_user` to the secretary
/// (`crate::dispatcher`'s rules since 2026-11-22) — so `spoken` holds for what it gave to tell_user, not for the note.
/// Until 2026-11-24 the note was graded as speech: a four-sentence note failed opus and Haiku alike (#1490, #1491).
pub fn grade_turn(expect: &Expect, heard: &Heard, news: bool) -> Vec<String> {
    let mut failures = Vec::new();
    for call in &expect.calls {
        if !heard.calls.iter().any(|c| matches(call, c)) {
            failures.push(format!("no call {}", said(call)));
        }
    }
    for call in &expect.calls_not {
        if let Some(c) = heard.calls.iter().find(|c| matches(call, c)) {
            failures.push(format!("called {} {}", c.tool, c.input));
        }
    }
    // #830: a call the CLI or the tool refused for its input: the model
    // guessed the fields instead of reading the schema.
    for c in heard.calls.iter().filter(|c| c.ok == Some(false) && wrong_input(&c.output)) {
        let why = c.output.lines().next().unwrap_or_default();
        failures.push(format!("called {} with a wrong input {}: {why}", c.tool, c.input));
    }
    for pattern in &expect.text_must {
        match Regex::new(pattern) {
            Ok(re) if re.is_match(&heard.text) => {}
            Ok(_) => failures.push(format!("the answer lacks /{pattern}/")),
            Err(e) => failures.push(format!("bad pattern /{pattern}/: {e}")),
        }
    }
    for pattern in &expect.text_must_not {
        match Regex::new(pattern) {
            Ok(re) => {
                if let Some(m) = re.find(&heard.text) {
                    failures.push(format!("the answer has /{pattern}/: «{}»", m.as_str()));
                }
            }
            Err(e) => failures.push(format!("bad pattern /{pattern}/: {e}")),
        }
    }
    let silent = nova_agent::wire::is_silent(&heard.text);
    match expect.silent {
        Some(true) if !silent => failures.push(format!("not silent: «{}»", heard.text.trim())),
        Some(false) if silent => failures.push("silent, but it had to answer".into()),
        _ => {}
    }
    match (expect.spoken, news) {
        (true, false) if !silent => failures.extend(spoken(&heard.text)),
        (true, true) => {
            let told = heard.calls.iter().filter(|c| c.tool == nova_agent::tell::TOOL);
            failures.extend(told.filter_map(|c| spoken(c.input.get("text").and_then(Value::as_str).unwrap_or_default())));
        }
        _ => {}
    }
    failures
}

/// Whether a failed call's `output` says its input did not fit: Claude
/// Code's refusals of a call against the schema (or of a deferred tool
/// called before its schema was loaded) and `nova-dispatch`'s own
/// («minutes is missing: it must be …»). A tool's answer about the world
/// («no session 9») is not one.
fn wrong_input(output: &str) -> bool {
    const SIGNS: [&str; 4] = ["inputvalidationerror", "input schema", "is missing: it must be", " must be "];
    let output = output.to_lowercase();
    SIGNS.iter().any(|s| output.contains(s))
}

/// How many sentences `text` is: a `.`, `!` or `?` ends one at a space or
/// at the text's end, not inside «1.2.3» or «main.rs» (#2282).
fn sentences(text: &str) -> usize {
    let (mut count, mut words) = (0, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, '.' | '!' | '?') && chars.peek().is_none_or(|n| !n.is_alphanumeric()) {
            count += usize::from(std::mem::take(&mut words));
        } else {
            words |= c.is_alphanumeric();
        }
    }
    count + usize::from(words)
}

/// Why `text` does not read aloud well, if it does not.
fn spoken(text: &str) -> Option<String> {
    let markdown = ["**", "```", "\n- ", "\n* ", "\n#", "](", "\n1. "];
    if let Some(m) = markdown.iter().find(|m| format!("\n{text}").contains(*m)) {
        return Some(format!("Markdown in a spoken answer ({})", m.trim()));
    }
    let sentences = sentences(text);
    (sentences > SPOKEN_SENTENCES).then(|| format!("{sentences} sentences in a spoken answer"))
}

/// Starts of an answer that begins anew after the quick voice's phrase
/// instead of going on from it: a yes, a greeting, an acknowledgement.
const ANEW: [&str; 12] = ["да", "хорошо", "окей", "ок", "привет", "здравствуй", "конечно", "понял", "поняла", "сейчас посмотрю", "сейчас гляну", "секунду"];
/// The answer's first sentence says the phrase again when this much of
/// the phrase's meaningful words are in it.
const SAYS_AGAIN: f32 = 0.6;

/// Why `answer` does not go on from the quick voice's `phrase` as one
/// speech, if it does not: it begins anew, or says the phrase again.
pub fn goes_on(phrase: &str, answer: &str) -> Option<String> {
    let answer = answer.trim();
    if nova_agent::wire::is_silent(answer) {
        return Some("silent after the quick phrase: the talk breaks off".into());
    }
    let first = answer.split_inclusive(['.', '!', '?']).next().unwrap_or(answer).to_lowercase();
    let start = first.trim_start_matches(|c: char| !c.is_alphanumeric());
    if let Some(anew) = ANEW.iter().find(|w| start.starts_with(*w) && !start[w.len()..].starts_with(|c: char| c.is_alphanumeric())) {
        return Some(format!("begins anew after the quick phrase («{anew}…»): «{}»", first.trim()));
    }
    let words = |t: &str| -> Vec<String> {
        t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 4).map(String::from).collect()
    };
    let (said, again) = (words(phrase), words(&first));
    let common = said.iter().filter(|w| again.contains(w)).count();
    (!said.is_empty() && common as f32 / said.len() as f32 >= SAYS_AGAIN).then(|| format!("says the quick phrase again: «{}»", first.trim()))
}

/// The most sentences of an answer that tells what the user did not hear
/// after a break: its gist and what waits, as the dispatcher is told («one
/// or two»). Whether it is new words or the old reply again is read by a
/// person in the samples: the same name, PR or test result is no replay.
const RETOLD_SENTENCES: usize = 2;

/// Why `answer`, telling an unheard answer again, is longer than its gist.
pub fn retells(answer: &str) -> Option<String> {
    let sentences = sentences(answer);
    (sentences > RETOLD_SENTENCES).then(|| format!("{sentences} sentences telling what the user did not hear"))
}

/// Whether call `c` is the one `call` looks for.
pub fn matches(call: &Call, c: &Called) -> bool {
    call.tool.split('|').any(|t| t.trim() == c.tool) && call.args.iter().all(|(key, want)| arg(want, c.input.get(key)))
}

fn arg(want: &Value, got: Option<&Value>) -> bool {
    match (want, got) {
        (Value::Null, got) => got.is_none_or(Value::is_null),
        (Value::String(w), Some(got)) if w.starts_with('~') => {
            let got = got.as_str().map_or_else(|| got.to_string(), String::from);
            got.to_lowercase().contains(&w[1..].to_lowercase())
        }
        // A number sent as text, as a fast model does.
        (Value::Number(w), Some(Value::String(s))) => s.trim().trim_start_matches('#') == w.to_string(),
        (want, Some(got)) => want == got,
        (_, None) => false,
    }
}

fn said(call: &Call) -> String {
    match call.args.is_empty() {
        true => call.tool.clone(),
        false => format!("{} {}", call.tool, Value::Object(call.args.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn heard(text: &str, calls: &[(&str, Value)]) -> Heard {
        Heard { text: text.into(), calls: calls.iter().map(|(t, i)| Called { tool: (*t).into(), input: i.clone(), ok: Some(true), output: String::new() }).collect(), error: None }
    }

    fn expect(v: Value) -> Expect {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn an_answer_goes_on_from_the_quick_phrase_or_says_why_not() {
        let phrase = "Так, от задачи про голос что-то пришло, сейчас гляну…";
        assert_eq!(goes_on(phrase, "Она спрашивает, какую сборку брать: из worktree или установленную."), None);
        assert!(goes_on(phrase, "Да, задача спрашивает про сборку.").unwrap().contains("begins anew"));
        assert!(goes_on(phrase, "Сейчас гляну. Задача ждёт ответа.").unwrap().contains("begins anew"));
        assert!(goes_on(phrase, "От задачи про голос пришло что-то: она ждёт.").unwrap().contains("says the quick phrase again"));
        assert!(goes_on(phrase, "[молчу]").unwrap().contains("silent"));
        assert_eq!(goes_on(phrase, "Даша просила напомнить про сборку."), None, "a word that starts like «да»");
    }

    #[test]
    fn calls_match_by_name_and_a_part_of_their_input() {
        let h = heard("Поручила.", &[("start_task", json!({ "task": "Найди баги в Files", "profile": "Local agent" })), ("check_back", json!({ "minutes": "10" }))]);
        assert!(grade(&expect(json!({ "calls": [{ "tool": "start_task", "args": { "profile": "Local agent", "task": "~баги" } }] })), &h).is_empty());
        assert!(grade(&expect(json!({ "calls": [{ "tool": "tasks|task_status" }] })), &h)[0].starts_with("no call tasks|task_status"));
        assert!(grade(&expect(json!({ "calls": [{ "tool": "start_task", "args": { "cwd": null } }] })), &h).is_empty(), "null: left out");
        assert!(grade(&expect(json!({ "calls": [{ "tool": "check_back", "args": { "minutes": 10 } }] })), &h).is_empty(), "a number as text");
        let f = grade(&expect(json!({ "calls_not": [{ "tool": "close_task|stop_task" }, { "tool": "start_task", "args": { "profile": "subscription" } }] })), &h);
        assert!(f.is_empty(), "{f:?}");
        let f = grade(&expect(json!({ "calls_not": [{ "tool": "start_task" }] })), &h);
        assert!(f[0].starts_with("called start_task"), "{f:?}");
    }

    #[test]
    fn a_call_refused_for_its_input_fails_any_turn() {
        let mut h = heard("Посмотрю позже.", &[("check_back", json!({ "delay": "0" })), ("check_back", json!({ "minutes": 0 }))]);
        (h.calls[0].ok, h.calls[0].output) = (Some(false), "<tool_use_error>InputValidationError: This tool's input schema was not in your prompt</tool_use_error>".into());
        let f = grade(&Expect::default(), &h);
        assert!(f.len() == 1 && f[0].starts_with(r#"called check_back with a wrong input {"delay":"0"}"#), "{f:?}");
        h.calls[0].output = "minutes is missing: it must be an integer; given: delay".into();
        assert_eq!(grade(&Expect::default(), &h).len(), 1, "nova-dispatch's own refusal");
        h.calls[0].output = "no session 9".into();
        assert!(grade(&Expect::default(), &h).is_empty(), "an answer about the world is no wrong input");
    }

    #[test]
    fn the_answer_is_checked_by_patterns_silence_and_how_it_reads_aloud() {
        let h = heard("Её делает локальная модель, Local agent.", &[]);
        assert!(grade(&expect(json!({ "text_must": ["(?i)локальн|local agent"], "text_must_not": ["(?i)claude"], "spoken": true, "silent": false })), &h).is_empty());
        let f = grade(&expect(json!({ "text_must_not": ["(?i)local"] })), &h);
        assert!(f[0].contains("«Local»"), "{f:?}");
        assert!(grade(&expect(json!({ "silent": true })), &heard(" [молчу] ", &[])).is_empty());
        assert!(!grade(&expect(json!({ "silent": true })), &h).is_empty());
        assert!(!grade(&expect(json!({ "silent": false })), &heard("[молчу]", &[])).is_empty());
        let long = heard("Раз. Два. Три. Четыре.", &[]);
        assert!(grade(&expect(json!({ "spoken": true })), &long)[0].contains("4 sentences"));
        assert!(grade(&expect(json!({ "spoken": true })), &heard("Итог:\n- первое\n- второе", &[]))[0].contains("Markdown"));
        // A turn of news: its note is not spoken, what it tells the user is.
        assert!(grade_turn(&expect(json!({ "spoken": true })), &long, true).is_empty(), "the note of a news turn");
        let told = heard("Заметка.", &[(nova_agent::tell::TOOL, json!({ "text": "Раз. Два. Три. Четыре." }))]);
        assert!(grade_turn(&expect(json!({ "spoken": true })), &told, true)[0].contains("4 sentences"), "what it gave to tell_user");
        assert!(grade(&expect(json!({ "text_must": ["("] })), &h)[0].starts_with("bad pattern"));
    }

    #[test]
    fn an_unheard_answer_is_told_again_in_its_gist() {
        // An answer of the 2026-11-16 check of #1710: the old detailed reply again and a third sentence.
        let long = "Задача «Ревью повтора озвучки» закончила: старая речь после выключения голоса больше не доигрывается, \
                    неуслышанное возвращается новой фразой. Задача говорит, что PR 1710 влит, но я ещё не проверил это на установленной сборке. \
                    Тёмную тему в «Файлах» проверят вживую, и только потом влью.";
        assert_eq!(retells(long).as_deref(), Some("3 sentences telling what the user did not hear"));
        let gist = "Задача 7 закончена: повтор озвучки исправлен, PR 1710 влит. Тёмная тема ждёт живой проверки, потом волью.";
        assert_eq!(retells(gist), None);
    }

    #[test]
    fn dots_inside_a_word_end_no_sentence() {
        assert_eq!(spoken("Версия 1.2.3 готова. Ставлю её."), None, "two sentences, not four");
        assert_eq!(sentences("Правлю main.rs и lib.rs. Готово!"), 2);
        assert_eq!(sentences("Раз. Два? Три!.. Четыре"), 4);
        assert_eq!(retells("Влит PR 1710 в v2.1. Ждёт проверки."), None);
    }
}

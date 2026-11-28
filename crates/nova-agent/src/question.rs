// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Questions with options an agent asks the user ([`QUESTION_TOOL`],
//! Claude Code's `AskUserQuestion`): what they ask as the window shows it,
//! and the agent's input with the user's answers in it.
//!
//! The question comes as an approval of that tool. Its answer is not
//! «Разрешить» but the options chosen, one answer per question in order
//! ([`crate::wire::Request::Reply`]); several options of one question go
//! as one answer, joined with «, », as Claude Code's own dialog joins them.

use crate::event::{Tool, QUESTION_TOOL};
use serde_json::{Map, Value};

/// One question of the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    /// A word or two over it («Формат»); may be empty.
    pub header: String,
    pub options: Vec<Choice>,
    /// Several options may be chosen.
    pub multi: bool,
}

/// An option of a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

/// The questions `tool` asks; empty when it is no question or its input
/// is one this build does not know.
pub fn questions(tool: &Tool) -> Vec<Question> {
    match tool {
        Tool::Other { name, input } if name == QUESTION_TOOL => read(input),
        _ => Vec::new(),
    }
}

/// The questions in a question call's `input`.
pub(crate) fn read(input: &Value) -> Vec<Question> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let Some(asked) = input.get("questions").and_then(Value::as_array) else { return Vec::new() };
    asked
        .iter()
        .filter_map(|q| {
            let text = q.get("question")?.as_str()?.trim().to_string();
            let options = q
                .get("options")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|o| match o.as_str() {
                    Some(label) => Some(Choice { label: label.to_string(), description: String::new() }),
                    None => Some(Choice { label: o.get("label")?.as_str()?.to_string(), description: s(o, "description") }),
                })
                .collect();
            Some(Question { text, header: s(q, "header"), options, multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false) })
        })
        .collect()
}

/// The call's `input` with the user's `answers` in it, as Claude Code takes
/// them back (`answers`: the question's text → the answer). An answer
/// missing at the end is left out: the agent sees that question unanswered.
pub fn answered(input: &Value, answers: &[String]) -> Value {
    let mut map = Map::new();
    for (q, a) in read(input).iter().zip(answers) {
        map.insert(q.text.clone(), Value::String(a.trim().to_string()));
    }
    let mut input = input.clone();
    if let Some(obj) = input.as_object_mut() {
        obj.insert("answers".into(), Value::Object(map));
    }
    input
}

/// The answers as one line for an agent that takes text only, and for a
/// person to read: «Какой формат? — PDF».
pub fn said(input: &Value, answers: &[String]) -> String {
    let asked = read(input);
    answers
        .iter()
        .enumerate()
        .map(|(i, a)| match asked.get(i) {
            Some(q) => format!("{} — {}", q.text, a.trim()),
            None => a.trim().to_string(),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The questions whole, for an agent that must put them to the user as
/// they are (a dispatcher, a task asking for its subtask): each with its
/// header, whether several may be chosen, every option and what it means.
/// Empty for no questions. The frame is English, as the agents' tools'.
pub fn told(asked: &[Question]) -> String {
    let mut out = Vec::new();
    for (i, q) in asked.iter().enumerate() {
        let header = if q.header.is_empty() { String::new() } else { format!(" «{}»", q.header) };
        let pick = if q.multi { "several may be chosen" } else { "one to choose" };
        out.push(format!("Question {}{header} ({pick}): {}", i + 1, q.text));
        for o in &q.options {
            out.push(match o.description.is_empty() {
                true => format!("  - {}", o.label),
                false => format!("  - {} — {}", o.label, o.description),
            });
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ask() -> Value {
        json!({"questions": [
            {"question": "Какой формат?", "header": "Формат", "options": [{"label": "PDF", "description": "для печати"}, {"label": "PNG"}], "multiSelect": false},
            {"question": "Куда положить?", "options": ["Рабочий стол", "Загрузки"], "multiSelect": true}
        ]})
    }

    #[test]
    fn questions_are_read_with_their_options() {
        let qs = questions(&Tool::Other { name: QUESTION_TOOL.into(), input: ask() });
        assert_eq!(qs.len(), 2);
        assert_eq!(qs[0], Question { text: "Какой формат?".into(), header: "Формат".into(), options: vec![Choice { label: "PDF".into(), description: "для печати".into() }, Choice { label: "PNG".into(), description: String::new() }], multi: false });
        assert!(qs[1].multi && qs[1].options[1].label == "Загрузки");
        assert!(questions(&Tool::Other { name: "Bash".into(), input: ask() }).is_empty(), "another tool");
        assert!(questions(&Tool::Other { name: QUESTION_TOOL.into(), input: Value::Null }).is_empty());
    }

    /// Task 312's question, longer than a line: every word and option,
    /// with what each means, reaches whoever must ask it (2026-11-13).
    #[test]
    fn a_long_question_is_told_whole_with_its_options() {
        let long = "Быстрый голос: искусственная пауза в этом ходе не добавлялась. ".repeat(8) + "Как быть с передачей фразы?";
        let input = json!({"questions": [
            {"question": long, "header": "Фраза в ход", "options": [
                {"label": "Не слать в ход (Рекомендую)", "description": "Codex не получает фразу во время ответа: ответ на ~2 с раньше."},
                {"label": "Оставить как есть", "description": "Большая модель знает фразу до ответа, но каждый ход на ~2 с дольше."}
            ], "multiSelect": false},
            {"question": "Куда положить?", "options": ["Рабочий стол", "Загрузки"], "multiSelect": true}
        ]});
        let told = told(&questions(&Tool::Other { name: QUESTION_TOOL.into(), input }));
        let want = [
            format!("Question 1 «Фраза в ход» (one to choose): {long}"),
            "  - Не слать в ход (Рекомендую) — Codex не получает фразу во время ответа: ответ на ~2 с раньше.".into(),
            "  - Оставить как есть — Большая модель знает фразу до ответа, но каждый ход на ~2 с дольше.".into(),
            "Question 2 (several may be chosen): Куда положить?".into(),
            "  - Рабочий стол\n  - Загрузки".into(),
        ]
        .join("\n");
        assert_eq!(told, want);
        assert_eq!(super::told(&[]), "");
    }

    #[test]
    fn answers_go_back_by_the_questions_text() {
        let input = answered(&ask(), &["PDF".into(), "Рабочий стол, Загрузки".into()]);
        assert_eq!(input["answers"], json!({"Какой формат?": "PDF", "Куда положить?": "Рабочий стол, Загрузки"}));
        assert_eq!(input["questions"], ask()["questions"], "the rest of the input stays");
        assert_eq!(answered(&ask(), &["Свой ответ".into()])["answers"], json!({"Какой формат?": "Свой ответ"}));
        assert_eq!(said(&ask(), &["PDF".into()]), "Какой формат? — PDF");
    }
}

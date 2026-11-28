// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Итог» of a chat: the header's button (and ⌘⇧I) asks the service for a
//! very short summary — what was done, the problems, where it stands — made
//! by a copy of the chat's conversation on the service model
//! (`Request::Summary`), and shows it on a card over the top of the chat.
//! Each chat keeps its last summary while the window lives, with the time it
//! was made: coming back, the button shows it at once, «Обновить» asks anew.
//! It is asked on a thread of its own ([`crate::aside`]'s `ask`): the window
//! never waits for a model, and nothing is asked unless the user presses.

use crate::BrainApp;
use nova_agent::wire::Request;
use std::{collections::HashMap, sync::mpsc::Receiver, time::SystemTime};

/// A chat's summary.
#[derive(Debug)]
pub struct Summary {
    /// `None` while it is being made; an error says why there is none.
    pub text: Option<Result<String, String>>,
    /// When the last one came.
    pub made: Option<SystemTime>,
    /// Its card is shown.
    pub open: bool,
    rx: Option<Receiver<Result<String, String>>>,
}

impl Summary {
    /// Being made now (a summary asked anew keeps the older one till then).
    pub fn waiting(&self) -> bool {
        self.rx.is_some()
    }
}

/// Every chat's summary, by its id. A chat has one at most, and only chats
/// the user summed up have one: bounded by the chats.
#[derive(Debug, Default)]
pub struct Summaries(HashMap<u64, Summary>);

impl Summaries {
    /// Answers that came; true when one did.
    pub(crate) fn take(&mut self) -> bool {
        let mut news = false;
        for s in self.0.values_mut() {
            if let Some(said) = s.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
                s.rx = None;
                // A summary that failed says why in its place.
                // Nothing said is no summary: why, not an empty card.
                let said = said.map(|t| t.trim().to_string());
                s.text = Some(said.and_then(|t| if t.is_empty() { Err(crate::words::composer::summary_empty().to_string()) } else { Ok(t) }));
                s.made = Some(SystemTime::now());
                news = true;
            }
        }
        news
    }
}

impl BrainApp {
    /// The header's «Итог»: the chat shown's summary on its card — the one
    /// it has, or a new one asked when it has none; pressed while the card
    /// is open, the card goes.
    pub fn toggle_summary(&mut self) {
        let Some(chat) = self.current else { return };
        match self.composer.side.summaries.0.get_mut(&chat) {
            Some(s) if s.open => s.open = false,
            Some(s) => s.open = true,
            None => self.refresh_summary(),
        }
    }

    /// «Обновить» (and the first press): ask for the chat shown's summary anew.
    pub fn refresh_summary(&mut self) {
        let Some(chat) = self.current else { return };
        let side = &mut self.composer.side;
        let rx = crate::aside::ask(side.socket(), Request::Summary { id: chat }, self.wake.clone());
        let s = side.summaries.0.entry(chat).or_insert(Summary { text: None, made: None, open: true, rx: None });
        s.open = true;
        s.rx = Some(rx);
    }

    /// × or Esc on the card: it goes, the summary stays for the next press.
    pub fn close_summary(&mut self) {
        if let Some(s) = self.current.and_then(|c| self.composer.side.summaries.0.get_mut(&c)) {
            s.open = false;
        }
    }

    /// The summary card of the chat shown, while it is open.
    pub fn shown_summary(&self) -> Option<&Summary> {
        self.current.and_then(|c| self.composer.side.summaries.0.get(&c)).filter(|s| s.open)
    }
}

/// The summary as the card shows it: the lead (the outcome in a sentence
/// or three), the sections with their points, and the verdict — may the
/// chat be closed. A text of another shape (the user's own prompt) still
/// reads: words before any heading are the lead, no `VERDICT:` line is no
/// verdict.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub lead: String,
    pub sections: Vec<Section>,
    pub verdict: Option<(Verdict, String)>,
}

/// A section: its heading as written, what it is about, its points.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub title: String,
    pub kind: Kind,
    pub points: Vec<String>,
}

/// What a section is about, by its heading in any of NovaOS's languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Done,
    Problems,
    Next,
    Other,
}

/// The summary's answer to «can this chat be closed?».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Done, nothing left: close it.
    Close,
    /// Waits for the user or for something running (CI, the train).
    Wait,
    /// The work is not finished.
    Open,
}

impl Kind {
    fn of(title: &str) -> Kind {
        let t = title.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
        if has(&["пробл", "problem", "probl", "ошиб", "помил", "chyb"]) {
            Kind::Problems
        } else if has(&["дальше", "далі", "next", "ďalej", "статус", "status", "сейчас", "зараз", "teraz", "осталось", "залиш", "ждёт", "чека"]) {
            Kind::Next
        } else if has(&["сдела", "зробл", "done", "hotov", "urob", "выполн", "виконан"]) {
            Kind::Done
        } else {
            Kind::Other
        }
    }
}

/// The verdict of a `VERDICT: close — reason` line, if it is one.
fn verdict(line: &str) -> Option<(Verdict, String)> {
    let rest = line.get(..8).filter(|h| h.eq_ignore_ascii_case("verdict:")).map(|_| line[8..].trim())?;
    let word: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let v = match word.to_ascii_lowercase().as_str() {
        "close" | "closed" | "done" => Verdict::Close,
        "wait" | "waiting" => Verdict::Wait,
        "open" | "unfinished" => Verdict::Open,
        _ => return None,
    };
    let why = rest[word.len()..].trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '—' | '–' | '-' | ':' | '|' | '.'));
    Some((v, why.trim().to_string()))
}

/// The summary's Markdown read as [`Parsed`]; marks of bold, code and
/// quotes go.
pub fn parse(text: &str) -> Parsed {
    let clean = |s: &str| s.replace("**", "").replace('`', "").trim().to_string();
    let mut out = Parsed::default();
    let mut lead = Vec::new();
    for l in text.lines().map(|l| l.trim().trim_start_matches('>').trim()) {
        if l.is_empty() || l.starts_with("```") || l.chars().all(|c| matches!(c, '-' | '*' | '_')) {
            continue;
        }
        if let Some(v) = verdict(&clean(l)) {
            out.verdict = Some(v);
            continue;
        }
        let bold = l.starts_with("**") && l.trim_end_matches(':').ends_with("**");
        let heading = l.strip_prefix('#').map(|h| h.trim_start_matches('#')).or_else(|| bold.then_some(l));
        if let Some(h) = heading {
            let title = clean(h).trim_end_matches(':').to_string();
            out.sections.push(Section { kind: Kind::of(&title), title, points: Vec::new() });
            continue;
        }
        let point = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).or_else(|| l.strip_prefix("• ")).map(clean);
        match (out.sections.last_mut(), point) {
            (Some(s), p) => s.points.push(p.unwrap_or_else(|| clean(l))),
            // Points before any heading: a section with no title.
            (None, Some(p)) => out.sections.push(Section { title: String::new(), kind: Kind::Other, points: vec![p] }),
            (None, None) => lead.push(clean(l)),
        }
    }
    out.lead = lead.join(" ");
    // «No problems» said as a point is no section.
    out.sections.retain(|s| !s.points.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat, Provider};

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-summary-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    fn settle(a: &mut BrainApp) {
        nova_jobs::rest(&a.wake);
        assert!(a.take_side(), "no answer from the side thread");
    }

    #[test]
    fn the_button_asks_once_then_shows_and_hides_what_came() {
        let mut a = app();
        a.toggle_summary();
        assert!(a.shown_summary().is_none(), "no chat: nothing to sum up");
        a.current = Some(4);
        a.toggle_summary();
        assert!(a.shown_summary().is_some_and(|s| s.waiting() && s.text.is_none()), "being made, its card open");
        settle(&mut a);
        let s = a.shown_summary().unwrap();
        assert!(matches!(s.text, Some(Err(_))) && s.made.is_some() && !s.waiting(), "no service: why");
        a.toggle_summary();
        assert!(a.shown_summary().is_none(), "a press with the card open hides it");
        a.toggle_summary();
        assert!(a.shown_summary().is_some_and(|s| !s.waiting()), "shown again, not asked again");
        a.current = Some(5);
        assert!(a.shown_summary().is_none(), "another chat's card is not shown");
        a.current = Some(4);
        a.close_summary();
        assert!(a.shown_summary().is_none());
        a.refresh_summary();
        assert!(a.shown_summary().is_some_and(Summary::waiting), "«Обновить» asks anew");
    }

    #[test]
    fn the_lead_the_sections_and_the_verdict() {
        let md = "Поезд **вливает** пачками. Шаг раз в 15 минут.\n\n## Сделано\n- PR `#1012`\n* docs/TRAIN.md\n\n---\n\
                  **Проблемы:**\n- красный check-hitch — решено\n## Дальше\nждём рейс #1009\nVERDICT: wait — ждёт поезда";
        let p = parse(md);
        assert_eq!(p.lead, "Поезд вливает пачками. Шаг раз в 15 минут.");
        let got: Vec<_> = p.sections.iter().map(|s| (s.kind, s.title.as_str(), s.points.len())).collect();
        assert_eq!(got, vec![(Kind::Done, "Сделано", 2), (Kind::Problems, "Проблемы", 1), (Kind::Next, "Дальше", 1)]);
        assert_eq!(p.sections[0].points[0], "PR #1012");
        assert_eq!(p.verdict, Some((Verdict::Wait, "ждёт поезда".into())));
    }

    #[test]
    fn a_text_of_another_shape_still_reads() {
        let p = parse("- одно\n- другое\n## Next steps\n\n## Notes\nverdict: CLOSE: all merged");
        assert_eq!(p.lead, "");
        assert_eq!(p.sections.len(), 1, "the empty «Next steps» goes, {:?}", p.sections);
        assert_eq!((p.sections[0].kind, p.sections[0].points.len()), (Kind::Other, 2));
        assert_eq!(p.verdict, Some((Verdict::Close, "all merged".into())));
        assert_eq!(parse("VERDICT: maybe").verdict, None, "an unknown word is no verdict");
        assert_eq!(parse("Просто текст.").lead, "Просто текст.");
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Live dictation text plan: commits, preedit tail, continuation space.

use std::time::{Duration, Instant};

const MAX_BYTES: usize = 3000;
const CONTINUE_WITHIN: Duration = Duration::from_secs(15);
const NO_SPACE_BEFORE: &str = ".,;:!?…)]}";

pub struct Ops {
    pub commit: String,
    pub preedit: String,
}

pub struct Diverged;

pub struct LivePlan {
    lead_allowed: bool,
    delivered: String,
    preedit: String,
}

impl LivePlan {
    pub fn new(lead_allowed: bool) -> Self {
        Self { lead_allowed, delivered: String::new(), preedit: String::new() }
    }

    /// Session text as shown: leading spaces dropped, continuation space before
    /// the first visible char. Returns it with the byte length of its final part.
    fn shape(&self, final_text: &str, tail: &str) -> (String, usize) {
        let all = format!("{final_text}{tail}");
        let body = all.trim_start();
        let cut = all.len() - body.len();
        let lead = match body.chars().next() {
            Some(c) if needs_lead_space(self.lead_allowed, c) => " ",
            _ => "",
        };
        let fin = if final_text.len() > cut { lead.len() + final_text.len() - cut } else { 0 };
        (format!("{lead}{body}"), fin)
    }

    /// Part of `shaped` final text not yet delivered. If the recognizer
    /// changed already committed trailing whitespace, keep what was sent.
    fn rest<'a>(&self, shaped: &'a str) -> Option<&'a str> {
        if let Some(rest) = shaped.strip_prefix(&self.delivered) {
            return Some(rest);
        }
        let sent = self.delivered.trim_end();
        let rest = shaped.strip_prefix(sent)?;
        Some(if sent.len() < self.delivered.len() { rest.trim_start() } else { rest })
    }

    pub fn hypothesis(&mut self, final_text: &str, tail: &str) -> Option<Ops> {
        let (shaped, fin) = self.shape(final_text, tail);
        let commit = match self.rest(&shaped[..fin]) {
            Some(r) => r.to_string(),
            None => {
                tracing::warn!(sent_bytes = self.delivered.len(), final_bytes = final_text.len(), "live text: final part shrank, not committing");
                String::new()
            }
        };
        let preedit = last_bytes(&shaped[fin..], MAX_BYTES).to_string();
        if commit.is_empty() && preedit == self.preedit {
            return None;
        }
        self.delivered.push_str(&commit);
        self.preedit.clone_from(&preedit);
        Some(Ops { commit, preedit })
    }

    pub fn finish(&mut self, final_text: &str) -> Result<Ops, Diverged> {
        let (shaped, _) = self.shape(final_text, "");
        let commit = self.rest(&shaped).ok_or(Diverged)?.to_string();
        self.delivered.push_str(&commit);
        self.preedit.clear();
        Ok(Ops { commit, preedit: String::new() })
    }

    pub fn clear(&mut self) -> Option<Ops> {
        if self.preedit.is_empty() {
            return None;
        }
        self.preedit.clear();
        Some(Ops { commit: String::new(), preedit: String::new() })
    }

    pub fn delivered(&self) -> &str {
        &self.delivered
    }
}

pub struct LastDictation<T> {
    pub surface: T,
    pub at: Instant,
    pub ended_with_space: bool,
}

pub fn continuation_allowed<T: PartialEq>(last: Option<&LastDictation<T>>, target: &T, now: Instant) -> bool {
    last.is_some_and(|l| {
        l.surface == *target && now.saturating_duration_since(l.at) < CONTINUE_WITHIN && !l.ended_with_space
    })
}

pub fn needs_lead_space(allowed: bool, first: char) -> bool {
    allowed && !first.is_whitespace() && !NO_SPACE_BEFORE.contains(first)
}

/// `s` in parts of at most `max_bytes`, cut between characters. A character
/// is never split: one longer than the limit goes whole, so the parts always
/// end (a limit below it used to give empty parts for ever).
pub fn chunks(s: &str, max_bytes: usize) -> impl Iterator<Item = &str> {
    let mut rest = s;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len().min(max_bytes);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        if end == 0 {
            end = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        let (part, tail) = rest.split_at(end);
        rest = tail;
        Some(part)
    })
}

fn last_bytes(s: &str, max: usize) -> &str {
    let mut start = s.len().saturating_sub(max);
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    // Helpers avoid requiring Debug/PartialEq derives on Ops and Diverged.
    fn some(o: Option<Ops>) -> Ops {
        match o {
            Some(o) => o,
            None => panic!("expected Some(Ops), got None"),
        }
    }

    fn ok(r: Result<Ops, Diverged>) -> Ops {
        match r {
            Ok(o) => o,
            Err(_) => panic!("expected Ok(Ops), got Diverged"),
        }
    }

    fn assert_ops(o: &Ops, commit: &str, preedit: &str) {
        assert_eq!(o.commit, commit, "commit");
        assert_eq!(o.preedit, preedit, "preedit");
    }

    #[test]
    fn committed_text_only_grows_tail_is_replaced() {
        let mut p = LivePlan::new(false);
        let o = some(p.hypothesis("Привет", " ми"));
        assert_ops(&o, "Привет", " ми");
        assert_eq!(p.delivered(), "Привет");

        // Only the not-yet-sent part of final_text is committed; tail replaces preedit.
        let o = some(p.hypothesis("Привет мир", ","));
        assert_ops(&o, " мир", ",");
        assert_eq!(p.delivered(), "Привет мир");

        // Tail changes alone: nothing committed, preedit replaced as a whole.
        let o = some(p.hypothesis("Привет мир", ", как"));
        assert_ops(&o, "", ", как");

        let o = some(p.hypothesis("Привет мир, как", ""));
        assert_ops(&o, ", как", "");
        assert_eq!(p.delivered(), "Привет мир, как");
    }

    #[test]
    fn same_hypothesis_gives_none() {
        let mut p = LivePlan::new(false);
        some(p.hypothesis("Привет", " мир"));
        assert!(p.hypothesis("Привет", " мир").is_none());
        assert!(p.hypothesis("Привет", " мир").is_none());
        assert_eq!(p.delivered(), "Привет");
    }

    #[test]
    fn finish_sends_rest_and_empty_preedit() {
        let mut p = LivePlan::new(false);
        some(p.hypothesis("Привет", " ми"));
        let o = ok(p.finish("Привет мир."));
        assert_ops(&o, " мир.", "");
        assert_eq!(p.delivered(), "Привет мир.");
    }

    #[test]
    fn finish_with_trailing_space_matches() {
        // Final carries a trailing space that hypotheses did not have (В1).
        let mut p = LivePlan::new(false);
        some(p.hypothesis("Привет мир", ""));
        let o = ok(p.finish("Привет мир "));
        assert!(o.commit.trim().is_empty(), "commit was {:?}", o.commit);
        assert_eq!(o.preedit, "");

        // Delivered text ends with a space, final (e.g. trimmed elsewhere) does not.
        let mut p = LivePlan::new(false);
        some(p.hypothesis("Привет ", "мир"));
        let o = ok(p.finish("Привет"));
        assert!(o.commit.trim().is_empty(), "commit was {:?}", o.commit);
        assert_eq!(o.preedit, "");
    }

    #[test]
    fn final_text_preserves_newline_after_committed_space() {
        let mut p = LivePlan::new(false);
        some(p.hypothesis("Первая ", ""));
        let o = ok(p.finish("Первая \nВторая"));
        assert_ops(&o, "\nВторая", "");
        assert_eq!(p.delivered(), "Первая \nВторая");
    }

    #[test]
    fn empty_final_clears_preedit() {
        let mut p = LivePlan::new(false);
        some(p.hypothesis("", "при"));
        let o = ok(p.finish(""));
        assert_ops(&o, "", "");
        assert_eq!(p.delivered(), "");
    }

    #[test]
    fn finish_reports_divergence() {
        let mut p = LivePlan::new(false);
        some(p.hypothesis("Привет", ""));
        assert!(p.finish("Пока").is_err());
    }

    #[test]
    fn leading_spaces_dropped() {
        let mut p = LivePlan::new(false);
        // Session starts with spaces in the tail: they are not shown.
        let o = some(p.hypothesis("", "  при"));
        assert_ops(&o, "", "при");
        // Final text with leading spaces: spaces are not committed.
        let o = some(p.hypothesis("  Привет", " мир"));
        assert_ops(&o, "Привет", " мир");
        assert_eq!(p.delivered(), "Привет");
        // Spaces after the first visible character are kept.
        let o = some(p.hypothesis("  Привет мир", ""));
        assert_ops(&o, " мир", "");
        assert_eq!(p.delivered(), "Привет мир");

        // Only spaces so far: nothing visible committed, later text has no leading space.
        let mut p = LivePlan::new(false);
        if let Some(o) = p.hypothesis(" ", "") {
            assert_ops(&o, "", "");
        }
        let o = some(p.hypothesis(" Да", ""));
        assert_ops(&o, "Да", "");
        assert_eq!(p.delivered(), "Да");
    }

    #[test]
    fn lead_space_before_first_visible_char() {
        // First visible char in final text: exactly one space before it.
        let mut p = LivePlan::new(true);
        let o = some(p.hypothesis("  Привет", ""));
        assert_ops(&o, " Привет", "");
        assert_eq!(p.delivered(), " Привет");
        // Not repeated later.
        let o = some(p.hypothesis("  Привет мир", ""));
        assert_ops(&o, " мир", "");

        // First visible char in the tail: the space goes before it in the preedit,
        // then moves into the commit together with that text.
        let mut p = LivePlan::new(true);
        let o = some(p.hypothesis("", "при"));
        assert_ops(&o, "", " при");
        let o = some(p.hypothesis("при", "вет"));
        assert_ops(&o, " при", "вет");
        assert_eq!(p.delivered(), " при");

        // Punctuation first: no space.
        let mut p = LivePlan::new(true);
        let o = some(p.hypothesis(", да", ""));
        assert_ops(&o, ", да", "");

        // Not allowed: no space.
        let mut p = LivePlan::new(false);
        let o = some(p.hypothesis("Привет", ""));
        assert_ops(&o, "Привет", "");
    }

    fn last(surface: u32, at: Instant, ended_with_space: bool) -> LastDictation<u32> {
        LastDictation { surface, at, ended_with_space }
    }

    #[test]
    fn continuation_allowed_when_all_conditions_hold() {
        let t0 = Instant::now();
        let l = last(7, t0, false);
        assert!(continuation_allowed(Some(&l), &7, t0 + Duration::from_secs(5)));
        assert!(continuation_allowed(Some(&l), &7, t0 + Duration::from_millis(14_900)));
        assert!(!continuation_allowed::<u32>(None, &7, t0));
    }

    #[test]
    fn continuation_broken_by_other_surface() {
        let t0 = Instant::now();
        let l = last(7, t0, false);
        assert!(!continuation_allowed(Some(&l), &8, t0 + Duration::from_secs(1)));
    }

    #[test]
    fn continuation_broken_by_15s_elapsed() {
        let t0 = Instant::now();
        let l = last(7, t0, false);
        assert!(!continuation_allowed(Some(&l), &7, t0 + Duration::from_secs(15)));
        assert!(!continuation_allowed(Some(&l), &7, t0 + Duration::from_secs(60)));
    }

    #[test]
    fn continuation_broken_by_trailing_space() {
        let t0 = Instant::now();
        let l = last(7, t0, true);
        assert!(!continuation_allowed(Some(&l), &7, t0 + Duration::from_secs(1)));
    }

    #[test]
    fn no_lead_space_before_punctuation() {
        for c in ['.', ',', ';', ':', '!', '?', '…', ')', ']', '}', ' '] {
            assert!(!needs_lead_space(true, c), "no space expected before {c:?}");
        }
        for c in ['П', 'a', 'Z', '1', '('] {
            assert!(needs_lead_space(true, c), "space expected before {c:?}");
            assert!(!needs_lead_space(false, c), "not allowed, no space before {c:?}");
        }
    }

    #[test]
    fn chunks_keep_char_boundaries() {
        // 1 ASCII byte + 2000 two-byte Cyrillic chars = 4001 bytes; byte 3000 is mid-char.
        let s = format!("a{}", "я".repeat(2000));
        assert_eq!(s.len(), 4001);
        let parts: Vec<&str> = chunks(&s, 3000).collect();
        assert!(parts.len() >= 2);
        assert!(parts.iter().all(|p| !p.is_empty() && p.len() <= 3000));
        assert_eq!(parts[0].len(), 2999);
        assert_eq!(parts.concat(), s);

        // Exact multiple of ASCII.
        let s = "x".repeat(6000);
        let parts: Vec<&str> = chunks(&s, 3000).collect();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p.len() == 3000));

        // Short string: one piece as is.
        let parts: Vec<&str> = chunks("Привет", 3000).collect();
        assert_eq!(parts, vec!["Привет"]);
    }

    #[test]
    fn long_preedit_keeps_last_3000_bytes() {
        // Cut point 4001-3000 = 1001 lands on a char start: exactly the last 3000 bytes.
        let tail = format!("a{}", "я".repeat(2000));
        let mut p = LivePlan::new(false);
        let o = some(p.hypothesis("", &tail));
        assert_eq!(o.preedit.len(), 3000);
        assert!(tail.ends_with(&o.preedit));
        assert_eq!(o.commit, "");

        // Cut point mid-char: at most 3000 bytes, still a suffix on a char boundary.
        let tail = format!("{}a", "я".repeat(2000));
        let mut p = LivePlan::new(false);
        let o = some(p.hypothesis("", &tail));
        assert!(o.preedit.len() <= 3000 && o.preedit.len() >= 2997, "len {}", o.preedit.len());
        assert!(tail.ends_with(&o.preedit));
        assert!(o.preedit.ends_with('a'));
    }

    #[test]
    fn clear_keeps_committed() {
        let mut p = LivePlan::new(false);
        some(p.hypothesis("Привет", " ми"));
        let o = some(p.clear());
        assert_ops(&o, "", "");
        assert_eq!(p.delivered(), "Привет");
    }

    /// A limit smaller than a character still ends, with every character whole.
    #[test]
    fn chunks_smaller_than_a_character_still_end() {
        let parts: Vec<&str> = chunks("я😀", 1).take(10).collect();
        assert_eq!(parts, ["я", "😀"]);
        assert_eq!(chunks("яab", 0).take(10).collect::<Vec<_>>(), ["я", "a", "b"]);
    }
}

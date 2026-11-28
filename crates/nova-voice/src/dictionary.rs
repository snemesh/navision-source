// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's dictionary for dictation: words recognition does not know —
//! names, products, terms — each with how it is written and how it is heard
//! («Novision» ← «на Vision», «нова вижн»). It lives in
//! `$XDG_CONFIG_HOME/nova/dictionary.json`; Settings → «Голосовой ввод» edits
//! it and `nova-voxd` reads it when a recording starts. The words go to the
//! provider as hints ([`Dictionary::context`]); what was heard is written as
//! the word ([`Dictionary::rewrite`]).
//!
//! Text streams out while the user speaks, and text already typed is never
//! taken back, so [`Dictionary::settle`] holds back the words at the end
//! that may still turn into a heard phrase («на» before «Vision») until the
//! next words decide.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// At most this many words, and this many spellings each: the provider
/// takes a bounded context.
pub const MAX_WORDS: usize = 200;
pub const MAX_HEARD: usize = 8;
/// The longest word or spelling, in characters.
pub const MAX_LEN: usize = 80;

/// One word of the dictionary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    /// How it is written.
    pub word: String,
    /// How it is heard: what recognition writes instead of it.
    #[serde(default)]
    pub heard: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dictionary {
    #[serde(default)]
    pub words: Vec<Word>,
}

/// A heard phrase as words to match, and what replaces it.
struct Rule {
    heard: Vec<String>,
    word: String,
}

impl Dictionary {
    /// Where it lives: `$XDG_CONFIG_HOME/nova/dictionary.json`.
    pub fn path() -> PathBuf {
        nova_paths::xdg::nova_config("dictionary.json")
    }

    /// Read from `path`; missing or broken is empty (and a broken one is
    /// logged), so dictation never fails over it.
    pub fn load(path: &Path) -> Dictionary {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str::<Dictionary>(&text).map(Dictionary::tidy).unwrap_or_else(|e| {
                tracing::warn!(path = %path.display(), error = %e, "dictionary: cannot read it, dictating without it");
                Dictionary::default()
            }),
            Err(_) => Dictionary::default(),
        }
    }

    /// Write to `path` (through a file beside it, so a crash leaves the old one).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        nova_paths::file::write_atomic(path, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?.as_bytes())
    }

    /// Within limits: trimmed, no empty words or spellings, no word twice
    /// (the later one wins).
    pub fn tidy(self) -> Dictionary {
        let clip = |s: &str| s.trim().chars().take(MAX_LEN).collect::<String>();
        let mut words: Vec<Word> = Vec::new();
        for w in self.words {
            let word = clip(&w.word);
            if word.is_empty() {
                continue;
            }
            let mut heard: Vec<String> = w.heard.iter().map(|h| clip(h)).filter(|h| !h.is_empty() && !same_word(h, &word)).collect();
            heard.dedup();
            heard.truncate(MAX_HEARD);
            words.retain(|o| !same_word(&o.word, &word));
            words.push(Word { word, heard });
        }
        words.truncate(MAX_WORDS);
        Dictionary { words }
    }

    /// Add `word` heard as `heard` (spellings split at commas), or replace
    /// the entry of the same word.
    pub fn add(&mut self, word: &str, heard: &str) {
        let heard = heard.split([',', ';']).map(str::to_string).collect();
        self.words.push(Word { word: word.into(), heard });
        *self = std::mem::take(self).tidy();
    }

    /// Remove the entry of `word`.
    pub fn remove(&mut self, word: &str) {
        self.words.retain(|w| !same_word(&w.word, word));
    }

    /// The provider's context (Soniox `context`): the words as terms, and how
    /// each is heard as background text; `None` with no words.
    pub fn context(&self) -> Option<serde_json::Value> {
        if self.words.is_empty() {
            return None;
        }
        let terms: Vec<&str> = self.words.iter().map(|w| w.word.as_str()).collect();
        let said: Vec<String> = self.words.iter().filter(|w| !w.heard.is_empty()).map(|w| format!("«{}» произносится как {}.", w.word, w.heard.iter().map(|h| format!("«{h}»")).collect::<Vec<_>>().join(", "))).collect();
        let mut context = serde_json::json!({ "terms": terms });
        if !said.is_empty() {
            context["text"] = serde_json::Value::String(said.join(" "));
        }
        Some(context)
    }

    fn rules(&self) -> Vec<Rule> {
        let mut rules: Vec<Rule> = self
            .words
            .iter()
            .flat_map(|w| w.heard.iter().map(|h| Rule { heard: h.split_whitespace().map(norm).filter(|s| !s.is_empty()).collect(), word: w.word.clone() }))
            .filter(|r| !r.heard.is_empty())
            .collect();
        // The longest phrase first: «нова вижн про» before «нова вижн».
        rules.sort_by_key(|r| std::cmp::Reverse(r.heard.len()));
        rules
    }

    /// `text` with every heard phrase (whole words, any case, punctuation
    /// around kept) written as its word.
    pub fn rewrite(&self, text: &str) -> String {
        let rules = self.rules();
        if rules.is_empty() {
            return text.to_string();
        }
        let words = spans(text);
        let mut out = String::with_capacity(text.len());
        let mut at = 0; // byte offset copied so far
        let mut i = 0;
        while i < words.len() {
            match rule_at(&rules, text, &words, i) {
                Some(r) => {
                    let first = core(text, words[i]);
                    let last = core(text, words[i + r.heard.len() - 1]);
                    out.push_str(&text[at..first.0]);
                    out.push_str(&r.word);
                    at = last.1;
                    i += r.heard.len();
                }
                None => i += 1,
            }
        }
        out.push_str(&text[at..]);
        out
    }

    /// Split growing `text` into what can go out now, rewritten, and the raw
    /// end held back because it may still become a heard phrase: whole
    /// words that begin one, and a last word that may not be finished
    /// (`text` does not end in a space). `done`: nothing more will come.
    pub fn settle(&self, text: &str, done: bool) -> (String, String) {
        let rules = self.rules();
        if done || rules.is_empty() {
            return (self.rewrite(text), String::new());
        }
        let words = spans(text);
        let open = !text.ends_with(char::is_whitespace);
        let longest = rules.iter().map(|r| r.heard.len()).max().unwrap_or(0);
        // The longest end of `text` that a rule may still go on from.
        let mut hold = None;
        for k in (1..=longest.min(words.len())).rev() {
            let tail = &words[words.len() - k..];
            let may = rules.iter().any(|r| {
                k <= r.heard.len()
                    && tail.iter().enumerate().all(|(j, w)| {
                        let said = norm(&text[w.0..w.1]);
                        // A last word still being said matches the start of a word.
                        if open && j == k - 1 { r.heard[j].starts_with(&said) } else { r.heard[j] == said }
                    })
                    // A whole phrase that ended (a space after it) is decided.
                    && (k < r.heard.len() || open)
            });
            if may {
                hold = Some(tail[0].0);
                break;
            }
        }
        match hold {
            Some(mut cut) => {
                // A phrase that already matches and reaches past the cut goes whole: what went out
                // is rewritten alone, and a longer phrase from the same word would take it back.
                let mut i = 0;
                while i < words.len() {
                    match rule_at(&rules, text, &words, i) {
                        Some(r) => {
                            let end = i + r.heard.len();
                            if words[i].0 < cut && words[end - 1].0 >= cut {
                                cut = words[i].0;
                                break;
                            }
                            i = end;
                        }
                        None => i += 1,
                    }
                }
                // Keep the space before the held words with them.
                let cut = text[..cut].trim_end().len();
                (self.rewrite(&text[..cut]), text[cut..].to_string())
            }
            None => (self.rewrite(text), String::new()),
        }
    }
}

/// Whether two words are the same entry: in any case, Cyrillic too («Сбер» and «сбер»).
pub fn same_word(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The first of `rules` that heard-phrase matches the words of `text` from word `i`.
fn rule_at<'a>(rules: &'a [Rule], text: &str, words: &[(usize, usize)], i: usize) -> Option<&'a Rule> {
    rules.iter().find(|r| i + r.heard.len() <= words.len() && r.heard.iter().zip(&words[i..]).all(|(h, w)| *h == norm(&text[w.0..w.1])))
}

/// Byte spans of the words of `text` (runs of non-space).
fn spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

/// A word for matching: lowercase, without punctuation at its edges.
fn norm(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// The span of a word without the punctuation at its edges, kept in place.
fn core(text: &str, (s, e): (usize, usize)) -> (usize, usize) {
    let w = &text[s..e];
    let lead = w.len() - w.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
    let trail = w.len() - w.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
    if lead + trail >= w.len() {
        (s, e)
    } else {
        (s + lead, e - trail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict() -> Dictionary {
        let mut d = Dictionary::default();
        d.add("Novision", "на Vision, нова вижн");
        d.add("NovaOS", "нова ос");
        d
    }

    #[test]
    fn heard_phrases_are_written_as_their_word() {
        let d = dict();
        assert_eq!(d.rewrite("Мы называем это на Vision, правда."), "Мы называем это Novision, правда.");
        assert_eq!(d.rewrite("НА VISION и нова вижн"), "Novision и Novision", "any case");
        assert_eq!(d.rewrite("«на vision»!"), "«Novision»!", "punctuation around is kept");
        assert_eq!(d.rewrite("работает на Visionary"), "работает на Visionary", "whole words only");
        assert_eq!(d.rewrite("нова ос"), "NovaOS");
        assert_eq!(d.rewrite("без словаря"), "без словаря");
        assert_eq!(Dictionary::default().rewrite("на Vision"), "на Vision");
    }

    #[test]
    fn the_end_that_may_become_a_phrase_waits() {
        let d = dict();
        // «на» may be the start of «на Vision»: it waits.
        assert_eq!(d.settle("Это на ", false), ("Это".into(), " на ".into()));
        // «Vis» is a word still being said.
        assert_eq!(d.settle("Это на Vis", false), ("Это".into(), " на Vis".into()));
        // A whole phrase still open may become «Visionary»: it waits too.
        assert_eq!(d.settle("Это на Vision", false), ("Это".into(), " на Vision".into()));
        // The space after it decides: out it goes, rewritten.
        assert_eq!(d.settle("Это на Vision ", false), ("Это Novision ".into(), String::new()));
        // «на» followed by something else goes out as it is.
        assert_eq!(d.settle("Это на столе ", false), ("Это на столе ".into(), String::new()));
        // Done: everything goes out.
        assert_eq!(d.settle("Это на", true), ("Это на".into(), String::new()));
    }

    #[test]
    fn what_went_out_is_never_taken_back() {
        // The text out at every step begins with what was out before.
        let d = dict();
        let tokens = ["Мы", " назовём", " это", " на", " Vis", "ion", ",", " и", " нова", " ос", " тоже", "."];
        let mut text = String::new();
        let mut out = String::new();
        for t in tokens {
            text.push_str(t);
            let (now, held) = d.settle(&text, false);
            assert!(now.starts_with(&out), "{out:?} → {now:?}");
            assert_eq!(d.rewrite(&format!("{now}{held}")), d.rewrite(&text), "nothing lost at {text:?}");
            out = now;
        }
        let (all, _) = d.settle(&text, true);
        assert!(all.starts_with(&out));
        assert_eq!(all, "Мы назовём это Novision, и NovaOS тоже.");
    }

    #[test]
    fn the_same_word_in_another_case_is_one_entry_in_any_script() {
        let mut d = Dictionary::default();
        d.add("Сбер", "сбер");
        d.add("сбер", "с бер");
        assert_eq!(d.words.len(), 1, "{:?}", d.words);
        d.remove("СБЕР");
        assert!(d.words.is_empty());
    }

    #[test]
    fn a_phrase_that_matches_and_a_longer_one_from_its_word_never_take_back_what_went_out() {
        // «на vision» is a phrase of its own; «vision pro» begins at its last word.
        let mut d = Dictionary::default();
        d.add("Novision", "на vision");
        d.add("VisionPro", "vision pro");
        let tokens = ["Это", " на", " vision", " ", "тест", " "];
        let (mut text, mut out) = (String::new(), String::new());
        for t in tokens {
            text.push_str(t);
            let (now, held) = d.settle(&text, false);
            assert!(now.starts_with(&out), "{out:?} → {now:?} at {text:?}");
            assert_eq!(d.rewrite(&format!("{now}{held}")), d.rewrite(&text), "nothing lost at {text:?}");
            out = now;
        }
    }

    #[test]
    fn the_provider_hears_the_words_and_how_they_sound() {
        let c = dict().context().unwrap();
        assert_eq!(c["terms"], serde_json::json!(["Novision", "NovaOS"]));
        assert!(c["text"].as_str().unwrap().contains("«Novision» произносится как «на Vision», «нова вижн»."));
        assert_eq!(Dictionary::default().context(), None);
    }

    #[test]
    fn entries_are_tidied_and_kept_in_a_file() {
        let mut d = Dictionary::default();
        d.add("  Novision ", " на Vision ,, novision, ");
        d.add("", "x");
        assert_eq!(d.words, vec![Word { word: "Novision".into(), heard: vec!["на Vision".into()] }], "trimmed, no empty, not the word itself");
        d.add("novision", "нова вижн");
        assert_eq!(d.words.len(), 1, "the same word replaces its entry");
        assert_eq!(d.words[0].heard, vec!["нова вижн".to_string()]);
        d.remove("NOVISION");
        assert!(d.words.is_empty());
        let path = std::env::temp_dir().join(format!("nova-voice-dict-{}/dictionary.json", std::process::id()));
        let d = dict();
        d.save(&path).unwrap();
        assert_eq!(Dictionary::load(&path), d);
        std::fs::write(&path, "{ broken").unwrap();
        assert_eq!(Dictionary::load(&path), Dictionary::default(), "a broken file is no dictionary, not an error");
        assert_eq!(Dictionary::load(&path.with_file_name("none.json")), Dictionary::default());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

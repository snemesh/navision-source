// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's answer as speech (the window's «Разговор» and the phone's talk at the owner alike): markdown streamed in, sentences to read
//! aloud out. Code blocks and tables are not read («Код показан в чате»),
//! links read as their text, addresses as «ссылка», emphasis and list
//! marks go. A sentence goes out as soon as it ends, so the first one is
//! heard while the agent still writes the rest; very short ones wait for
//! the next, very long ones are cut at a comma.
//!
//! [`Chunker::clauses`] cuts finer, for a voice that synthesises text as it
//! is appended to one stream (the phone's direct talk, 19.11): a piece goes
//! at its first punctuation mark or after [`WORDS`] words, whichever comes
//! first, and [`Chunker::take`] gives up the whole words still gathered when
//! the caller has waited long enough. The same text comes out, cut otherwise.

/// Sentences shorter than this wait to go with the next one.
const MIN: usize = 24;
/// A sentence longer than this is cut at a comma, a dash or a space.
const MAX: usize = 240;
/// Inline code longer than this is not read.
const SHORT_CODE: usize = 32;
/// [`Chunker::clauses`]: a piece with no punctuation mark goes after this many words (the first sound comes after
/// about three or four words, asked 19.11).
pub const WORDS: usize = 4;

crate::phrases! {
    pub fn code_shown() { ru: "Код показан в чате.", en: "The code is in the chat.", uk: "Код показано в чаті.", sk: "Kód je v chate." }
    /// A block marked `text` (a draft to approve, a message's words): shown, not read.
    pub fn text_shown() { ru: "Текст показан в чате.", en: "The text is in the chat.", uk: "Текст показано в чаті.", sk: "Text je v chate." }
    pub fn table_shown() { ru: "Таблица показана в чате.", en: "The table is in the chat.", uk: "Таблицю показано в чаті.", sk: "Tabuľka je v chate." }
    /// Long inline code, read as this word.
    pub fn code() { ru: "код", en: "code", uk: "код", sk: "kód" }
    /// An address, read as this word.
    pub fn link() { ru: "ссылка", en: "link", uk: "посилання", sk: "odkaz" }
}

/// Markdown in, sentences out.
#[derive(Debug, Default, Clone)]
pub struct Chunker {
    /// Text not taken apart yet: the line still being written.
    raw: String,
    /// `raw` continues a line whose start was already taken.
    mid_line: bool,
    /// Inside a fenced code block: its fence.
    fence: Option<String>,
    in_table: bool,
    /// A whole line with a `|` in it, kept until the next line tells whether it heads a table written without the
    /// outer bars (`a | b` over `---|---`): read then, if it does not.
    held: Option<String>,
    /// The last thing said was «код показан» (several blocks in a row say it once).
    said_code: bool,
    /// Clean text of the sentence being gathered.
    sentence: String,
    /// Cut at clauses and a few words, not sentences ([`Chunker::clauses`]).
    fine: bool,
}

impl Chunker {
    /// A chunker that cuts at the first punctuation mark (`,` `;` `:` a dash between spaces, a sentence end) or after
    /// [`WORDS`] words, whichever comes first.
    pub fn clauses() -> Self {
        Self { fine: true, ..Self::default() }
    }

    /// Whole words gathered and not given yet ([`Chunker::clauses`]): what [`Chunker::take`] would give.
    pub fn waiting(&self) -> bool {
        self.fine && self.sentence.trim_end().contains(char::is_alphanumeric) && self.sentence.ends_with(' ')
    }

    /// The whole words gathered so far, given now though no clause ended ([`Chunker::clauses`]: the caller waited long
    /// enough); `None` when there are none.
    pub fn take(&mut self) -> Option<String> {
        if !self.waiting() {
            return None;
        }
        let words = std::mem::take(&mut self.sentence);
        Some(words.trim().to_string())
    }

    /// Takes the next piece of the answer; returns the sentences it completed.
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.raw.push_str(delta);
        while let Some(end) = self.raw.find('\n') {
            let line: String = self.raw.drain(..=end).collect();
            let mid = std::mem::take(&mut self.mid_line);
            self.line(line.trim_end_matches(['\n', '\r']), mid, &mut out);
        }
        // The line being written: what is surely plain text up to a sentence end goes now.
        if let Some(cut) = self.ready_prefix() {
            let part: String = self.raw.drain(..cut).collect();
            self.mid_line = true;
            self.inline(&part, &mut out);
            // The part ends with a space after its sentence end.
            self.end_line(&mut out);
        }
        out
    }

    /// The answer is complete: the rest.
    pub fn finish(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.raw.is_empty() {
            let rest = std::mem::take(&mut self.raw);
            let mid = std::mem::take(&mut self.mid_line);
            self.line(&rest, mid, &mut out);
        }
        if let Some(held) = self.held.take() {
            self.plain(&held, &mut out);
        }
        self.flush(&mut out);
        *self = Chunker { fine: self.fine, ..Chunker::default() };
        out
    }

    /// How much of the unfinished line can be read now: up to its last
    /// sentence end, when nothing there may still turn into markup.
    fn ready_prefix(&self) -> Option<usize> {
        if self.fence.is_some() || self.in_table || self.raw.is_empty() {
            return None;
        }
        let start = self.raw.trim_start();
        if self.held.is_some() || (!self.mid_line && (line_mark(start) || start.contains('|'))) {
            // A fence, a table, a heading or a list mark may be coming: wait for the line.
            return None;
        }
        // Finer: up to the last word written whole (a space after it).
        let cut = match self.fine {
            true => self.raw.rfind(char::is_whitespace).map(|at| at + self.raw[at..].chars().next().map_or(1, char::len_utf8))?,
            false => sentence_ends(&self.raw).into_iter().last()?,
        };
        let part = &self.raw[..cut];
        // Unclosed markup: the end of the sentence may be inside it (finer, also a single `*` of emphasis).
        let stars = if self.fine { part.matches('*').count() } else { part.matches("**").count() };
        let open = part.matches('`').count() % 2 == 1 || stars % 2 == 1
            || part.matches('[').count() > part.matches(']').count() || part.matches('(').count() > part.matches(')').count();
        (!open && part.contains(|c: char| !c.is_whitespace())).then_some(cut)
    }

    /// A whole line; `mid`: its start was already read.
    fn line(&mut self, line: &str, mid: bool, out: &mut Vec<String>) {
        let t = line.trim_start();
        if let Some(fence) = &self.fence {
            // A fence closes with as many of its marks or more: a shorter one inside is the block's own text.
            if !mid && t.starts_with(fence.as_str()) {
                self.fence = None;
            }
            return;
        }
        // The line kept before this one: a table's head if this is the row of dashes under it, else plain text.
        let head = self.held.take();
        if !mid && table_rule(t) {
            if !self.in_table {
                self.in_table = true;
                self.say_block(table_shown(), out);
            }
            return;
        }
        if let Some(head) = head {
            self.plain(&head, out);
        }
        if mid {
            self.inline(line, out);
            return self.end_line(out);
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            let marks = t.len() - t.trim_start_matches(&t[..1]).len();
            self.fence = Some(t[..marks].to_string());
            self.say_block(if prose_block(&t[marks..]) { text_shown() } else { code_shown() }, out);
            return;
        }
        if t.starts_with('|') || (self.in_table && t.contains('|')) {
            if !self.in_table {
                self.in_table = true;
                self.say_block(table_shown(), out);
            }
            return;
        }
        self.in_table = false;
        if t.contains('|') {
            self.held = Some(line.to_string());
            return;
        }
        self.plain(line, out);
    }

    /// A whole line that is no fence and no table's.
    fn plain(&mut self, line: &str, out: &mut Vec<String>) {
        let t = line.trim_start();
        if t.is_empty() {
            // A paragraph ends: its last words go even if short.
            return self.flush(out);
        }
        if t.chars().all(|c| matches!(c, '-' | '*' | '_' | ' ')) && t.chars().filter(|c| !c.is_whitespace()).count() >= 3 {
            return;
        }
        let (body, own) = block_mark(t);
        if own {
            // A heading or a list item is a sentence of its own.
            self.flush(out);
            let mut said = clean(body);
            if !said.is_empty() && !said.ends_with(['.', '!', '?', '…', ':', ';']) {
                said.push('.');
            }
            self.inline_clean(&said, out);
            self.flush(out);
        } else {
            self.inline(body, out);
            self.end_line(out);
        }
    }

    /// «Код показан в чате» (or «Текст…», [`prose_block`]) once for blocks in a row, after what was being said.
    fn say_block(&mut self, what: &str, out: &mut Vec<String>) {
        self.flush(out);
        if !self.said_code {
            out.push(what.to_string());
        }
        self.said_code = true;
    }

    /// Plain text of a line, or of a part of one.
    fn inline(&mut self, text: &str, out: &mut Vec<String>) {
        let said = clean(text);
        self.inline_clean(&said, out);
    }

    fn inline_clean(&mut self, said: &str, out: &mut Vec<String>) {
        if said.trim().is_empty() {
            return;
        }
        self.said_code = false;
        if !self.sentence.is_empty() && !self.sentence.ends_with(' ') {
            self.sentence.push(' ');
        }
        self.sentence.push_str(said.trim_start());
        self.take_sentences(out);
    }

    /// A line ended: its end is a word break, and a sentence end if it has one.
    fn end_line(&mut self, out: &mut Vec<String>) {
        if !self.sentence.is_empty() && !self.sentence.ends_with(' ') {
            self.sentence.push(' ');
        }
        self.take_sentences(out);
    }

    /// Sends the finished sentences of the gathered text; the rest waits.
    fn take_sentences(&mut self, out: &mut Vec<String>) {
        while self.fine {
            let Some(cut) = clause_end(&self.sentence) else { return };
            let rest = self.sentence.split_off(cut);
            let done = std::mem::replace(&mut self.sentence, rest.trim_start().to_string());
            if done.contains(char::is_alphanumeric) {
                out.push(done.trim().to_string());
            }
        }
        loop {
            let ends = sentence_ends(&self.sentence);
            let length = |e: usize| self.sentence[..e].trim().chars().count();
            let cut = match ends.iter().copied().find(|&e| length(e) >= MIN) {
                Some(cut) if length(cut) <= MAX => cut,
                _ if self.sentence.chars().count() > MAX => long_cut(&self.sentence),
                _ => return,
            };
            let rest = self.sentence.split_off(cut);
            let done = std::mem::replace(&mut self.sentence, rest.trim_start().to_string());
            out.push(done.trim().to_string());
        }
    }

    /// Everything gathered goes, short or not.
    fn flush(&mut self, out: &mut Vec<String>) {
        self.take_sentences(out);
        let rest = std::mem::take(&mut self.sentence);
        if rest.chars().any(char::is_alphanumeric) {
            out.push(rest.trim().to_string());
        }
    }
}

/// The row of dashes under a table's head, with or without the outer bars: `|---|:-:|`, `---|---`.
fn table_rule(t: &str) -> bool {
    t.contains('-') && t.contains('|') && t.chars().all(|c| matches!(c, '-' | ':' | '|' | ' ' | '\t'))
}

/// Words written short with a dot that ends no sentence («и т. д.», «см. ниже», «e.g. this»), without the dot.
const SHORT: [&str; 25] = [
    "т", "д", "п", "е", "др", "пр", "см", "напр", "стр", "рис", "г", "гг", "ул", "тыс", "млн", "і", "ін", "див",
    "napr", "atď", "tzv", "resp", "e.g", "i.e", "vs",
];

/// Whether the dot at `dot` of `text` is a short word's ([`SHORT`]) and what follows does not start a sentence:
/// a small letter or a digit, or nothing yet (the words may go on).
fn short_dot(text: &str, dot: usize, after: &str) -> bool {
    let before = &text[..dot];
    // The word before the dot, with the dots inside it («e.g»).
    let start = before.char_indices().rev().find(|(_, c)| !(c.is_alphabetic() || *c == '.')).map_or(0, |(i, c)| i + c.len_utf8());
    let next = after.trim_start().chars().next();
    SHORT.contains(&before[start..].to_lowercase().as_str()) && next.is_none_or(|c| c.is_lowercase() || c.is_ascii_digit())
}

/// Byte offsets just after each sentence end in `text` (the punctuation
/// and the space after it): `.`, `!`, `?` or `…` followed by a space.
/// A short word's dot ([`short_dot`]) is not one.
fn sentence_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?' | '…') {
            // A run of them ends once.
            let mut alone = c == '.';
            while let Some(&(_, n)) = chars.peek() {
                if matches!(n, '.' | '!' | '?' | '…' | '"' | '»' | ')') {
                    alone = false;
                    chars.next();
                } else {
                    break;
                }
            }
            if let Some(&(j, n)) = chars.peek() {
                if n.is_whitespace() && !(alone && short_dot(text, i, &text[j..])) {
                    ends.push(j + n.len_utf8());
                }
            }
        }
    }
    ends
}

/// Where the first clause of `text` ends ([`Chunker::clauses`]): after the space that follows its first punctuation
/// mark (a sentence end, `,` `;` `:`, a dash standing between spaces) or its [`WORDS`]-th word, whichever comes first;
/// `None` while neither is there (the words may go on).
fn clause_end(text: &str) -> Option<usize> {
    let mut words = 0;
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                start = None;
                let token = &text[s..i];
                let end = i + c.len_utf8();
                if token.chars().all(|c| matches!(c, '—' | '–' | '-')) {
                    if words > 0 {
                        return Some(end);
                    }
                    continue;
                }
                words += 1;
                let mark = token.trim_end_matches(['"', '»', ')', '\'']).ends_with(['.', '!', '?', '…', ',', ';', ':']);
                if mark {
                    return Some(end);
                }
                if words >= WORDS {
                    // A dash right after goes with these words, not at the start of the next.
                    let dash = ["— ", "– ", "- "].iter().find(|d| text[end..].starts_with(*d)).map_or(0, |d| d.len());
                    return Some(end + dash);
                }
            }
            _ => {}
        }
    }
    None
}

/// Where to cut a sentence longer than [`MAX`]: after the last comma, dash,
/// colon or semicolon before it, else the last space.
fn long_cut(text: &str) -> usize {
    let mut limit = MAX.min(text.len());
    while !text.is_char_boundary(limit) {
        limit -= 1;
    }
    let head = &text[..limit];
    for mark in [", ", " — ", " – ", ": ", "; "] {
        if let Some(at) = head.rfind(mark).filter(|&at| at > MIN) {
            return at + mark.len();
        }
    }
    head.rfind(' ').filter(|&at| at > 0).map_or(limit, |at| at + 1)
}

/// A line's block mark: the text after `#`, `-`, `1.` or `>`, and whether
/// it makes the line a sentence of its own (a heading or a list item).
/// Whether the line beginning `start` is, or may yet turn out to be, one
/// whose mark takes the whole line: a fence, a table, a heading, a quote,
/// a list item or a rule. «**Итог:** …», «3 задачи готовы…» or «`cargo`
/// прошёл…» are plain sentences and are read as they come.
fn line_mark(start: &str) -> bool {
    let mut chars = start.chars();
    let Some(first) = chars.next() else { return true };
    let second = chars.next();
    match first {
        '|' | '#' | '>' => true,
        '`' | '~' => second.is_none_or(|c| c == first) && chars.next().is_none_or(|c| c == first),
        // «**» is emphasis; a mark alone, before a space or another of it, is a list item or a rule.
        '*' => second.is_none_or(|c| c == ' ') || (second == Some('*') && chars.next().is_none_or(|c| c == '*' || c == ' ')),
        '-' | '+' => second.is_none_or(|c| c == ' ' || c == first),
        c if c.is_ascii_digit() => {
            let digits = start.chars().take_while(char::is_ascii_digit).count();
            let after = &start[digits..];
            digits < 4 && (after.is_empty() || after == "." || after == ")" || after.starts_with(". ") || after.starts_with(") "))
        }
        _ => false,
    }
}

fn block_mark(line: &str) -> (&str, bool) {
    let t = line.trim_start();
    let quote = t.strip_prefix('>').map(str::trim_start);
    let t = quote.unwrap_or(t);
    if let Some(rest) = t.strip_prefix('#') {
        return (rest.trim_start_matches('#').trim_start(), true);
    }
    for mark in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(mark) {
            let rest = rest.strip_prefix("[ ] ").or_else(|| rest.strip_prefix("[x] ")).unwrap_or(rest);
            return (rest, true);
        }
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits < 4 {
        if let Some(rest) = t[digits..].strip_prefix(". ").or_else(|| t[digits..].strip_prefix(") ")) {
            return (rest, true);
        }
    }
    (t, false)
}

/// Inline markdown read as plain text: links by their text, addresses as
/// «ссылка», short code as it is, long code not at all, emphasis gone.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // Code: short reads, long does not.
        if c == '`' {
            let ticks = rest.chars().take_while(|&c| c == '`').count();
            let fence = &rest[..ticks];
            if let Some(end) = rest[ticks..].find(fence) {
                let code = rest[ticks..ticks + end].trim();
                if code.chars().count() <= SHORT_CODE {
                    out.push_str(code);
                } else {
                    out.push_str(self::code());
                }
                rest = &rest[ticks + end + ticks..];
                continue;
            }
            rest = &rest[ticks..];
            continue;
        }
        // Links and pictures: [text](address) reads as the text.
        if c == '[' || (c == '!' && rest[1..].starts_with('[')) {
            let open = if c == '!' { 2 } else { 1 };
            if let Some(close) = rest[open..].find("](") {
                let label_end = open + close;
                if let Some(paren) = rest[label_end + 2..].find(')') {
                    if c == '[' {
                        out.push_str(&rest[open..label_end]);
                    }
                    rest = &rest[label_end + 2 + paren + 1..];
                    continue;
                }
            }
        }
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            // A sentence end right after the address stays.
            let addr = rest[..end].trim_end_matches(['.', ',', ')', '!', '?', ';', ':']);
            out.push_str(link());
            rest = &rest[addr.len()..];
            continue;
        }
        // Emphasis marks, strikethrough, HTML tags.
        if rest.starts_with("**") || rest.starts_with("__") || rest.starts_with("~~") {
            rest = &rest[2..];
            continue;
        }
        if c == '*' {
            rest = &rest[1..];
            continue;
        }
        if c == '_' {
            // snake_case keeps its underscore (read as a word joint); emphasis loses it.
            let before = out.chars().last().is_some_and(char::is_alphanumeric);
            let after = rest[1..].chars().next().is_some_and(char::is_alphanumeric);
            if !(before && after) {
                rest = &rest[1..];
                continue;
            }
        }
        if c == '<' {
            if let Some(end) = rest.find('>').filter(|&e| e < 40 && rest[1..e].chars().all(|c| c.is_ascii_alphanumeric() || c == '/' || c == ' ')) {
                out.push(' ');
                rest = &rest[end + 1..];
                continue;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    // Spaces as one.
    let mut tidy = String::with_capacity(out.len());
    for word in out.split_whitespace() {
        if !tidy.is_empty() {
            tidy.push(' ');
        }
        tidy.push_str(word);
    }
    if out.starts_with(char::is_whitespace) && !tidy.is_empty() {
        tidy.insert(0, ' ');
    }
    tidy
}

/// All of `markdown` as it would be read, sentence by sentence.
pub fn speakable(markdown: &str) -> Vec<String> {
    let mut c = Chunker::default();
    let mut out = c.push(markdown);
    out.extend(c.finish());
    out
}

/// A fence whose info string marks prose, not code: a draft of a message
/// or a post put on screen for the user to approve (`nova-agentd`'s rule on
/// speaking for the user) is «текст», not «код».
fn prose_block(info: &str) -> bool {
    let lang = info.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    matches!(lang.as_str(), "text" | "txt" | "plain" | "plaintext" | "markdown" | "md")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{with, Lang};

    /// The answers below are Russian, and so are the words said for
    /// what is not read: said in Russian whatever the process speaks.
    fn ru<R>(f: impl FnOnce() -> R) -> R {
        with(Lang::Ru, f)
    }

    #[test]
    fn code_blocks_and_tables_are_not_read() {
        ru(|| {
            let answer = "Готово, вот скрипт:\n```bash\nfor f in *.log; do\n  gzip \"$f\"\ndone\n```\n```\nещё код\n```\nЗапустите его из папки с журналами.\n\n| файл | размер |\n|---|---|\n| a | 1 |\n\nВсё.";
            assert_eq!(
                speakable(answer),
                ["Готово, вот скрипт:", code_shown(), "Запустите его из папки с журналами.", table_shown(), "Всё."]
            );
        })
    }

    /// Fed `deltas` one by one, what a chunker gives after each, and at the end.
    fn fed(mut c: Chunker, deltas: &[&str]) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = deltas.iter().map(|d| c.push(d)).collect();
        out.push(c.finish());
        out
    }

    #[test]
    fn clauses_go_at_the_first_mark_or_after_a_few_words_and_say_the_same_text() {
        ru(|| {
            let deltas = ["Да, ", "две задачи ждут **ва", "шего** ответа с самого утра", " — обе срочные. ", "Первая про сборку."];
            let fine = fed(Chunker::clauses(), &deltas);
            assert_eq!(fine[0], ["Да,"], "the first comma: heard at once");
            assert_eq!(fine[1], Vec::<String>::new(), "emphasis still open: nothing of it yet");
            assert_eq!(fine[2], ["две задачи ждут вашего"], "four words");
            assert_eq!(fine[3], ["ответа с самого утра —", "обе срочные."]);
            let words = |v: &[Vec<String>]| v.concat().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(words(&fine), words(&fed(Chunker::default(), &deltas)), "the same words as sentence by sentence");
            assert_eq!(fed(Chunker::clauses(), &["Готово"]), [vec![], vec!["Готово".to_string()]], "a last word goes at the end");
        })
    }

    #[test]
    fn a_clause_chunker_gives_up_its_whole_words_when_asked() {
        let mut c = Chunker::clauses();
        assert!(c.push("Две задачи жд").is_empty());
        assert!(c.waiting());
        assert_eq!(c.take().as_deref(), Some("Две задачи"), "whole words only");
        assert!(!c.waiting() && c.take().is_none());
        assert_eq!(c.push("ут ответа сегодня. "), ["ждут ответа сегодня."]);
        let mut s = Chunker::default();
        s.push("Две задачи ");
        assert!(!s.waiting() && s.take().is_none(), "sentence by sentence never gives part of one");
    }

    #[test]
    fn markup_goes_and_links_read_as_their_text() {
        ru(|| {
            assert_eq!(clean("**Важно:** откройте [настройки](https://example.com/s) и `cargo test`."), "Важно: откройте настройки и cargo test.");
            assert_eq!(clean("Подробности на https://docs.rs/tokio, там всё."), "Подробности на ссылка, там всё.");
            assert_eq!(clean("Функция `fn very_long_function_name(argument: &mut Something) -> Result<(), Error>` падает"), "Функция код падает");
            assert_eq!(clean("Переменная snake_case и _курсив_ и ~~зачёркнуто~~ и ![схема](a.png)"), "Переменная snake_case и курсив и зачёркнуто и");
            assert_eq!(clean("строка<br>следующая"), "строка следующая");
            let read = speakable("# Итоги\n\n- Первый пункт\n- [x] Второй пункт!\n1. Третий\n> Цитата здесь\n---\nКонец");
            assert_eq!(read, ["Итоги.", "Первый пункт.", "Второй пункт!", "Третий.", "Цитата здесь Конец"]);
        })
    }

    #[test]
    fn sentences_go_as_soon_as_they_end_while_the_answer_streams() {
        ru(|| {
            let mut c = Chunker::default();
            assert!(c.push("Сейчас посмотрю, что").is_empty());
            assert!(c.push(" занимает место на диске. Нач").len() == 1, "the first sentence goes at once");
            assert_eq!(c.push("инаю с домашней папки.\n"), ["Начинаю с домашней папки."]);
            // A fence split across pieces is still a fence.
            assert!(c.push("``").is_empty());
            assert_eq!(c.push("`sh\ndu -sh ~/*\n``"), [code_shown()]);
            assert!(c.push("`\nБольше всего весит ~/Videos. Удалить?").len() == 1);
            assert_eq!(c.finish(), ["Удалить?"]);
        })
    }

    /// Review 13.11: an answer whose first line began with emphasis, a
    /// number or inline code waited for the end of its paragraph.
    #[test]
    fn a_line_that_only_starts_like_markup_is_read_as_it_comes() {
        ru(|| {
            for (start, rest) in [("**Короче:** сборка прошла", "**Короче:** сборка прошла без ошибок. Сейчас"), ("3 задачи", "3 задачи готовы, а четвёртая ещё идёт. Жду"), ("`cargo", "`cargo test` прошёл весь, без единой ошибки. Ещё")] {
                let mut c = Chunker::default();
                assert!(c.push(start).is_empty(), "{start}");
                assert_eq!(c.push(&rest[start.len()..]).len(), 1, "the first sentence goes at once: {rest}");
            }
            // A list, a heading, a fence or a rule still waits for its line.
            for line in ["1. Первый пункт готов. Второй", "- Пункт готов полностью. Ещё", "## Итог работы за день. Ещё", "**", "```"] {
                assert!(Chunker::default().push(line).is_empty(), "{line}");
            }
        })
    }

    #[test]
    fn short_sentences_wait_and_long_ones_are_cut() {
        ru(|| {
            assert_eq!(speakable("Да. Нет. Сделано, проверьте результат. Ок."), ["Да. Нет. Сделано, проверьте результат.", "Ок."]);
            let long = format!("{}, {}.", "слово ".repeat(30).trim(), "ещё ".repeat(30).trim());
            let read = speakable(&long);
            assert!(read.len() >= 2 && read.iter().all(|s| s.chars().count() <= MAX), "{read:?}");
            assert_eq!(read.join(" ").split_whitespace().count(), long.split_whitespace().count(), "no word lost");
            // Numbers and file names are no sentence ends.
            assert_eq!(speakable("Версия 3.5 лежит в main.rs и работает."), ["Версия 3.5 лежит в main.rs и работает."]);
        })
    }

    #[test]
    fn unclosed_markup_waits_for_its_end() {
        ru(|| {
            let mut c = Chunker::default();
            assert!(c.push("Выполните `echo Привет. Как дела` в терминале").is_empty(), "the dot is inside code");
            assert_eq!(c.push(". Готово ли? "), ["Выполните echo Привет. Как дела в терминале."]);
            assert_eq!(c.finish(), ["Готово ли?"]);
            // An unclosed code block at the end reads nothing more.
            assert_eq!(speakable("Смотрите:\n```\nкод без конца"), ["Смотрите:", code_shown()]);
            assert_eq!(speakable("Черновик ответа:\n```text\nДобрый день!\n```\nОтправить?"), ["Черновик ответа:", text_shown(), "Отправить?"]);
            assert_eq!(speakable("```Markdown\n# Пост\n```"), [text_shown()]);
            assert_eq!(speakable("```sh\nls\n```"), [code_shown()]);
        })
    }

    #[test]
    fn a_short_words_dot_ends_no_sentence() {
        // #2278: «т. д.» once cut the sentence in two.
        with(Lang::Ru, || {
            assert_eq!(speakable("Сначала проверим журналы, конфиги и т. д. перед запуском."), ["Сначала проверим журналы, конфиги и т. д. перед запуском."]);
            assert_eq!(speakable("Подробности см. ниже, в разделе про сборку. Потом запустим тесты ещё раз."), ["Подробности см. ниже, в разделе про сборку.", "Потом запустим тесты ещё раз."]);
            assert_eq!(speakable("Проверил журналы, конфиги и т. д. Теперь можно запускать сборку."), ["Проверил журналы, конфиги и т. д.", "Теперь можно запускать сборку."], "a capital after it starts a sentence");
            assert_eq!(speakable("Это был самый трудный год. дальше будет проще, обещаю вам."), ["Это был самый трудный год.", "дальше будет проще, обещаю вам."], "«год» is no short word");
        });
    }

    #[test]
    fn a_longer_fence_holds_a_shorter_one() {
        // #2279: the inner block's code was read aloud.
        with(Lang::Ru, || {
            assert_eq!(speakable("Пример:\n````md\n```sh\nls -la\n```\n````\nГотово."), ["Пример:", text_shown(), "Готово."]);
            assert_eq!(speakable("Так:\n```sh\nls\n````\nГотово."), ["Так:", code_shown(), "Готово."], "more marks close it too");
        });
    }

    #[test]
    fn a_table_without_outer_bars_is_not_read() {
        // #2279.
        with(Lang::Ru, || {
            assert_eq!(speakable("Вот размеры:\n\nфайл | размер\n---|---\na.log | 1\n\nВсё."), ["Вот размеры:", table_shown(), "Всё."]);
            assert_eq!(speakable("Выбор a | b здесь не таблица.\nДальше обычный текст идёт."), ["Выбор a | b здесь не таблица.", "Дальше обычный текст идёт."], "a bar in a sentence is read");
            assert_eq!(speakable("Последняя строка с a | b"), ["Последняя строка с a | b"], "and at the answer's end");
        });
    }
}

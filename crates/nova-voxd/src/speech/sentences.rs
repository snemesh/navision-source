// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading through a REST API that wants whole text: the text is read
//! sentence by sentence, so the first one is heard while the rest is still
//! being made (or still being written — an answer as it streams). The next
//! piece is asked for while the current one plays; their raw audio follows
//! each other in order. [`Splitter`] decides where pieces end: the first
//! at its first sentence, later ones once they are long enough to read
//! naturally, all at most [`MAX_PIECE`] characters.

use super::{Audio, Feed, Pcm};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::Instant};

/// Makes the audio of one piece of text (raw, in the stream's format).
pub type Piece = Arc<dyn Fn(&str) -> Audio + Send + Sync>;

/// A piece after the first waits for this many characters, at a sentence's end.
const ENOUGH: usize = 120;
/// No piece is longer.
pub const MAX_PIECE: usize = 1000;
/// Text of a stream that pauses this long is read as it is.
pub const GAP: Duration = Duration::from_millis(1200);
/// Pieces being made at once: the one heard and the next.
const AHEAD: usize = 2;

/// Text in, pieces out.
#[derive(Debug, Default)]
pub struct Splitter {
    text: String,
    /// A piece went out: the next ones wait for [`ENOUGH`].
    started: bool,
}

impl Splitter {
    pub fn push(&mut self, text: &str) {
        self.text.push_str(text);
    }

    /// The next piece ready to read; with `all`, the rest too.
    pub fn next(&mut self, all: bool) -> Option<String> {
        let want = if self.started { ENOUGH } else { 1 };
        let ends = sentence_ends(&self.text);
        let cut = ends.iter().copied().filter(|&e| self.text[..e].chars().count() <= MAX_PIECE).find(|&e| self.text[..e].trim().chars().count() >= want);
        let cut = match cut {
            Some(at) => Some(at),
            // Too long without a sentence's end: at a space before the limit.
            None if self.text.chars().count() > MAX_PIECE => {
                let limit = self.text.char_indices().nth(MAX_PIECE).map_or(self.text.len(), |(i, _)| i);
                Some(self.text[..limit].rfind(char::is_whitespace).filter(|&i| i > 0).unwrap_or(limit))
            }
            None if all && !self.text.trim().is_empty() => Some(self.text.len()),
            None => None,
        };
        let at = cut?;
        let piece: String = self.text.drain(..at).collect();
        let piece = piece.trim().to_string();
        if piece.is_empty() {
            return self.next(all);
        }
        self.started = true;
        Some(piece)
    }
}

/// Where sentences of `text` end: after `.`, `!`, `?` or `…` (and closing
/// quotes or brackets) before a space, and at line breaks.
fn sentence_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '\n' {
            ends.push(i + 1);
            continue;
        }
        if matches!(c, '.' | '!' | '?' | '…' | '。' | '！' | '？') {
            let mut end = i + c.len_utf8();
            while let Some(&(j, q)) = chars.peek() {
                if matches!(q, '.' | '!' | '?' | '…' | '»' | '"' | ')' | '”' | '\'') {
                    end = j + q.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            if chars.peek().is_some_and(|&(_, n)| n.is_whitespace()) || matches!(c, '。' | '！' | '？') {
                ends.push(end);
            }
        }
    }
    ends
}

/// `text` in parts of at most `max` characters, each cut after the last
/// sentence's end that fits (with the spaces after it that fit), else after
/// a space, else at a character. Nothing is trimmed or dropped: the parts
/// joined are `text`.
pub fn parts(text: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let Some((limit, _)) = rest.char_indices().nth(max.max(1)) else {
            out.push(rest);
            break;
        };
        // Ends looked for in all of it: one right at the limit needs the space after it.
        let sentence = sentence_ends(rest).into_iter().rfind(|&e| e > 0 && e <= limit).map(|e| {
            let spaces: usize = rest[e..limit].chars().take_while(|c| c.is_whitespace()).map(char::len_utf8).sum();
            e + spaces
        });
        let space = || rest[..limit].rfind(char::is_whitespace).map(|i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
        let at = sentence.or_else(space).filter(|&i| i > 0).unwrap_or(limit);
        out.push(&rest[..at]);
        rest = &rest[at..];
    }
    out
}

/// Reads `text` whole, piece by piece.
pub fn whole(text: &str, piece: Piece, pcm: Pcm) -> Audio {
    let mut splitter = Splitter::default();
    splitter.push(text);
    let mut pieces = VecDeque::new();
    while let Some(p) = splitter.next(true) {
        pieces.push_back(p);
    }
    Audio::spawn(pcm, move |tx| run(pieces, None, piece, tx))
}

/// Reads text as it comes through the feed returned.
pub fn stream(piece: Piece, pcm: Pcm) -> (Feed, Audio) {
    let (feed, text) = mpsc::unbounded_channel();
    (feed, Audio::spawn(pcm, move |tx| run(VecDeque::new(), Some(text), piece, tx)))
}

/// Asks for pieces as they are ready, at most [`AHEAD`] at once, and
/// passes their audio on in order.
async fn run(mut ready: VecDeque<String>, mut text: Option<mpsc::UnboundedReceiver<String>>, piece: Piece, tx: mpsc::Sender<Result<Vec<u8>, String>>) {
    let mut splitter = Splitter::default();
    let mut making: VecDeque<Audio> = VecDeque::new();
    let mut gap: Option<Instant> = None;
    loop {
        while making.len() < AHEAD {
            let Some(next) = ready.pop_front() else { break };
            making.push_back(piece(&next));
        }
        if making.is_empty() && ready.is_empty() && text.is_none() {
            return;
        }
        tokio::select! {
            more = async { text.as_mut().expect("guarded").recv().await }, if text.is_some() => match more {
                Some(more) => {
                    splitter.push(&more);
                    while let Some(p) = splitter.next(false) {
                        ready.push_back(p);
                    }
                    gap = Some(Instant::now() + GAP);
                }
                None => {
                    text = None;
                    gap = None;
                    while let Some(p) = splitter.next(true) {
                        ready.push_back(p);
                    }
                }
            },
            () = tokio::time::sleep_until(gap.unwrap_or_else(Instant::now)), if gap.is_some() => {
                // The text paused: what came is read as it is.
                gap = None;
                while let Some(p) = splitter.next(true) {
                    ready.push_back(p);
                }
            }
            chunk = async { making.front_mut().expect("guarded").chunks.recv().await }, if !making.is_empty() => match chunk {
                Some(Ok(bytes)) => {
                    if tx.send(Ok(bytes)).await.is_err() {
                        return;
                    }
                }
                Some(Err(why)) => {
                    let _ = tx.send(Err(why)).await;
                    return;
                }
                None => {
                    making.pop_front();
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn all(text: &str) -> Vec<String> {
        let mut s = Splitter::default();
        s.push(text);
        std::iter::from_fn(|| s.next(true)).collect()
    }

    #[test]
    fn the_first_sentence_goes_alone_and_later_ones_gather() {
        let pieces = all("Готово. Файл сохранён в папке «Документы». Открыть его? Скажите «да», и я открою.");
        assert_eq!(pieces[0], "Готово.", "heard as soon as it is made");
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!(pieces[1].starts_with("Файл") && pieces[1].ends_with("открою."));
        assert_eq!(all("Без точки в конце"), ["Без точки в конце"]);
        assert_eq!(all("Версия 2.5 вышла. Да."), ["Версия 2.5 вышла.", "Да."], "a point inside a number is not an end");
        assert_eq!(all("«Привет!» — сказал он.\nВторая строка"), ["«Привет!»", "— сказал он.\nВторая строка"]);
        assert!(all("   ").is_empty());
    }

    #[test]
    fn long_text_is_cut_at_spaces_and_nothing_is_lost() {
        let long = "слово ".repeat(400);
        let pieces = all(&long);
        assert!(pieces.iter().all(|p| p.chars().count() <= MAX_PIECE), "{:?}", pieces.iter().map(|p| p.chars().count()).collect::<Vec<_>>());
        assert_eq!(pieces.join(" ").split_whitespace().count(), 400);
        // Streaming: an unfinished sentence waits, a finished one goes.
        let mut s = Splitter::default();
        s.push("Сейчас посмотрю");
        assert_eq!(s.next(false), None);
        s.push(". Нашёл три файла");
        assert_eq!(s.next(false).as_deref(), Some("Сейчас посмотрю."));
        assert_eq!(s.next(false), None, "the rest waits for its end or for enough");
        assert_eq!(s.next(true).as_deref(), Some("Нашёл три файла"));
    }

    #[test]
    fn parts_end_at_sentences_then_spaces_and_keep_every_byte() {
        let text = "Раз два. Три четыре пять. Шесть.";
        assert_eq!(parts(text, 20), ["Раз два. ", "Три четыре пять. ", "Шесть."]);
        assert_eq!(parts(text, 100), [text]);
        // No sentence's end fits: after a space; no space: at a character.
        assert_eq!(parts("один два три", 9), ["один два ", "три"]);
        assert_eq!(parts("ааааа", 2), ["аа", "аа", "а"]);
        // An end right at the limit counts.
        assert_eq!(parts("Да. Нет.", 3)[0], "Да.");
        assert_eq!(parts("Да. Нет.", 4), ["Да. ", "Нет."]);
        let long: String = (0..500).map(|i| format!("Фраза {i}! ")).collect();
        let cut = parts(&long, 300);
        assert_eq!(cut.concat(), long);
        assert!(cut.iter().all(|p| p.chars().count() <= 300 && p.trim_end().ends_with('!')));
        assert!(parts("", 10).is_empty());
    }

    const PCM: Pcm = Pcm { rate: 24_000, channels: 1 };

    /// Each piece "sounds" as its own bytes; records what was asked.
    fn echo(asked: Arc<Mutex<Vec<String>>>) -> Piece {
        Arc::new(move |text: &str| {
            asked.lock().unwrap().push(text.to_string());
            let bytes = text.as_bytes().to_vec();
            let fail = text.contains("сбой");
            Audio::spawn(PCM, move |tx| async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                let _ = tx.send(if fail { Err("сбой".into()) } else { Ok(bytes) }).await;
            })
        })
    }

    async fn heard(mut audio: Audio) -> Result<String, String> {
        let mut all = Vec::new();
        while let Some(chunk) = audio.chunks.recv().await {
            all.extend(chunk?);
        }
        Ok(String::from_utf8(all).unwrap())
    }

    #[test]
    fn pieces_play_in_order_whole_or_streamed_and_an_error_ends_it() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let text = format!("Раз. {} Три.", "два ".repeat(40));
            assert_eq!(heard(whole(&text, echo(asked.clone()), PCM)).await.unwrap(), format!("Раз.{}", text.strip_prefix("Раз. ").unwrap().trim()));
            assert_eq!(asked.lock().unwrap().len(), 2);

            let asked = Arc::new(Mutex::new(Vec::new()));
            let (feed, audio) = stream(echo(asked.clone()), PCM);
            feed.send("Сейчас".into()).unwrap();
            feed.send(" посмотрю. И ещё".into()).unwrap();
            feed.send(" кое-что".into()).unwrap();
            drop(feed);
            assert_eq!(heard(audio).await.unwrap(), "Сейчас посмотрю.И ещё кое-что");
            assert_eq!(*asked.lock().unwrap(), ["Сейчас посмотрю.", "И ещё кое-что"]);

            let failed = whole("Раз. Тут сбой и всё.", echo(Arc::default()), PCM);
            assert_eq!(heard(failed).await, Err("сбой".into()));
        });
    }

    #[test]
    fn a_stream_that_pauses_reads_what_came() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
        rt.block_on(async {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let (feed, mut audio) = stream(echo(asked.clone()), PCM);
            feed.send("Думаю".into()).unwrap();
            let first = tokio::time::timeout(GAP * 3, audio.chunks.recv()).await.expect("read after the gap");
            assert_eq!(first.unwrap().unwrap(), b"\xd0\x94\xd1\x83\xd0\xbc\xd0\xb0\xd1\x8e");
            drop(feed);
        });
    }
}

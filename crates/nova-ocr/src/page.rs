// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What was read: words with their boxes and lines, and the text they
//! make — words of a line by spaces, lines by line breaks, blocks of text
//! apart by an empty line. Lines are found by where the words are, so two
//! readings of one picture make one page ([`Page::merge`]).

/// A word and where it is, in the picture's pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    /// x, y, width, height.
    pub rect: (f32, f32, f32, f32),
    /// How sure the engine is, 0–100.
    pub confidence: f32,
    /// The block, paragraph and line it is on: the engine's, until
    /// [`Page::laid_out`] finds them by where the words are.
    pub line: (u32, u32, u32),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub words: Vec<Word>,
}

/// Words the engine is less sure of than this are left out: on screenshots
/// they are icons and lines read as letters.
pub const SURE: f32 = 55.0;

impl Page {
    /// The text, line by line; blocks apart by an empty line.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut last: Option<(u32, u32, u32)> = None;
        for w in &self.words {
            match last {
                Some(l) if l == w.line => out.push(' '),
                Some(l) if l.0 == w.line.0 => out.push('\n'),
                Some(_) => out.push_str("\n\n"),
                None => {}
            }
            out.push_str(&w.text);
            last = Some(w.line);
        }
        out
    }

    /// How many lines of text there are.
    pub fn lines(&self) -> usize {
        let mut lines: Vec<(u32, u32, u32)> = self.words.iter().map(|w| w.line).collect();
        lines.dedup();
        lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The words of `self`, and those of `other` where `self` has none
    /// (two readings of one picture), laid out anew.
    pub fn merge(self, other: Page) -> Page {
        let mut words = self.words;
        let fresh: Vec<Word> = other.words.into_iter().filter(|w| !words.iter().any(|o| overlap(o.rect, w.rect) > 0.3)).collect();
        words.extend(fresh);
        Page { words }.laid_out()
    }

    /// Lines by where the words are: a word is on a line when its middle
    /// is within the line's height; a line further below the one before
    /// than its own height starts a new block. Words go left to right.
    pub fn laid_out(self) -> Page {
        let mut words = self.words;
        words.sort_by(|a, b| (a.rect.1 + a.rect.3 / 2.0).total_cmp(&(b.rect.1 + b.rect.3 / 2.0)));
        let mut lines: Vec<Vec<Word>> = Vec::new();
        for w in words {
            let mid = w.rect.1 + w.rect.3 / 2.0;
            match lines.last_mut() {
                Some(line) if line.iter().any(|o| mid >= o.rect.1 && mid <= o.rect.1 + o.rect.3) => line.push(w),
                _ => lines.push(vec![w]),
            }
        }
        let (mut out, mut block, mut last_bottom): (Vec<Word>, u32, Option<f32>) = (Vec::new(), 0, None);
        for (i, mut line) in lines.into_iter().enumerate() {
            line.sort_by(|a, b| a.rect.0.total_cmp(&b.rect.0));
            let top = line.iter().map(|w| w.rect.1).fold(f32::INFINITY, f32::min);
            let bottom = line.iter().map(|w| w.rect.1 + w.rect.3).fold(0.0, f32::max);
            if last_bottom.is_some_and(|b| top - b > bottom - top) {
                block += 1;
            }
            last_bottom = Some(bottom);
            out.extend(line.into_iter().map(|w| Word { line: (block, 0, i as u32), ..w }));
        }
        Page { words: out }
    }

    /// Everything in picture pixels divided by `k` (read from a picture `k`
    /// times larger).
    pub fn scaled(mut self, k: f32) -> Page {
        for w in &mut self.words {
            let (x, y, ww, h) = w.rect;
            w.rect = (x / k, y / k, ww / k, h / k);
        }
        self
    }

    /// Tesseract's `tsv`: one row a word (level 5) with its block,
    /// paragraph, line, box, confidence and text. Left out, as icons read
    /// as text: words it is not sure of, words of no letter or digit (`@`,
    /// `---`), lines of a single character, and a single character far
    /// from the other words of its line (a window's button).
    pub fn from_tsv(tsv: &str) -> Page {
        let words: Vec<Word> = tsv
            .lines()
            .skip(1)
            .filter_map(|row| {
                let c: Vec<&str> = row.splitn(12, '\t').collect();
                if c.len() < 12 || c[0] != "5" {
                    return None;
                }
                let n = |i: usize| c[i].trim().parse::<f32>().ok();
                let text = c[11].trim();
                let confidence = n(10)?;
                if confidence < SURE || !text.chars().any(char::is_alphanumeric) {
                    return None;
                }
                Some(Word { text: text.to_owned(), rect: (n(6)?, n(7)?, n(8)?, n(9)?), confidence, line: (n(2)? as u32, n(3)? as u32, n(4)? as u32) })
            })
            .collect();
        let size = |line: (u32, u32, u32)| words.iter().filter(|w| w.line == line).map(|w| w.text.chars().filter(|c| c.is_alphanumeric()).count()).sum::<usize>();
        let alone = |w: &Word| {
            let (x, _, ww, h) = w.rect;
            w.text.chars().filter(|c| c.is_alphanumeric()).count() == 1
                && words.iter().filter(|o| o.line == w.line && !std::ptr::eq(*o, w)).all(|o| {
                    let gap = (o.rect.0 - (x + ww)).max(x - (o.rect.0 + o.rect.2));
                    gap > 3.0 * h.max(o.rect.3)
                })
        };
        let words = words.iter().filter(|w| size(w.line) > 1 && !alone(w)).cloned().collect();
        Page { words }
    }
}

/// How much of two boxes' smaller one they share, 0–1.
fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> f32 {
    let w = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
    let h = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / (a.2 * a.3).min(b.2 * b.3).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TSV: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext
1\t1\t0\t0\t0\t0\t0\t0\t800\t600\t-1\t
5\t1\t1\t1\t1\t1\t10\t10\t80\t20\t96.5\tКнопка
5\t1\t1\t1\t1\t2\t95\t10\t70\t20\t91.0\tсъехала
5\t1\t1\t1\t2\t1\t10\t40\t60\t20\t88.0\tвправо
5\t1\t1\t1\t2\t2\t80\t40\t20\t20\t12.0\t@©
5\t1\t2\t1\t1\t1\t10\t200\t50\t20\t90.0\tSave
5\t1\t3\t1\t1\t1\t10\t300\t50\t20\t5.0\too
5\t1\t4\t1\t1\t1\t10\t400\t30\t30\t86.0\t@
5\t1\t4\t1\t1\t2\t50\t400\t30\t9\t90.0\t---
5\t1\t5\t1\t1\t1\t10\t500\t9\t9\t81.0\tо
5\t1\t6\t1\t1\t1\t10\t600\t60\t10\t93.0\tРазметка
5\t1\t6\t1\t1\t2\t879\t600\t8\t8\t81.0\tо
5\t1\t7\t1\t1\t1\t10\t700\t9\t10\t95.0\tя
5\t1\t7\t1\t1\t2\t24\t700\t40\t10\t95.0\tтут
";

    #[test]
    fn words_make_lines_and_blocks_and_noise_is_left_out() {
        let p = Page::from_tsv(TSV);
        assert_eq!(p.text(), "Кнопка съехала\nвправо\n\nSave\n\nРазметка\n\nя тут", "icons out, a short word beside others kept");
        assert_eq!(p.lines(), 5);
        assert_eq!(p.words[1].rect, (95.0, 10.0, 70.0, 20.0));
        let half = p.scaled(2.0);
        assert_eq!(half.words[1].rect, (47.5, 5.0, 35.0, 10.0));
        assert!(Page::from_tsv("level\n").is_empty());
    }

    fn w(text: &str, x: f32, y: f32) -> Word {
        Word { text: text.into(), rect: (x, y, 40.0, 20.0), confidence: 90.0, line: (9, 9, 9) }
    }

    #[test]
    fn two_readings_make_one_page_laid_out_by_where_the_words_are() {
        let colour = Page { words: vec![w("Выделите", 10.0, 10.0), w("область", 60.0, 12.0), w("Esc", 10.0, 100.0)] };
        let grey = Page { words: vec![w("Выделите", 11.0, 10.0), w("Выноска", 10.0, 36.0), w("отмена", 60.0, 100.0)] };
        let p = colour.merge(grey);
        assert_eq!(p.words.len(), 5, "the word both read is there once");
        assert_eq!(p.text(), "Выделите область\nВыноска\n\nEsc отмена", "lines by height, a block after a gap");
        assert_eq!(p.lines(), 3);
    }
}

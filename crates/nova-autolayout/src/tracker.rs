// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The words being typed, from the keys pressed, and the plans that fix
//! them: when a space ends a word typed in the wrong layout, when the user
//! asks to switch the last word (double Shift), and when they undo a fix.
//!
//! A run is the text typed since the last reset (a click, Enter, another
//! window): only its words can be fixed, since only their characters are
//! known to be right before the cursor. When a word shows the run is typed
//! in the wrong layout, the words before it go with it — all that read as
//! the other language and are no common word of the one they were typed
//! in: «Yehceknfy dct ghbdtn» → «Нурсултан все привет». Where the cursor
//! may stand inside a word (an arrow, a paste, a key that repeated), the
//! token is spoiled ([`Tracker::spoil`]) until the next space, so the end
//! of a word is never fixed without its start.

use crate::{judge, spell, Language, Shape, Verdict};

/// One key press that typed a character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// Evdev code.
    pub code: u32,
    pub shift: bool,
    /// What it types in each layout with the same Shift and Caps Lock;
    /// `None` where it types nothing.
    pub chars: Vec<Option<char>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stroke {
    Key { code: u32, shift: bool },
    Space,
}

/// Erase `erase` characters before the cursor, switch to `layout`, and
/// press `retype`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub erase: usize,
    pub layout: u32,
    pub retype: Vec<Stroke>,
}

/// What a double Shift does; `learn` is a word the user put back after a
/// fix, never to be fixed again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manual {
    pub plan: Plan,
    pub learn: Option<String>,
}

/// A word of the run, followed by one space.
struct Word {
    keys: Vec<Key>,
    layout: u32,
    /// A common word of its layout's language.
    known: bool,
    fixed: bool,
}

/// Words of the run kept behind the current one, all of them fixed along
/// with it when they read as its language.
const KEEP_WORDS: usize = 16;
/// Longer tokens are not words; they are not followed further.
const MAX_KEYS: usize = 48;
/// Zipf ×10 of a word that counts as known.
const KNOWN_ZIPF: u8 = 30;
/// A word of both languages goes with the words after it only when it is
/// this much (Zipf ×10) more common in theirs.
const LEAD_ZIPF: u8 = 10;
const FAR_LEAD_ZIPF: u8 = 30;
/// A word no dictionary knows goes with them when it reads at least this
/// much (bits a letter) better as their language.
const MARGIN: f32 = 1.0;
/// Mean trigram cost (bits) up to which a word no dictionary knows may
/// read as the language the words after it show (names, slang: «нейросеть»
/// 3.9, «Нурсултан» 5.0, «дашборд» 6.2).
const READABLE: f32 = 6.5;

pub struct Tracker {
    /// The language of each layout, in xkb's order.
    langs: Vec<Option<&'static dyn Language>>,
    word: Vec<Key>,
    /// The layout the current word is typed in.
    layout: u32,
    /// The current token is not a whole word (too long, or a layout
    /// changed inside it): nothing in it is fixed.
    spoiled: bool,
    done: Vec<Word>,
    /// Puts the last fix back, while nothing was typed after its space.
    undo: Option<(Plan, String)>,
}

fn text(keys: &[Key], layout: u32) -> Option<String> {
    keys.iter().map(|k| k.chars.get(layout as usize).copied().flatten()).collect()
}

fn strokes(keys: &[Key]) -> impl Iterator<Item = Stroke> + '_ {
    keys.iter().map(|k| Stroke::Key { code: k.code, shift: k.shift })
}

impl Tracker {
    pub fn new(langs: Vec<Option<&'static dyn Language>>) -> Self {
        Self { langs, word: Vec::new(), layout: 0, spoiled: false, done: Vec::new(), undo: None }
    }

    /// Forget the run: the cursor may be anywhere now.
    pub fn reset(&mut self) {
        self.word.clear();
        self.done.clear();
        self.spoiled = false;
        self.undo = None;
    }

    /// The cursor may stand inside a word now (an arrow, a paste, a key
    /// that repeated, text typed by someone else): nothing before it is in
    /// reach, and the token up to the next space is no whole word.
    pub fn spoil(&mut self) {
        self.word.clear();
        self.done.clear();
        self.spoiled = true;
        self.undo = None;
    }

    /// The cursor is inside a token: something was typed since the last
    /// space or reset.
    pub fn in_word(&self) -> bool {
        self.spoiled || !self.word.is_empty()
    }

    /// A key typed a character in `layout`, the one in effect.
    pub fn key(&mut self, key: Key, layout: u32) {
        self.undo = None;
        if key.chars.get(layout as usize).copied().flatten().is_none() {
            self.spoil();
            return;
        }
        if self.word.is_empty() && !self.spoiled {
            self.layout = layout;
        } else if layout != self.layout || self.word.len() >= MAX_KEYS {
            self.word.clear();
            self.spoiled = true;
            self.layout = layout;
        }
        if !self.spoiled {
            self.word.push(key);
        }
    }

    /// Backspace: the last character goes; past the start of the word it
    /// takes the space, and the word before is the current one again. In a
    /// spoiled token it stays spoiled: what is left of it is still unknown.
    pub fn backspace(&mut self) {
        self.undo = None;
        if self.spoiled {
            self.done.clear();
        } else if self.word.pop().is_none() {
            if let Some(w) = self.done.pop() {
                self.word = w.keys;
                self.layout = w.layout;
            }
        }
    }

    /// A space is about to be typed after the current word: the plan that
    /// fixes the word first, if it is in the wrong layout. `never` holds the
    /// words the user put back before.
    pub fn space(&mut self, never: &dyn Fn(&str) -> bool) -> Option<Plan> {
        self.undo = None;
        if self.spoiled || self.word.is_empty() {
            // Two spaces in a row or a token that is no word: what was
            // before is out of reach.
            self.reset();
            return None;
        }
        let keys = std::mem::take(&mut self.word);
        let src = self.layout;
        let after_src_word = self.done.last().is_some_and(|d| d.layout == src && d.known);
        let Some(dst) = self.verdict(&keys, src, after_src_word, never) else {
            let known = self.known(&keys, src);
            self.push(Word { keys, layout: src, known, fixed: false });
            return None;
        };
        let back = self.done.iter().rev().take_while(|d| d.layout == src && !d.fixed && self.meant_too(&d.keys, src, dst, never)).count();
        let first = self.done.len() - back;
        let mut erase = keys.len();
        let mut retype = Vec::new();
        for d in &self.done[first..] {
            erase += d.keys.len() + 1;
            retype.extend(strokes(&d.keys));
            retype.push(Stroke::Space);
        }
        retype.extend(strokes(&keys));
        let typed = text(&keys, src).unwrap_or_default();
        let learn = self.langs[src as usize].and_then(|l| spell(&typed, l)).map_or(typed.to_lowercase(), |s| s.core);
        let mut back_retype = retype.clone();
        back_retype.push(Stroke::Space);
        self.undo = Some((Plan { erase: erase + 1, layout: src, retype: back_retype }, learn));
        for d in &mut self.done[first..] {
            d.layout = dst;
            d.fixed = true;
            d.known = true;
        }
        let undo = self.undo.take();
        self.push(Word { keys, layout: dst, known: true, fixed: true });
        self.undo = undo;
        self.layout = dst;
        Some(Plan { erase, layout: dst, retype })
    }

    /// Double Shift with `active` the layout in effect: undo the last fix,
    /// or put the current word (or the one just before the cursor) into
    /// the next layout, or else only switch to it.
    pub fn manual(&mut self, active: u32) -> Manual {
        if let Some((plan, learn)) = self.undo.take() {
            self.reset();
            self.layout = plan.layout;
            return Manual { plan, learn: Some(learn) };
        }
        let count = self.langs.len().max(1) as u32;
        let next = |l: u32| (l + 1) % count;
        let fits = |keys: &[Key], l: u32| text(keys, l).is_some();
        if !self.spoiled && !self.word.is_empty() {
            let to = next(self.layout);
            if fits(&self.word, to) {
                self.layout = to;
                let plan = Plan { erase: self.word.len(), layout: to, retype: strokes(&self.word).collect() };
                return Manual { plan, learn: None };
            }
        } else if let Some(d) = self.done.last_mut().filter(|_| !self.spoiled && self.word.is_empty()) {
            let to = next(d.layout);
            if fits(&d.keys, to) {
                d.layout = to;
                d.fixed = true;
                let mut retype: Vec<Stroke> = strokes(&d.keys).collect();
                retype.push(Stroke::Space);
                let plan = Plan { erase: d.keys.len() + 1, layout: to, retype };
                self.layout = to;
                return Manual { plan, learn: None };
            }
        }
        // Nothing to switch: the layout alone, and what was typed stays as is.
        if !self.word.is_empty() {
            self.word.clear();
            self.spoiled = true;
        }
        self.layout = next(active);
        Manual { plan: Plan { erase: 0, layout: self.layout, retype: Vec::new() }, learn: None }
    }

    fn push(&mut self, word: Word) {
        self.done.push(word);
        if self.done.len() > KEEP_WORDS {
            self.done.remove(0);
        }
    }

    /// The layout `keys` were meant in, if not `src`: the surest of the
    /// layouts of another script.
    fn verdict(&self, keys: &[Key], src: u32, after_src_word: bool, never: &dyn Fn(&str) -> bool) -> Option<u32> {
        let src_lang = (*self.langs.get(src as usize)?)?;
        let typed = text(keys, src)?;
        if spell(&typed, src_lang).is_some_and(|s| never(&s.core)) || never(&typed.to_lowercase()) {
            return None;
        }
        let mut best: Option<(u32, f32)> = None;
        for (l, lang) in self.langs.iter().enumerate() {
            let (Some(lang), l) = (lang, l as u32) else { continue };
            if l == src {
                continue;
            }
            let Some(other) = text(keys, l) else { continue };
            if let Verdict::Switch(s) = judge(&typed, src_lang, &other, *lang, after_src_word) {
                if best.is_none_or(|(_, b)| s > b) {
                    best = Some((l, s));
                }
            }
        }
        best.map(|(l, _)| l)
    }

    fn zipf(&self, keys: &[Key], layout: u32) -> Option<u8> {
        let lang = (*self.langs.get(layout as usize)?)?;
        let s = spell(&text(keys, layout)?, lang)?;
        lang.zipf(&s.core)
    }

    fn known(&self, keys: &[Key], layout: u32) -> bool {
        self.zipf(keys, layout).is_some_and(|z| z >= KNOWN_ZIPF)
    }

    /// A word left as typed that the word after it shows was meant in `dst`
    /// too: its `src` reading is no common word there (or a rarer one than
    /// in `dst`), and its `dst` reading is a word, or reads more like `dst`
    /// than the typed one reads like `src` (which with symbols inside reads
    /// as nothing at all: «lfi,jhl» → «дашборд»).
    fn meant_too(&self, keys: &[Key], src: u32, dst: u32, never: &dyn Fn(&str) -> bool) -> bool {
        let (Some(Some(src_lang)), Some(Some(dst_lang))) = (self.langs.get(src as usize), self.langs.get(dst as usize)) else { return false };
        let (Some(typed), Some(other)) = (text(keys, src), text(keys, dst)) else { return false };
        if typed.chars().any(|c| c.is_ascii_digit()) {
            return false;
        }
        let Some(t) = spell(&other, *dst_lang).filter(|t| t.shape != Shape::Mixed) else { return false };
        let s = spell(&typed, *src_lang);
        if s.as_ref().is_some_and(|s| never(&s.core)) {
            return false;
        }
        let zt = dst_lang.zipf(&t.core);
        let zs = s.as_ref().and_then(|s| src_lang.zipf(&s.core));
        match (zt, zs) {
            // A word in both must be clearly more common in `dst`, and far
            // more if it is a common one in `src` too: «z» goes as «я»,
            // «руку» stays.
            (Some(zt), Some(zs)) => zt >= zs + if zs < KNOWN_ZIPF { LEAD_ZIPF } else { FAR_LEAD_ZIPF },
            (Some(_), None) => true,
            // A word of `src` only, however rare, stays.
            (None, Some(_)) => false,
            // Neither knows it: letters decide, never for a short word.
            (None, None) if t.letters <= 3 || t.shape == Shape::Upper => false,
            (None, None) => {
                let cs = s.as_ref().and_then(|s| src_lang.cost(&s.core)).unwrap_or(f32::INFINITY);
                dst_lang.cost(&t.core).is_some_and(|ct| ct <= READABLE && ct + MARGIN <= cs)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ENGLISH, RUSSIAN};

    const US: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,./";
    const RU: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю.";
    const US_SHIFT: &str = "~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>?";
    const RU_SHIFT: &str = "ЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ,";

    /// The keys of `typed` on a us,ru board, as typed in `layout`.
    fn keys(typed: &str, layout: u32) -> Vec<Key> {
        let (lo, hi) = if layout == 0 { (US, US_SHIFT) } else { (RU, RU_SHIFT) };
        typed
            .chars()
            .map(|c| {
                let (i, shift) = lo.chars().position(|x| x == c).map(|i| (i, false)).or_else(|| hi.chars().position(|x| x == c).map(|i| (i, true))).expect("on the board");
                let at = |s: &str| s.chars().nth(i);
                let chars = if shift { vec![at(US_SHIFT), at(RU_SHIFT)] } else { vec![at(US), at(RU)] };
                Key { code: 100 + i as u32, shift, chars }
            })
            .collect()
    }

    fn tracker() -> Tracker {
        Tracker::new(vec![Some(&ENGLISH), Some(&RUSSIAN)])
    }

    fn never(_: &str) -> bool {
        false
    }

    /// Type `text` in `layout` and press space: the plan, if any.
    fn word(t: &mut Tracker, text: &str, layout: u32) -> Option<Plan> {
        for k in keys(text, layout) {
            t.key(k, layout);
        }
        t.space(&never)
    }

    fn retyped(plan: &Plan) -> String {
        let board = |shift: bool| if plan.layout == 0 { if shift { US_SHIFT } else { US } } else if shift { RU_SHIFT } else { RU };
        plan.retype
            .iter()
            .map(|s| match *s {
                Stroke::Space => ' ',
                Stroke::Key { code, shift } => board(shift).chars().nth((code - 100) as usize).unwrap(),
            })
            .collect()
    }

    #[test]
    fn a_wrong_word_is_retyped_in_the_right_layout() {
        let mut t = tracker();
        let plan = word(&mut t, "Ghbdtn?", 0).expect("fixed");
        assert_eq!((plan.erase, plan.layout), (7, 1));
        assert_eq!(retyped(&plan), "Привет,");
        // Typed on in Russian now: nothing more to fix.
        assert_eq!(word(&mut t, "как", 1), None);
        let plan = word(&mut t, "руддщ", 1).expect("and back");
        assert_eq!((retyped(&plan).as_str(), plan.layout), ("hello", 0));
    }

    #[test]
    fn short_words_wait_for_the_next_one() {
        let mut t = tracker();
        assert_eq!(word(&mut t, "z", 0), None);
        let plan = word(&mut t, "nt,z", 0).expect("fixed with the word before");
        assert_eq!(plan.erase, "z nt,z".chars().count());
        assert_eq!(retyped(&plan), "я тебя");
        // A short word after an English one is English.
        let mut t = tracker();
        assert_eq!(word(&mut t, "apple", 0), None);
        assert_eq!(word(&mut t, "vs", 0), None);
    }

    #[test]
    fn the_words_before_go_with_the_word_that_shows_the_layout() {
        // A name no dictionary knows stays alone, and goes with the next word.
        let mut t = tracker();
        assert_eq!(word(&mut t, "Yehceknfy", 0), None);
        let plan = word(&mut t, "ytdthjznyj", 0).expect("fixed");
        assert_eq!(retyped(&plan), "Нурсултан невероятно");
        assert_eq!(plan.erase, "Yehceknfy ytdthjznyj".chars().count());
        // Undone at once, all of it.
        let m = t.manual(1);
        assert_eq!((m.plan.erase, retyped(&m.plan).as_str()), ("Нурсултан невероятно ".chars().count(), "Yehceknfy ytdthjznyj "));
        // As many words as the run has.
        let mut t = tracker();
        for w in ["Yehceknfy", "Yehceknfy", "Yehceknfy"] {
            assert_eq!(word(&mut t, w, 0), None);
        }
        assert_eq!(retyped(&word(&mut t, "ghbdtn", 0).unwrap()), "Нурсултан Нурсултан Нурсултан привет");
    }

    #[test]
    fn a_common_word_of_the_typed_layout_stops_them() {
        let mut t = tracker();
        assert_eq!(word(&mut t, "check", 0), None);
        assert_eq!(word(&mut t, "Yehceknfy", 0), None);
        let plan = word(&mut t, "ghbdtn", 0).expect("fixed");
        assert_eq!(retyped(&plan), "Нурсултан привет", "«check» stays English");
        // Technical words are English too.
        let mut t = tracker();
        assert_eq!(word(&mut t, "mysql", 0), None);
        assert_eq!(retyped(&word(&mut t, "ghbdtn", 0).unwrap()), "привет");
        // And a word put back before stays put.
        let mut t = tracker();
        assert_eq!(word(&mut t, "Yehceknfy", 0), None);
        for k in keys("ghbdtn", 0) {
            t.key(k, 0);
        }
        assert_eq!(retyped(&t.space(&|w| w == "yehceknfy").unwrap()), "привет");
    }

    #[test]
    fn slang_is_caught_on_its_own() {
        for (typed, meant) in [("ytqhjctnm", "нейросеть"), ("ltgkjq", "деплой"), ("lfi,jhl", "дашборд"), ("abxf", "фича")] {
            let mut t = tracker();
            let plan = word(&mut t, typed, 0).unwrap_or_else(|| panic!("{typed}"));
            assert_eq!(retyped(&plan), meant);
        }
    }

    #[test]
    fn a_spoiled_token_stays_spoiled_until_the_space() {
        // An arrow or a repeated key mid-word: the end of the word alone is
        // never fixed, even after Backspace.
        let mut t = tracker();
        for k in keys("ghb", 0) {
            t.key(k, 0);
        }
        t.spoil();
        for k in keys("dtnn", 0) {
            t.key(k, 0);
        }
        t.backspace();
        assert!(t.in_word());
        assert_eq!(t.space(&never), None);
        assert!(!t.in_word());
        // The next word is whole again.
        assert_eq!(retyped(&word(&mut t, "ghbdtn", 0).unwrap()), "привет");
    }

    #[test]
    fn double_shift_undoes_a_fix_and_learns_the_word() {
        let mut t = tracker();
        word(&mut t, "ghbdtn", 0).expect("fixed");
        let m = t.manual(1);
        assert_eq!(m.learn.as_deref(), Some("ghbdtn"));
        assert_eq!((m.plan.erase, m.plan.layout), ("привет ".chars().count(), 0));
        assert_eq!(retyped(&m.plan), "ghbdtn ");
        // Typed again, a learned word stays.
        for k in keys("ghbdtn", 0) {
            t.key(k, 0);
        }
        assert_eq!(t.space(&|w| w == "ghbdtn"), None);
    }

    #[test]
    fn double_shift_switches_the_word_at_the_cursor() {
        // Mid-word.
        let mut t = tracker();
        for k in keys("ntrc", 0) {
            t.key(k, 0);
        }
        let m = t.manual(0);
        assert_eq!((m.plan.erase, m.plan.layout, retyped(&m.plan).as_str()), (4, 1, "текс"));
        // Right after a word and its space.
        let mut t = tracker();
        assert_eq!(word(&mut t, "Puzzle", 0), None);
        let m = t.manual(0);
        assert_eq!((m.plan.erase, retyped(&m.plan).as_str()), (7, "Згяяду "));
        // Twice: back again.
        let m = t.manual(1);
        assert_eq!((m.plan.erase, retyped(&m.plan).as_str()), (7, "Puzzle "));
        // Nothing typed: only the layout.
        let mut t = tracker();
        assert_eq!(t.manual(1).plan, Plan { erase: 0, layout: 0, retype: vec![] });
    }

    #[test]
    fn anything_but_typing_ends_the_run() {
        let mut t = tracker();
        assert_eq!(word(&mut t, "z", 0), None);
        t.reset();
        let plan = word(&mut t, "nt,z", 0).unwrap();
        assert_eq!(retyped(&plan), "тебя", "the word before the reset is out of reach");
        // A fix is undone only right after it.
        let mut t = tracker();
        word(&mut t, "ghbdtn", 0).unwrap();
        t.key(keys("к", 1).remove(0), 1);
        assert_eq!(t.manual(1).learn, None);
    }

    #[test]
    fn backspace_walks_back_into_the_word_before() {
        let mut t = tracker();
        assert_eq!(word(&mut t, "gh", 0), None);
        t.backspace(); // the space
        for k in keys("bdtn", 0) {
            t.key(k, 0);
        }
        let plan = t.space(&never).expect("the whole word");
        assert_eq!((plan.erase, retyped(&plan).as_str()), (6, "привет"));
    }

    #[test]
    fn a_layout_change_inside_a_word_spoils_it() {
        let mut t = tracker();
        for k in keys("ghb", 0) {
            t.key(k, 0);
        }
        for k in keys("вет", 1) {
            t.key(k, 1);
        }
        assert_eq!(t.space(&never), None);
        // Too long to be a word.
        let mut t = tracker();
        assert_eq!(word(&mut t, &"ghbdtn".repeat(9), 0), None);
    }
}

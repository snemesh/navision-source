// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Typing in the wrong keyboard layout, caught and fixed: «ghbdtn» becomes
//! «привет», «руддщ» becomes «hello», as Punto Switcher does.
//!
//! Pure logic, no Wayland: the compositor tells a [`Tracker`] which keys
//! were typed and what each gives in every layout, and gets back a
//! [`Plan`] — erase so many characters, switch to that layout, type these
//! keys again. A word is judged when the space after it is pressed
//! ([`fn@judge`]): a word of the layout it was typed in stays, a word that is
//! a common word in another script's layout — or, when no dictionary knows
//! either, reads like one by its letter trigrams — is switched. Names and
//! abbreviations need the dictionary, and anything with digits, symbols
//! inside or mixed case stays as typed. Enter never fixes anything, so a
//! password typed into a terminal is never touched.
//!
//! Languages are behind [`Language`]; the built-in ones are [`Lexicon`]s
//! of English, Russian and Ukrainian embedded in the binary and searched in
//! place, so nothing is loaded or kept in memory.

mod judge;
mod lexicon;
mod spell;
mod tracker;

pub use judge::{judge, Verdict};
pub use lexicon::{language_of_xkb, Lexicon, Script, ENGLISH, RUSSIAN, UKRAINIAN};
pub use spell::{spell, Shape, Spelling};
pub use tracker::{Key, Manual, Plan, Stroke, Tracker};

/// What the judge asks of a language: its letters, how common a word is,
/// and how much a string of its letters reads like one of its words.
pub trait Language: Sync {
    fn name(&self) -> &'static str;
    /// Layouts of one script never replace each other: Russian and
    /// Ukrainian share most keys and words.
    fn script(&self) -> Script;
    /// A lower-case letter of the alphabet (an apostrophe too where words
    /// have it inside, as «don't»).
    fn is_letter(&self, c: char) -> bool;
    /// How common a lower-case word is: its Zipf frequency ×10 (log10 of
    /// the uses per billion words), `None` for a word the language lacks.
    fn zipf(&self, word: &str) -> Option<u8>;
    /// How unlike the language's words a lower-case string reads: the mean
    /// cost of its letters in bits under a trigram model, its edges
    /// included. `None` when it has a character outside the alphabet.
    fn cost(&self, word: &str) -> Option<f32>;
}

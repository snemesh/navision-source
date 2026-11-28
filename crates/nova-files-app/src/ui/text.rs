// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Fitting text into widths: names broken on two lines, ellipsized and
//! word-wrapped lines, and the measurements remembered between frames.

use nova_app::Measure;
use nova_paint::TextStyle;

/// [`wrap`] remembered between frames: the icons view needs every
/// label's lines for its row heights, and measuring thousands of names on
/// every frame would cost more than drawing them.
pub(super) fn label_lines(text: &str, max: f32, style: &TextStyle, m: &mut dyn Measure) -> Vec<String> {
    cached_lines(text, max, style, m, false)
}

pub(super) fn filename_lines(text: &str, max: f32, style: &TextStyle, m: &mut dyn Measure) -> Vec<String> {
    cached_lines(text, max, style, m, true)
}

fn cached_lines(text: &str, max: f32, style: &TextStyle, m: &mut dyn Measure, filename: bool) -> Vec<String> {
    use std::{cell::RefCell, collections::HashMap};
    type Key = (String, u32, StyleKey, bool);
    thread_local! {
        static CACHE: RefCell<HashMap<Key, Vec<String>>> = RefCell::new(HashMap::new());
    }
    let key = (text.to_owned(), max.to_bits(), style_key(style), filename);
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let lines = wrap(text, max, style, m, filename);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        // Above any one folder's size, or it would be cleared on every frame.
        if c.len() > 100_000 {
            c.clear();
        }
        c.insert(key, lines.clone());
    });
    lines
}

/// What changes a text's width besides the text: size, weight, font, tracking.
pub(super) type StyleKey = (u32, u16, bool, u32);

pub(super) fn style_key(style: &TextStyle) -> StyleKey {
    (style.size.to_bits(), style.weight, style.mono, style.tracking.to_bits())
}

/// Letters up to the end of Cyrillic sit in a table, not a map: a folder
/// of a million names asks for each of their letters.
pub(super) const TABLE: usize = 0x500;

/// Letters' widths in one style; NaN: not measured yet.
pub(super) type Letters = [f32; TABLE];

thread_local! {
    static TABLE_OF: std::cell::RefCell<Option<(StyleKey, Box<Letters>)>> = const { std::cell::RefCell::new(None) };
}

/// The letters' widths of `style`, with ASCII and the Russian alphabet
/// measured, for guesses made on other threads ([`sure_wrap`]).
pub(super) fn letters(style: &TextStyle, m: &mut dyn Measure) -> Box<Letters> {
    let sk = style_key(style);
    TABLE_OF.with(|t| {
        let mut t = t.borrow_mut();
        let table = match &mut *t {
            Some((k, table)) if *k == sk => table,
            slot => &mut slot.insert((sk, Box::new([f32::NAN; TABLE]))).1,
        };
        for c in (' '..='~').chain('А'..='я').chain(['Ё', 'ё']) {
            let w = &mut table[c as usize];
            if w.is_nan() {
                *w = m.text_width(c.encode_utf8(&mut [0; 4]), style);
            }
        }
        table.clone()
    })
}

/// Whether `text` needs two lines at `max`, when its letters' widths in
/// `table` tell for sure; None when it is close or has a letter the table
/// lacks ([`wraps`] measures it then).
pub(super) fn sure_wrap(text: &str, max: f32, table: &Letters) -> Option<bool> {
    let mut sum = 0.0;
    for c in text.chars() {
        let w = *table.get(c as usize).filter(|w| !w.is_nan())?;
        sum += w;
        if sum > max * 1.25 {
            return Some(true);
        }
    }
    (sum < max * 0.8).then_some(false)
}

/// Whether a label needs two lines at `max` — all the icons view needs of
/// every label for its row heights (the lines themselves only for the cells
/// on screen). Its letters' widths add up to a close guess; only a label
/// near `max` by that guess is measured, and that width is remembered
/// between frames independent of `max`, so resizing the window measures
/// nothing again. A guess far wrong costs at most a row one line taller:
/// shaping never makes text 20% wider than its letters.
pub(super) fn wraps(text: &str, max: f32, style: &TextStyle, m: &mut dyn Measure) -> bool {
    use std::{
        cell::RefCell,
        collections::HashMap,
        hash::BuildHasher,
    };
    thread_local! {
        static LETTERS: RefCell<HashMap<(char, StyleKey), f32>> = RefCell::new(HashMap::new());
        /// Widths by a hash of text and style: looked up with no copy of
        /// the text. A collision (one in 2^64) costs a row's height.
        static WIDTHS: RefCell<(std::collections::hash_map::RandomState, HashMap<u64, f32>)> = RefCell::new(Default::default());
    }
    let sk = style_key(style);
    let rough: f32 = TABLE_OF.with(|t| {
        let mut t = t.borrow_mut();
        let table = match &mut *t {
            Some((k, table)) if *k == sk => table,
            slot => &mut slot.insert((sk, Box::new([f32::NAN; TABLE]))).1,
        };
        let mut sum = 0.0;
        for c in text.chars() {
            sum += match table.get_mut(c as usize) {
                Some(w) if !w.is_nan() => *w,
                Some(w) => {
                    *w = m.text_width(c.encode_utf8(&mut [0; 4]), style);
                    *w
                }
                None => LETTERS.with(|l| *l.borrow_mut().entry((c, sk)).or_insert_with(|| m.text_width(c.encode_utf8(&mut [0; 4]), style))),
            };
        }
        sum
    });
    if rough < max * 0.8 || rough > max * 1.25 {
        return rough > max;
    }
    WIDTHS.with(|c| {
        let mut c = c.borrow_mut();
        let key = c.0.hash_one((text, sk));
        if let Some(&w) = c.1.get(&key) {
            return w > max;
        }
        let w = m.text_width(text, style);
        if c.1.len() > 100_000 {
            c.1.clear();
        }
        c.1.insert(key, w);
        w > max
    })
}

/// Largest `n` in `0..=len` for which `fits(n)` holds, when it holds up to
/// some `n` and not after (a longer piece of text is never narrower).
/// `fits(0)` is taken as true.
fn longest(len: usize, mut fits: impl FnMut(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, len);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// Split a label into at most two lines of `max` width (break after "-",
/// "_", "." or a space, else anywhere), ellipsizing the second line.
fn wrap(text: &str, max: f32, style: &TextStyle, m: &mut dyn Measure, filename: bool) -> Vec<String> {
    if m.text_width(text, style) <= max {
        return vec![text.to_owned()];
    }
    let chars: Vec<char> = text.chars().collect();
    // The longest head that fits, at least one character.
    let mut cut = longest(chars.len().saturating_sub(1), |i| m.text_width(&chars[..i].iter().collect::<String>(), style) <= max).max(1);
    // At the last word's edge when there is one past the first third, as
    // Finder breaks names: "nova-" / "diagnostics", not "nova-diagnost" / "ics".
    // The extension stays with its name: "screenshot-" / "2026.png", not
    // "screenshot-2026." / "png".
    let ext_dot = chars.iter().rposition(|&c| c == '.').filter(|&d| d > 0 && chars.len() - d <= 6);
    if let Some(p) = (1..=cut).rev().find(|&i| matches!(chars[i - 1], '-' | '_' | '.' | ' ') && Some(i - 1) != ext_dot) {
        if p * 3 >= cut {
            cut = p;
        }
    }
    // Never inside the extension: "IMG_0001320" / ".JPG", not "….JP" / "G".
    if let Some(d) = ext_dot.filter(|&d| d < cut && cut < chars.len()) {
        cut = d;
    }
    let first: String = chars[..cut].iter().collect();
    let rest: String = chars[cut..].iter().collect();
    let second = if filename && m.text_width(&rest, style) > max && m.text_width("…", style) <= max {
        // A screenshot's sequence number or time and its extension distinguish
        // files with a common prefix. The first line already shows the prefix.
        let suffix = |n: usize| String::from("…") + &chars[chars.len() - n..].iter().collect::<String>();
        let n = longest(chars.len() - cut, |n| m.text_width(&suffix(n), style) <= max);
        suffix(n)
    } else {
        m.ellipsize(&rest, max, style)
    };
    vec![first.trim_end().to_owned(), second]
}


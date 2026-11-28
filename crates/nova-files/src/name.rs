// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The order of names in a listing, and the folded form a search matches.
//!
//! A name is folded once, when it is read (on the listing worker): lower
//! case, «ё» as «е». The order then compares folded names byte by byte,
//! with no allocation:
//! - runs of digits compare by value, as Finder, `strverscmp` and `natord`
//!   do («file2» before «file10»), of any length (no `u64` overflow),
//!   «a01» and «a1» left to the tie-break;
//! - spaces and punctuation come before digits, digits before letters
//!   (as in the ICU root collation Finder uses);
//! - letters in code point order: the alphabet for Latin and Cyrillic
//!   once «ё» is folded into «е», Latin first;
//! - leading dots are skipped, so «.bashrc» sorts among the «b»;
//! - the exact name breaks ties, so the order is total.
//!
//! Where it comes from: digit runs as numbers, leading zeros left to the
//! tie-break, as `natord` (<https://github.com/lifthrasiir/rust-natord>)
//! and glibc's `strverscmp`
//! (<https://www.gnu.org/software/libc/manual/html_node/String_002fArray-Comparison.html>)
//! compare them, and as Finder's `localizedStandardCompare`
//! (<https://developer.apple.com/documentation/foundation/nsstring/1409742-localizedstandardcompare>)
//! orders names; separators before digits before letters as in the
//! Unicode Collation Algorithm's root order (<https://www.unicode.org/reports/tr10/>).
//! Here it runs on names folded once, byte by byte, with no allocation.
//!
//! Full ICU collation (`icu_collator`, numeric ordering on:
//! <https://unicode-org.github.io/icu/userguide/collation/customization/>)
//! was weighed and left out: megabytes of data and a comparison several
//! times slower, for orders Russian and English names already get right
//! here; accents of other scripts sort after their base letters instead
//! of beside them.

use std::{borrow::Cow, cmp::Ordering};

/// `name` folded for order and search; borrowed when nothing changes
/// (most names are lower case already).
pub fn fold(name: &str) -> Cow<'_, str> {
    let plain = |c: char| {
        let mut lower = c.to_lowercase();
        lower.next() == Some(c) && lower.next().is_none() && c != 'ё'
    };
    if name.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) || name.chars().all(plain) {
        return Cow::Borrowed(name);
    }
    let mut out = String::with_capacity(name.len());
    for c in name.chars().flat_map(char::to_lowercase) {
        out.push(if c == 'ё' { 'е' } else { c });
    }
    Cow::Owned(out)
}

/// Where a byte goes before comparing letters: separators, then digits,
/// then letters (every byte of a non-ASCII letter is ≥ 0x80).
fn class(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => 1,
        b'a'..=b'z' | 0x80.. => 2,
        _ => 0,
    }
}

/// Two folded names in natural order (ties are equal: see [`order`]).
pub fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('.').as_bytes(), b.trim_start_matches('.').as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (x, y) = (a[i], b[j]);
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let strip = |r: &'_ [u8]| -> usize { r.iter().take_while(|&&d| d == b'0').count() };
            let (ra, rb) = (&a[si + strip(&a[si..i])..i], &b[sj + strip(&b[sj..j])..j]);
            let by_value = ra.len().cmp(&rb.len()).then_with(|| ra.cmp(rb));
            if by_value != Ordering::Equal {
                return by_value;
            }
            continue;
        }
        if x != y {
            return class(x).cmp(&class(y)).then(x.cmp(&y));
        }
        i += 1;
        j += 1;
    }
    (a.len() - i).cmp(&(b.len() - j))
}

/// The listing order of two items: folders first, natural order of the
/// folded names, the exact names breaking ties.
pub fn order(a: (bool, &str, &str), b: (bool, &str, &str)) -> Ordering {
    let (a_dir, a_fold, a_name) = a;
    let (b_dir, b_fold, b_name) = b;
    if a_dir == b_dir && a_name == b_name {
        // The same item (a folder read again matches most of its items).
        return Ordering::Equal;
    }
    b_dir.cmp(&a_dir).then_with(|| natural(a_fold, b_fold)).then_with(|| a_name.cmp(b_name))
}

/// The extension of a folded name, without the dot ("" when none): the
/// part after the last dot, a leading dot not counting.
pub fn ext(fold: &str) -> &str {
    fold.trim_start_matches('.').rsplit_once('.').map_or("", |(_, e)| e)
}

/// Case-insensitive natural comparison of two names, ties broken by the
/// exact name.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural(&fold(a), &fold(b)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(names: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        v.sort_by(|a, b| natural_cmp(a, b));
        v
    }

    #[test]
    fn digits_by_value_letters_by_alphabet() {
        assert_eq!(sorted(&["file10", "file2", "File1", "file02"]), ["File1", "file02", "file2", "file10"]);
        assert_eq!(sorted(&["Яблоко", "ёлка", "Ель", "арбуз", "Жук"]), ["арбуз", "ёлка", "Ель", "Жук", "Яблоко"], "ё as е: ёлка (е-л-к) before ель (е-л-ь)");
        assert_eq!(sorted(&["zeta", "Альфа", "alpha"]), ["alpha", "zeta", "Альфа"], "Latin first");
        assert_eq!(sorted(&[".bashrc", "c", "a"]), ["a", ".bashrc", "c"], "a leading dot is skipped");
        assert_eq!(sorted(&["a b", "a_b", "a1", "ab"]), ["a b", "a_b", "a1", "ab"], "separators, digits, letters");
        let long = "x99999999999999999999999999";
        assert_eq!(sorted(&[long, "x100", "x1000000000000000000000000000"]), ["x100", long, "x1000000000000000000000000000"], "runs longer than u64");
    }

    #[test]
    fn the_order_is_total_and_folders_come_first() {
        assert_eq!(natural("a1", "a01"), Ordering::Equal);
        assert_ne!(natural_cmp("a1", "a01"), Ordering::Equal, "the exact name breaks the tie");
        assert_eq!(order((true, "z", "z"), (false, "a", "a")), Ordering::Less);
        assert_eq!(natural("file", "file2"), Ordering::Less, "a prefix first");
    }

    #[test]
    fn folding_borrows_when_it_can_and_finds_the_extension() {
        assert!(matches!(fold("img_0001.jpg"), Cow::Borrowed(_)));
        assert!(matches!(fold("фото"), Cow::Borrowed(_)));
        assert_eq!(fold("IMG.JPG"), "img.jpg");
        assert_eq!(fold("Ёлка"), "елка");
        assert_eq!(fold("ǅemal"), "ǆemal", "titlecase letters fold too");
        assert_eq!(ext("archive.tar.gz"), "gz");
        assert_eq!(ext(".bashrc"), "");
        assert_eq!(ext("noext"), "");
    }
}

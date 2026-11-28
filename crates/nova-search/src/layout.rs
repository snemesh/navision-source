// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A query typed in the other keyboard layout, read as meant: «nthv» is
//! «терм» typed with the English layout on, «ашдуы» is «files» typed with
//! the Russian one. The keys are those of the US and Russian (ЙЦУКЕН)
//! layouts; Ukrainian letters on their own keys count as Russian ones.

use nova_edit::layout::{russian, us_key};

/// `query` as the other layout would have typed it, lower case; `None`
/// when no key of it differs between the layouts or it mixes both scripts.
pub fn switched(query: &str) -> Option<String> {
    let lower = query.to_lowercase();
    let latin = lower.chars().any(|c| c.is_ascii_alphabetic());
    let cyrillic = lower.chars().any(is_cyrillic);
    let out: String = match (latin, cyrillic) {
        (true, false) => lower.chars().map(to_russian).collect(),
        (false, true) => lower.chars().map(to_us).collect(),
        _ => return None,
    };
    (out != lower).then_some(out)
}

/// «/» of the US layout is the key of «.» in the Russian one; back, «.» stays itself.
fn to_russian(c: char) -> char {
    if c == '/' {
        return '.';
    }
    russian(c).unwrap_or(c)
}

fn to_us(c: char) -> char {
    us_key(c).unwrap_or(c)
}

fn is_cyrillic(c: char) -> bool {
    ('\u{400}'..='\u{4FF}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_layout_reads_as_the_other() {
        assert_eq!(switched("nthv").as_deref(), Some("терм"));
        assert_eq!(switched("Ашдуы").as_deref(), Some("files"));
        assert_eq!(switched("ыуе").as_deref(), Some("set"));
        assert_eq!(switched("cvtybnm ntve").as_deref(), Some("сменить тему"));
        assert_eq!(switched("ершіу").as_deref(), Some("thise"), "Ukrainian і is the S key");
    }

    /// «/» types «.» in the Russian layout, but a «.» typed there stays a «.» (it has a key of its own).
    #[test]
    fn the_slash_key_is_a_dot_one_way() {
        assert_eq!(switched("a/").as_deref(), Some("ф."));
        assert_eq!(switched("ю.").as_deref(), Some(".."));
    }

    #[test]
    fn nothing_to_switch_is_none() {
        assert_eq!(switched("123"), None);
        assert_eq!(switched("wi‑fi терм"), None, "both scripts: typed on purpose");
        assert_eq!(switched(""), None);
    }
}

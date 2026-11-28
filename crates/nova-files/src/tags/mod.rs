// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Finder's tags: names put on files and folders, kept in the file itself
//! (the extended attribute `user.xdg.tags`, a comma-separated list, as
//! freedesktop.org writes it and KDE's Dolphin and Baloo read it), so a
//! copy, a move or the trash carries them along. The colours of the seven
//! tags macOS has are Files' own: a tag is a name on the disk, its colour
//! comes from the catalog (`catalog`). Which files carry a tag is found
//! through a small index (`index`), checked against the files when asked.
//!
//! Sources: freedesktop.org «Common Extended Attributes» (`user.xdg.tags`),
//! KDE Baloo/Dolphin (the same attribute, comma-separated); Finder's tag
//! colours and their order (Red … Gray) from macOS.

pub mod attr;
pub mod catalog;
pub mod index;
pub mod store;
pub mod work;

pub use catalog::{Catalog, TagDef};
pub use index::Index;
pub use store::{TagFiles, TagKeeper, TagStore};

/// The attribute the tags live in.
pub const XATTR: &str = "user.xdg.tags";

/// The seven colours of Finder's tags, in Finder's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hue {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Violet,
    Gray,
}

impl Hue {
    pub const ALL: [Hue; 7] = [Hue::Red, Hue::Orange, Hue::Yellow, Hue::Green, Hue::Blue, Hue::Violet, Hue::Gray];

    /// The name the colour's own tag has (and the key a catalog file keeps).
    pub fn name(self) -> &'static str {
        match self {
            Hue::Red => "Красный",
            Hue::Orange => "Оранжевый",
            Hue::Yellow => "Жёлтый",
            Hue::Green => "Зелёный",
            Hue::Blue => "Синий",
            Hue::Violet => "Фиолетовый",
            Hue::Gray => "Серый",
        }
    }

    /// The key a catalog file keeps.
    pub fn key(self) -> &'static str {
        match self {
            Hue::Red => "red",
            Hue::Orange => "orange",
            Hue::Yellow => "yellow",
            Hue::Green => "green",
            Hue::Blue => "blue",
            Hue::Violet => "violet",
            Hue::Gray => "gray",
        }
    }

    /// 0xRRGGBB, close to Finder's tag colours and NovaOS's palette.
    pub fn rgb(self) -> u32 {
        match self {
            Hue::Red => 0xF0605A,
            Hue::Orange => 0xF0A03C,
            Hue::Yellow => 0xEBC43D,
            Hue::Green => 0x4CB86A,
            Hue::Blue => 0x3F8CF0,
            Hue::Violet => 0xA65FD8,
            Hue::Gray => 0x989AA6,
        }
    }

    pub fn from_key(key: &str) -> Option<Hue> {
        Hue::ALL.into_iter().find(|h| h.key() == key)
    }

    /// The colour a tag of this name has before anyone chose one: the
    /// colour tags of Finder, in Russian or English («Red», as a Mac or
    /// Dolphin wrote them).
    pub fn of_name(name: &str) -> Option<Hue> {
        let fold = |s: &str| s.trim().to_lowercase().replace('ё', "е");
        let lower = match fold(name).as_str() {
            "purple" => "violet".to_owned(),
            "grey" => "gray".to_owned(),
            other => other.to_owned(),
        };
        Hue::ALL.into_iter().find(|h| fold(h.name()) == lower || h.key() == lower)
    }
}

/// The tags of an attribute's value: names split at commas, trimmed, the
/// empty and the repeated left out (in the order written).
pub fn parse(value: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in String::from_utf8_lossy(value).split(',').map(str::trim).filter(|n| !n.is_empty()) {
        if !out.iter().any(|t| same(t, name)) {
            out.push(name.to_owned());
        }
    }
    out
}

/// Tag `typed` as it can be written to a file, and so as everything else
/// (the index, «Свойства», the catalog, what is said) has to call it: a
/// comma inside a name cannot be written (it would split the name), it
/// becomes a space; the ends trimmed.
pub fn name(typed: &str) -> String {
    typed.replace(',', " ").trim().to_owned()
}

/// The attribute's value for `tags`, each as [`name`] writes it.
pub fn format(tags: &[String]) -> Vec<u8> {
    tags.iter().map(|t| name(t)).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(",").into_bytes()
}

/// One tag name and another are the same tag (case aside, as Finder), as
/// they are written ([`name`]).
pub fn same(a: &str, b: &str) -> bool {
    name(a).to_lowercase() == name(b).to_lowercase()
}

/// `tags` with `name` put on (`on`) or taken off; true when that changed them.
pub fn toggle(tags: &mut Vec<String>, name: &str, on: bool) -> bool {
    let has = tags.iter().any(|t| same(t, name));
    match (has, on) {
        (false, true) => tags.push(self::name(name)),
        (true, false) => tags.retain(|t| !same(t, name)),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attribute_is_read_as_dolphin_writes_it() {
        assert_eq!(parse("Red,Work, work ,,Отпуск 2026".as_bytes()), ["Red", "Work", "Отпуск 2026"]);
        assert!(parse(b"").is_empty());
        assert_eq!(format(&["Красный".into(), "a,b".into(), " ".into()]), "Красный,a b".as_bytes());
    }

    /// A tag typed with a comma is put on under the name the file gets,
    /// so what is reported and indexed is what the disk has.
    #[test]
    fn a_tag_with_a_comma_goes_on_as_it_is_written() {
        let mut t = Vec::new();
        assert!(toggle(&mut t, "Работа, срочно", true));
        assert_eq!(parse(&format(&t)), t, "the same read back");
        assert!(same("Работа, срочно", &t[0]));
        assert!(toggle(&mut t, "Работа, срочно", false), "and comes off by the typed name");
    }

    #[test]
    fn colour_tags_are_known_by_their_russian_and_english_names() {
        assert_eq!(Hue::of_name("Красный"), Some(Hue::Red));
        assert_eq!(Hue::of_name("желтый"), Some(Hue::Yellow));
        assert_eq!(Hue::of_name("Purple"), Some(Hue::Violet));
        assert_eq!(Hue::of_name("Работа"), None);
        assert_eq!(Hue::from_key("gray"), Some(Hue::Gray));
    }

    #[test]
    fn a_tag_goes_on_once_and_comes_off_whatever_its_case() {
        let mut t = vec!["Работа".to_owned()];
        assert!(!toggle(&mut t, "работа", true));
        assert!(toggle(&mut t, "Красный", true));
        assert!(toggle(&mut t, "РАБОТА", false));
        assert_eq!(t, ["Красный"]);
    }
}

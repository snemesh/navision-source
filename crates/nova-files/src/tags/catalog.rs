// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tags Files knows, in the sidebar's order: the seven colour tags
//! first, as Finder has them, then the ones the person made; each with its
//! colour (or none) and whether the sidebar shows it. Pure: kept as text
//! by the store (`store`), one tag a line: `shown<TAB>colour<TAB>name`.

use super::{same, Hue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagDef {
    pub name: String,
    pub hue: Option<Hue>,
    /// In the sidebar's «Теги».
    pub shown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    list: Vec<TagDef>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self { list: Hue::ALL.into_iter().map(|h| TagDef { name: h.name().into(), hue: Some(h), shown: true }).collect() }
    }
}

impl Catalog {
    /// From the store's text; none kept yet: the seven colour tags.
    pub fn parse(text: &str) -> Self {
        let list: Vec<TagDef> = text
            .lines()
            .filter_map(|line| {
                let mut part = line.splitn(3, '\t');
                let shown = part.next()? != "0";
                let hue = Hue::from_key(part.next()?);
                let name = part.next()?.trim();
                (!name.is_empty()).then(|| TagDef { name: name.into(), hue, shown })
            })
            .collect();
        if list.is_empty() {
            return Self::default();
        }
        let mut c = Self { list: Vec::new() };
        for d in list {
            if c.find(&d.name).is_none() {
                c.list.push(d);
            }
        }
        c
    }

    /// The store's text.
    pub fn text(&self) -> String {
        self.list.iter().map(|d| format!("{}\t{}\t{}\n", u8::from(d.shown), d.hue.map_or("-", Hue::key), d.name.replace(['\t', '\n'], " "))).collect()
    }

    pub fn list(&self) -> &[TagDef] {
        &self.list
    }

    /// What the sidebar shows, in order.
    pub fn shown(&self) -> impl Iterator<Item = &TagDef> {
        self.list.iter().filter(|d| d.shown)
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|d| same(&d.name, name))
    }

    pub fn get(&self, name: &str) -> Option<&TagDef> {
        self.find(name).map(|i| &self.list[i])
    }

    /// The colour of tag `name`, 0xRRGGBB: its own, or a colour tag's by
    /// its name (a file tagged «Red» on a Mac); none for a plain tag.
    pub fn rgb(&self, name: &str) -> Option<u32> {
        match self.get(name) {
            Some(d) => d.hue.map(Hue::rgb),
            None => Hue::of_name(name).map(Hue::rgb),
        }
    }

    /// The colours of `tags` that have one, in the order put on.
    pub fn colors(&self, tags: &[String]) -> Vec<u32> {
        tags.iter().filter_map(|t| self.rgb(t)).collect()
    }

    /// The colour a folder with `tags` takes: its last coloured tag's, as Finder's.
    pub fn tint(&self, tags: &[String]) -> Option<u32> {
        tags.iter().rev().find_map(|t| self.rgb(t))
    }

    /// Names seen on files that the catalog does not know yet are added
    /// (shown, as Finder lists every tag in use); true when any was.
    pub fn learn<'a>(&mut self, names: impl IntoIterator<Item = &'a String>) -> bool {
        let mut changed = false;
        for name in names {
            if self.find(name).is_none() {
                self.list.push(TagDef { name: super::name(name), hue: Hue::of_name(name), shown: true });
                changed = true;
            }
        }
        changed
    }

    /// Tag `old` is now called `new`; false when there is no `old` or
    /// another tag already has the name.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        let new = super::name(new);
        let new = new.as_str();
        let Some(i) = self.find(old) else { return false };
        if new.is_empty() || self.find(new).is_some_and(|j| j != i) || self.list[i].name == new {
            return false;
        }
        self.list[i].name = new.to_owned();
        true
    }

    pub fn set_hue(&mut self, name: &str, hue: Option<Hue>) -> bool {
        match self.find(name) {
            Some(i) if self.list[i].hue != hue => {
                self.list[i].hue = hue;
                true
            }
            _ => false,
        }
    }

    pub fn set_shown(&mut self, name: &str, shown: bool) -> bool {
        match self.find(name) {
            Some(i) if self.list[i].shown != shown => {
                self.list[i].shown = shown;
                true
            }
            _ => false,
        }
    }

    /// Gone from the catalog (the files lose it elsewhere).
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|d| !same(&d.name, name));
        self.list.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(c: &Catalog) -> Vec<&str> {
        c.shown().map(|d| d.name.as_str()).collect()
    }

    #[test]
    fn the_seven_colour_tags_come_first_and_the_text_keeps_everything() {
        let mut c = Catalog::parse("");
        assert_eq!(names(&c), ["Красный", "Оранжевый", "Жёлтый", "Зелёный", "Синий", "Фиолетовый", "Серый"]);
        assert!(c.learn(&["Работа".to_owned(), "красный".to_owned(), "Red".to_owned()]));
        assert_eq!(c.rgb("Red"), Some(Hue::Red.rgb()), "a Mac's colour tag keeps its colour");
        assert_eq!(c.rgb("Работа"), None);
        assert!(c.set_hue("Работа", Some(Hue::Blue)) && c.set_shown("Серый", false));
        let back = Catalog::parse(&c.text());
        assert_eq!(back, c);
        assert!(!names(&back).contains(&"Серый"));
        assert_eq!(back.rgb("работа"), Some(Hue::Blue.rgb()));
    }

    #[test]
    fn a_tag_is_renamed_unless_the_name_is_taken() {
        let mut c = Catalog::default();
        c.learn(&["Работа".to_owned()]);
        assert!(!c.rename("Работа", "синий"), "another tag has the name");
        assert!(c.rename("Работа", "Проекты"));
        assert!(c.get("Проекты").is_some() && c.get("Работа").is_none());
        assert!(c.remove("проекты"));
        assert!(c.get("Проекты").is_none());
    }

    /// A tag typed with a comma and the same tag read back from the file
    /// (the comma a space) are one entry of «Теги», not two.
    #[test]
    fn a_tag_with_a_comma_is_one_entry() {
        let mut c = Catalog::default();
        let before = c.list().len();
        let typed = vec!["Работа, срочно".to_owned()];
        assert!(c.learn(&typed));
        assert!(!c.learn(&super::super::parse(&super::super::format(&typed))), "read back, it is known");
        assert_eq!(c.list().len(), before + 1);
        assert_eq!(c.list()[before].name, "Работа  срочно");
    }
}

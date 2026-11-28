// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a place that does something is to a person, for screen readers and
//! agents: its [`Role`], and the words drawn in it ([`words_in`]). The
//! chrome and the apps both describe their hits with these, so a button is
//! called the same wherever it is.

use crate::Prim;
use nova_anim::RectF;

/// What kind of control a place is. The names are AT-SPI's
/// ([`Role::atspi`]): what `ui_tree` shows and Orca reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Button,
    /// A button that stays in or out (a segment, «Автономно»).
    Toggle,
    CheckBox,
    Switch,
    Radio,
    /// A tab or a choice of a segmented control that shows a page.
    Tab,
    MenuItem,
    TextField,
    SearchField,
    /// Its value is never told.
    PasswordField,
    /// A row of a list: a file, a chat, a disk.
    ListItem,
    Slider,
    Link,
    Heading,
    Label,
    Image,
    List,
    Menu,
    Group,
    Dialog,
}

impl Role {
    /// The AT-SPI role name an element of this role reads as.
    pub fn atspi(&self) -> &'static str {
        match self {
            Role::Button => "button",
            Role::Toggle | Role::Switch => "toggle button",
            Role::CheckBox => "check box",
            Role::Radio => "radio button",
            Role::Tab => "page tab",
            Role::MenuItem => "menu item",
            Role::TextField | Role::SearchField => "entry",
            Role::PasswordField => "password text",
            Role::ListItem => "list item",
            Role::Slider => "slider",
            Role::Link => "link",
            Role::Heading => "heading",
            Role::Label => "label",
            Role::Image => "image",
            Role::List => "list",
            Role::Menu => "menu",
            Role::Group => "panel",
            Role::Dialog => "dialog",
        }
    }

    /// A person types into it.
    pub fn is_field(&self) -> bool {
        matches!(self, Role::TextField | Role::SearchField | Role::PasswordField)
    }

    /// A press does something (everything but labels, pictures and containers).
    pub fn clickable(&self) -> bool {
        !matches!(self, Role::Heading | Role::Label | Role::Image | Role::List | Role::Menu | Role::Group | Role::Dialog)
    }
}

/// How far left of a place its words may start (a label's own padding).
const SLACK: f32 = 2.0;

/// The words drawn in `rect`, in drawing order, each once: what a button
/// says, a row's name and details. Text counts when its line's middle is
/// in `rect` and it starts there; invisible text does not.
pub fn words_in(prims: &[Prim], rect: RectF) -> String {
    words_in_except(prims, rect, &[])
}

/// [`words_in`] but for the words that start in one of `cards` (drawn
/// over `rect`: theirs, not its).
pub fn words_in_except(prims: &[Prim], rect: RectF, cards: &[RectF]) -> String {
    let at = |r: &RectF, x: f32, y: f32| x >= r.x - SLACK && x < r.x + r.w && y >= r.y && y < r.y + r.h;
    let mut out: Vec<&str> = Vec::new();
    // The clip in force where each prim is drawn: what is cut away hides nothing.
    let mut clip = None;
    for (i, p) in prims.iter().enumerate() {
        if let Prim::Clip(c) = p {
            clip = *c;
        }
        let Prim::Text { pos, text, style } = p else { continue };
        let middle = pos.1 + style.size * 0.65;
        if !at(&rect, pos.0, middle) || style.color.a <= 0.05 || cards.iter().any(|c| at(c, pos.0, middle)) || covered(&prims[i + 1..], clip, (pos.0, middle)) {
            continue;
        }
        let t = text.trim();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out.join(" ")
}

/// How solid a plate drawn later must be to hide the words under it: a
/// menu's card, not a hover's tint or a selection's wash.
const HIDES: f32 = 0.6;

/// Whether a plate or frosted glass among `later` (drawn after the words,
/// `clip` in force at their start) covers point `p`: the words under an
/// open menu are not the menu's item's, nor anything a reader can see (#881).
fn covered(later: &[Prim], mut clip: Option<RectF>, p: (f32, f32)) -> bool {
    let inside = |r: &RectF| p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h;
    let mut opacity = 1.0;
    for prim in later {
        let over = |r: &RectF, clip: Option<RectF>| inside(r) && clip.is_none_or(|c| inside(&c));
        match prim {
            Prim::Opacity(o) => opacity = *o,
            Prim::Clip(c) => clip = *c,
            Prim::Backdrop { rect, .. } if opacity >= HIDES && over(rect, clip) => return true,
            Prim::Plate { rect, style, .. } if style.top.a.min(style.bottom.a) * opacity >= HIDES && over(rect, clip) => return true,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TextStyle;
    use nova_theme::Color;

    fn text(x: f32, y: f32, s: &str, alpha: f32) -> Prim {
        Prim::Text { pos: (x, y), text: s.into(), style: TextStyle { size: 13.0, weight: 400, color: Color::WHITE.with_alpha(alpha), mono: false, read: 0, tracking: 0.0, italic: false } }
    }

    #[test]
    fn text_effect_does_not_change_available_words() {
        let run = text(10.0, 5.0, "Новый текст", 1.0);
        let area = RectF::new(0.0, 0.0, 200.0, 100.0);
        assert_eq!(words_in(std::slice::from_ref(&run), area),
            words_in(&[Prim::TextEffect { blur: 9.0 }, run, Prim::TextEffect { blur: 0.0 }], area));
    }

    #[test]
    fn the_words_inside_a_place_name_it() {
        let prims = [text(10.0, 5.0, "Документы", 1.0), text(120.0, 5.0, "Папка", 1.0), text(10.0, 40.0, "Музыка", 1.0), text(12.0, 5.0, "призрак", 0.0)];
        assert_eq!(words_in(&prims, RectF::new(0.0, 0.0, 200.0, 30.0)), "Документы Папка");
        assert_eq!(words_in(&prims, RectF::new(0.0, 30.0, 200.0, 30.0)), "Музыка");
        assert_eq!(words_in(&prims, RectF::new(300.0, 0.0, 50.0, 30.0)), "", "nothing drawn there");
    }

    #[test]
    fn the_same_words_twice_are_said_once() {
        let prims = [text(0.0, 0.0, "Ок", 1.0), text(0.0, 0.0, " Ок ", 1.0)];
        assert_eq!(words_in(&prims, RectF::new(0.0, 0.0, 50.0, 20.0)), "Ок");
    }

    #[test]
    fn words_under_a_card_drawn_later_are_not_its_items() {
        let card = |a: f32| Prim::Plate { id: "menu".into(), rect: RectF::new(0.0, 0.0, 200.0, 60.0), style: crate::PlateStyle::fill(8.0, Color::WHITE.with_alpha(a), Color::WHITE.with_alpha(a)) };
        let item = RectF::new(0.0, 0.0, 200.0, 30.0);
        // The transcript's «399», then the menu over it with its item «Codex».
        let prims = [text(10.0, 5.0, "399", 1.0), card(1.0), text(40.0, 5.0, "Codex", 1.0)];
        assert_eq!(words_in(&prims, item), "Codex");
        let tint = [text(10.0, 5.0, "Сайт", 1.0), card(0.1)];
        assert_eq!(words_in(&tint, item), "Сайт", "a hover's tint over a row hides nothing");
        let fading = [text(10.0, 5.0, "Сайт", 1.0), Prim::Opacity(0.0), card(1.0), Prim::Opacity(1.0)];
        assert_eq!(words_in(&fading, item), "Сайт", "a card faded out hides nothing");
        let cut = [text(10.0, 5.0, "Сайт", 1.0), Prim::Clip(Some(RectF::new(0.0, 40.0, 200.0, 100.0))), card(1.0), Prim::Clip(None)];
        assert_eq!(words_in(&cut, item), "Сайт", "a bubble scrolled up under the header is cut away there");
    }

    #[test]
    fn roles_read_as_atspi_names() {
        assert_eq!(Role::Button.atspi(), "button");
        assert_eq!(Role::SearchField.atspi(), "entry");
        assert_eq!(Role::ListItem.atspi(), "list item");
        assert!(Role::PasswordField.is_field() && !Role::Button.is_field());
        assert!(Role::Tab.clickable() && !Role::Heading.clickable());
    }
}

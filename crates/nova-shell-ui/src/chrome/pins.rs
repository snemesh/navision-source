// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pinned windows in the top bar: a pill of their own left of the tray,
//! an icon a window with its desktop's number on it. A click (or
//! Super+1…9) goes to the window on its desktop; a pin whose window is
//! closed is pale. While a window is dragged up into the bar the pill
//! offers a slot to drop it in. What a click does is the compositor's.

use super::top_bar::{line, Line};
use super::tray::{letter, TRAY_ICON};
use super::*;

/// The capsule around an icon, as the tray's.
const CELL: f32 = 26.0;
const GAP: f32 = 2.0;
/// Between the pill's edge and the first capsule.
const PAD: f32 = 5.0;
/// Between this pill and the tray's.
const APART: f32 = 8.0;
/// The desktop's number: a disc at the icon's lower right.
const BADGE: f32 = 11.0;
/// How faint a pin is whose window is closed.
const PALE: f32 = 0.4;

/// What the bar shows of one pinned window.
#[derive(Debug, Clone, PartialEq)]
pub struct PinView {
    /// The app's icon; `None`: the first letter of `name` on a tile.
    pub icon: Option<Bitmap>,
    pub name: String,
    /// The desktop (index) the window is on.
    pub desk: usize,
    /// Its window is open; a closed one's pin is pale.
    pub live: bool,
}

/// A window dragged by its title bar, as the pill sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PinDrop {
    #[default]
    None,
    /// It is up in the bar: the pill shows a slot for it.
    Offered,
    /// Over the slot: let go, and it is pinned.
    Over,
}

/// The pill of pins ending [`APART`] left of `right_x` (where the tray's
/// pill, or the right one, begins); an empty rect at `right_x` when
/// nothing is pinned and nothing offered.
pub(super) fn pins_pill(c: &mut Ctx, right_x: f32) -> RectF {
    let slot = c.input.pin_drop != PinDrop::None;
    let n = c.input.pins.len() + usize::from(slot);
    let Line { y, h, mid } = line(c);
    if n == 0 {
        return RectF::new(right_x, y, 0.0, h);
    }
    let w = 2.0 * PAD + n as f32 * CELL + (n - 1) as f32 * GAP;
    let pill = RectF::new(right_x - APART - w, y, w, h);
    c.glass_pane("bar-pins", pill, h / 2.0, &c.glass_drops());
    let lit = BarLit::of(c.input).pin;
    let mut x = pill.x + PAD;
    for (i, p) in c.input.pins.iter().enumerate() {
        let cell = RectF::new(x, mid - 12.0, CELL, 24.0);
        let action = Action::Pin(i);
        let hit = RectF::new(x - GAP / 2.0, y, CELL + GAP, h);
        if lit == Some(i) || c.hovered(hit, &action) {
            c.hover_plate(format!("bar-pin-{i}-hover"), cell);
        }
        let from = c.prims.len();
        let picture = RectF::new(x + (CELL - TRAY_ICON) / 2.0, mid - TRAY_ICON / 2.0, TRAY_ICON, TRAY_ICON);
        match &p.icon {
            Some(bitmap) => c.prims.push(Prim::Bitmap { rect: picture, bitmap: bitmap.clone(), src: None }),
            None => letter(c, &format!("bar-pin-{i}"), &p.name, picture),
        }
        if !p.live {
            c.fade_from(from, PALE);
        }
        // The number stays clear on a pale pin.
        badge(c, i, p.desk, picture);
        // Said by its window, not by the badge's digit and the tile's letter (#621).
        c.names.push((hit, label(p)));
        c.hits.push(Hit { rect: hit, action });
        x += CELL + GAP;
    }
    if slot {
        let cell = RectF::new(x, mid - 12.0, CELL, 24.0);
        let accent = c.accent()[0];
        let over = c.input.pin_drop == PinDrop::Over;
        let fill = if over { accent.with_alpha(0.28) } else { accent.with_alpha(0.12) };
        c.plate("bar-pin-slot", cell, PlateStyle { rim: accent, ..PlateStyle::fill(cell.h / 2.0, fill, fill) });
        let plus = RectF::new(cell.x + (CELL - 12.0) / 2.0, mid - 6.0, 12.0, 12.0);
        c.icon(plus, Icon::Plus, accent);
        // The whole pill takes the drop, over the pins' own hits (the
        // last pushed is the topmost): a window let go over a pin is pinned too.
        c.hits.push(Hit { rect: pill, action: Action::PinDrop });
    }
    pill
}

/// What a screen reader says of pin `p`: its window and its desktop.
fn label(p: &PinView) -> String {
    let closed = if p.live { "" } else { ", окно закрыто" };
    format!("Закреплённое окно «{}», рабочий стол {}{closed}", p.name, p.desk + 1)
}

/// The desktop's number at the lower right of the icon `r`.
fn badge(c: &mut Ctx, i: usize, desk: usize, r: RectF) {
    let disc = RectF::new(r.x + r.w - BADGE + 3.0, r.y + r.h - BADGE + 3.0, BADGE, BADGE);
    let (fill, ink) = (c.text_color(), c.pal().window);
    c.plate(format!("bar-pin-{i}-desk"), disc, PlateStyle::fill(BADGE / 2.0, fill, fill));
    let digit = (desk + 1).to_string();
    let style = c.ts(8.0, 700, ink);
    // Centered by eye, as the tray's letter: a digit is ~0.6 em.
    c.text((disc.x + (BADGE - 8.0 * 0.6 * digit.len() as f32) / 2.0, disc.y + (BADGE - 8.0 * 1.3) / 2.0), digit, style);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn pins() -> Vec<PinView> {
        vec![
            PinView { icon: Some(Bitmap::new(1, 1, vec![255; 4])), name: "Claude".into(), desk: 0, live: true },
            PinView { icon: None, name: "Telegram".into(), desk: 2, live: false },
        ]
    }

    #[test]
    fn pins_sit_in_a_pill_left_of_the_tray_with_their_desktops() {
        let t = theme();
        let none = build(&input(&t, &[]), &mut Mono);
        assert!(plate(&none, "bar-pins").is_none(), "nothing pinned: no pill");
        let (pins, tray) = (pins(), vec![TrayIcon { id: 3, icon: None, name: "nm-applet".into() }]);
        let s = build(&ShellInput { pins: &pins, tray: &tray, ..input(&t, &[]) }, &mut Mono);
        let (pill, tray) = (plate(&s, "bar-pins").unwrap(), plate(&s, "bar-tray").unwrap());
        assert_eq!(pill.x + pill.w + APART, tray.x);
        assert_eq!(pill.w, 2.0 * PAD + 2.0 * CELL + GAP);
        assert!(s.hits.iter().any(|h| h.action == Action::Pin(0)) && s.hits.iter().any(|h| h.action == Action::Pin(1)));
        assert!(texts(&s).contains(&"1") && texts(&s).contains(&"3"), "each wears its desktop's number");
        assert!(plate(&s, "bar-pin-1-letter").is_some(), "no icon: the letter");
        assert!(s.prims.contains(&Prim::Opacity(PALE)), "a closed window's pin is pale");
        let alone = build(&ShellInput { pins: &pins, ..input(&t, &[]) }, &mut Mono);
        let (pill, right) = (plate(&alone, "bar-pins").unwrap(), plate(&alone, "bar-right").unwrap());
        assert_eq!(pill.x + pill.w + APART, right.x, "no tray: next to the right pill");
    }

    #[test]
    fn a_pin_is_said_by_its_window_and_desktop_not_by_its_badge() {
        let t = theme();
        let pins = pins();
        let s = build(&ShellInput { pins: &pins, ..input(&t, &[]) }, &mut Mono);
        let said = |i| {
            let hit = s.hits.iter().find(|h| h.action == Action::Pin(i)).unwrap();
            super::super::access::describe(&s, hit.rect, &hit.action).unwrap().1
        };
        assert_eq!(said(0), "Закреплённое окно «Claude», рабочий стол 1");
        assert_eq!(said(1), "Закреплённое окно «Telegram», рабочий стол 3, окно закрыто", "no tile letter «T», no bare digit");
    }

    #[test]
    fn a_dragged_window_is_offered_a_slot() {
        let t = theme();
        let offered = build(&ShellInput { pin_drop: PinDrop::Offered, ..input(&t, &[]) }, &mut Mono);
        let pill = plate(&offered, "bar-pins").expect("a pill for the slot, nothing pinned yet");
        assert_eq!(pill.w, 2.0 * PAD + CELL);
        let drop = offered.hits.iter().find(|h| h.action == Action::PinDrop).expect("the slot takes the drop").rect;
        assert_eq!(drop, pill);
        // Layer slots let the pointer through where no panel of another program is.
        let first = |s: &Scene, x: f32, y: f32| s.hits_under(x, y).find(|h| !matches!(h.action, Action::Layers(_))).map(|h| h.action.clone());
        assert_eq!(first(&offered, pill.x + 1.0, pill.y + 1.0), Some(Action::PinDrop), "first under the pointer");
        assert!(plate(&offered, "bar-pin-slot").is_some());
        let pins = pins();
        let over = build(&ShellInput { pins: &pins, pin_drop: PinDrop::Over, ..input(&t, &[]) }, &mut Mono);
        let pill = plate(&over, "bar-pins").unwrap();
        assert_eq!(pill.w, 2.0 * PAD + 3.0 * CELL + 2.0 * GAP);
        assert_eq!(first(&over, pill.x + PAD + 2.0, pill.y + 2.0), Some(Action::PinDrop), "let go over a pin: pinned too");
    }

    #[test]
    fn a_pin_lights_up_under_the_pointer_and_the_minimal_bar_takes_it_away() {
        let t = theme();
        let pins = pins();
        let s = build(&ShellInput { pins: &pins, ..input(&t, &[]) }, &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == Action::Pin(1)).unwrap().clone();
        assert!(highlights(&hit.action));
        let lit = build(&ShellInput { pins: &pins, hover: Some(&hit), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&lit, "bar-pin-1-hover").is_some() && plate(&lit, "bar-pin-0-hover").is_none());
        let min = build(&ShellInput { pins: &pins, bar_away: Away::GONE, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&min, "bar-pins").is_none() && !min.hits.iter().any(|h| matches!(h.action, Action::Pin(_))));
    }
}

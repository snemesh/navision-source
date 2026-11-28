// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tray in the top bar: programs without a window (Telegram closed «to
//! the tray», nm-applet) as icons in a pill of their own, left of the right
//! pill. Each icon is a bar button: a capsule lights up under the pointer,
//! and stays lit while the icon's menu is open. What a click does is the
//! compositor's (activate, menu, the wheel).

use super::top_bar::{line, Line};
use super::*;

/// The icon's side, logical pixels: the compositor asks `nova-trayd` for
/// pictures of this size at the monitors' scale.
pub const TRAY_ICON: f32 = 18.0;
/// The hover capsule around an icon (`.pill button`: 24 high).
const CELL: f32 = 26.0;
const GAP: f32 = 2.0;
/// Between the pill's edge and the first capsule.
const PAD: f32 = 5.0;
/// Between the tray's pill and the right one.
const APART: f32 = 8.0;

/// What the bar shows of one program in the tray (a shown one: passive
/// icons are left out by the compositor).
#[derive(Debug, Clone, PartialEq)]
pub struct TrayIcon {
    pub id: u64,
    /// `None`: the first letter of `name` on a tile, as the launcher does.
    pub icon: Option<Bitmap>,
    pub name: String,
}

/// How many cells a pill no wider than `room` holds.
fn cells(room: f32) -> usize {
    ((room - 2.0 * PAD + GAP) / (CELL + GAP)).max(0.0) as usize
}

/// The pill of tray icons ending [`APART`] left of `right_x`, where the
/// right pill begins, and starting no further left than `left`, where the
/// middle of the bar ends; an empty rect at `right_x` when nothing is in
/// the tray. Icons there is no room for are counted in the pill's first
/// cell, «+3» (#1037): before, the pill ran on over the clock. That cell
/// is a button ([`Action::TrayMore`]): the tray turns to them.
pub(super) fn tray_pill(c: &mut Ctx, right_x: f32, left: f32) -> RectF {
    let all = c.input.tray.len();
    let Line { y, h, mid } = line(c);
    if all == 0 {
        return RectF::new(right_x, y, 0.0, h);
    }
    let room = cells(right_x - APART - left).max(2);
    // The newest are the last: they stay, the count stands for the oldest.
    let hidden = if all > room { all - (room - 1) } else { 0 };
    let n = all - hidden + usize::from(hidden > 0);
    let w = 2.0 * PAD + n as f32 * CELL + (n - 1) as f32 * GAP;
    let pill = RectF::new(right_x - APART - w, y, w, h);
    c.glass_pane("bar-tray", pill, h / 2.0, &c.glass_drops());
    // A menu opened from a pin lights the pin.
    let lit = BarLit::of(c.input).tray;
    let mut x = pill.x + PAD;
    if hidden > 0 {
        let style = c.ts(11.0, 600, c.text2());
        let text = format!("+{hidden}");
        // Centered by eye, as the letter tile's: the measure is not at hand here.
        let tw = text.chars().count() as f32 * 11.0 * 0.58;
        // A bar button like the icons: a click turns the tray to the ones
        // left out (the compositor shows them in place of these).
        let action = Action::TrayMore(hidden);
        let hit = RectF::new(x - GAP / 2.0, y, CELL + GAP, h);
        if c.hovered(hit, &action) {
            c.hover_plate("bar-tray-more-hover", RectF::new(x, mid - 12.0, CELL, 24.0));
        }
        c.text((x + (CELL - tw) / 2.0, mid - 11.0 * 1.3 / 2.0), text, style);
        c.names.push((hit, format!("Ещё значков в трее: {hidden}")));
        c.hits.push(Hit { rect: hit, action });
        x += CELL + GAP;
    }
    for t in &c.input.tray[hidden..] {
        let cell = RectF::new(x, mid - 12.0, CELL, 24.0);
        let action = Action::Tray(t.id);
        // The hit spans the bar's height, as the other bar buttons do.
        let hit = RectF::new(x - GAP / 2.0, y, CELL + GAP, h);
        if lit == Some(t.id) || c.hovered(hit, &action) {
            c.hover_plate(format!("bar-tray-{}-hover", t.id), cell);
        }
        let picture = RectF::new(x + (CELL - TRAY_ICON) / 2.0, mid - TRAY_ICON / 2.0, TRAY_ICON, TRAY_ICON);
        match &t.icon {
            Some(bitmap) => c.prims.push(Prim::Bitmap { rect: picture, bitmap: bitmap.clone(), src: None }),
            None => letter(c, &format!("bar-tray-{}", t.id), &t.name, picture),
        }
        // Said by its program, not by the tile's letter.
        if !t.name.is_empty() {
            c.names.push((hit, t.name.clone()));
        }
        c.hits.push(Hit { rect: hit, action });
        x += CELL + GAP;
    }
    pill
}

/// An icon that could not be decoded: `name`'s first letter on a tile,
/// the plate `{id}-letter`.
pub(super) fn letter(c: &mut Ctx, id: &str, name: &str, r: RectF) {
    let fill = letter_fill(c.input.theme, name);
    c.plate(format!("{id}-letter"), r, PlateStyle::fill(5.0, fill[0], fill[1]));
    let letter: String = name.chars().find(|ch| ch.is_alphanumeric()).map(|ch| ch.to_uppercase().collect()).unwrap_or_else(|| "•".into());
    let style = c.ts(11.0, 600, c.on_accent());
    // Centered by eye: the measure is not at hand here, a capital is ~0.6 em.
    c.text((r.x + (r.w - 11.0 * 0.62) / 2.0, r.y + (r.h - 11.0 * 1.3) / 2.0), letter, style);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn icons() -> Vec<TrayIcon> {
        vec![
            TrayIcon { id: 3, icon: Some(Bitmap::new(1, 1, vec![255; 4])), name: "Telegram".into() },
            TrayIcon { id: 7, icon: None, name: "nm-applet".into() },
        ]
    }

    #[test]
    fn icons_sit_in_a_pill_left_of_the_right_one() {
        let t = theme();
        let none = build(&input(&t, &[]), &mut Mono);
        assert!(plate(&none, "bar-tray").is_none(), "an empty tray draws nothing");
        let tray = icons();
        let s = build(&ShellInput { tray: &tray, ..input(&t, &[]) }, &mut Mono);
        let (pill, right) = (plate(&s, "bar-tray").unwrap(), plate(&s, "bar-right").unwrap());
        assert_eq!(pill.x + pill.w + APART, right.x);
        assert_eq!(pill.w, 2.0 * PAD + 2.0 * CELL + GAP);
        let hit = s.hits.iter().find(|h| h.action == Action::Tray(3)).expect("the icon takes clicks").rect;
        assert!(hit.x >= pill.x && hit.x + hit.w <= pill.x + pill.w + GAP && hit.h == pill.h);
        let pictures: Vec<RectF> = s.prims.iter().filter_map(|p| match p { Prim::Bitmap { rect, .. } => Some(*rect), _ => None }).collect();
        assert!(pictures.iter().any(|r| r.w == TRAY_ICON && r.x > hit.x && r.x + r.w < hit.x + hit.w), "its picture: {pictures:?}");
        assert!(plate(&s, "bar-tray-7-letter").is_some() && texts(&s).contains(&"N"), "no picture: the letter tile");
        let said = |id| {
            let h = s.hits.iter().find(|h| h.action == Action::Tray(id)).unwrap();
            super::super::access::describe(&s, h.rect, &h.action).unwrap().1
        };
        assert_eq!((said(3).as_str(), said(7).as_str()), ("Telegram", "nm-applet"), "said by the program, not the tile's letter");
    }

    /// #1037: a tray of more icons than the bar has room for.
    #[test]
    fn a_tray_too_long_for_the_bar_counts_the_icons_it_leaves_out() {
        let t = theme();
        let many: Vec<TrayIcon> = (0..60).map(|i| TrayIcon { id: i, icon: None, name: format!("p{i}") }).collect();
        let s = build(&ShellInput { tray: &many, ..input(&t, &[]) }, &mut Mono);
        let (pill, center) = (plate(&s, "bar-tray").unwrap(), plate(&s, "bar-center").unwrap());
        assert!(pill.x >= center.x + center.w, "clear of the middle: {pill:?} and {center:?}");
        let shown: Vec<u64> = s.hits.iter().filter_map(|h| match h.action { Action::Tray(id) => Some(id), _ => None }).collect();
        assert!(shown.len() < 60 && shown.contains(&59) && shown.iter().min() == Some(&(60 - shown.len() as u64)), "the newest stay: {shown:?}");
        assert!(texts(&s).contains(&format!("+{}", 60 - shown.len()).as_str()), "the rest are counted: {:?}", texts(&s));
        let more = s.hits.iter().find(|h| matches!(h.action, Action::TrayMore(_))).expect("the count takes clicks");
        assert_eq!(more.action, Action::TrayMore(60 - shown.len()), "and says how many it turns to");
        assert!(highlights(&more.action) && more.rect.x >= pill.x - GAP && more.rect.x + more.rect.w <= pill.x + pill.w);
        // A tray that fits shows all, without a count.
        let few = icons();
        let s = build(&ShellInput { tray: &few, ..input(&t, &[]) }, &mut Mono);
        assert!(!texts(&s).iter().any(|t| t.starts_with('+')) && !s.hits.iter().any(|h| matches!(h.action, Action::TrayMore(_))));
    }

    #[test]
    fn an_icon_lights_up_under_the_pointer_and_while_its_menu_is_open() {
        let t = theme();
        let tray = icons();
        let s = build(&ShellInput { tray: &tray, ..input(&t, &[]) }, &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == Action::Tray(7)).unwrap().clone();
        assert!(highlights(&hit.action));
        let lit = build(&ShellInput { tray: &tray, hover: Some(&hit), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&lit, "bar-tray-7-hover").is_some() && plate(&lit, "bar-tray-3-hover").is_none());
        let menu = nova_tray::Menu::default();
        let open = build(&ShellInput { tray: &tray, tray_menu: Some(TrayMenuView { item: 3, pin: None, menu: &menu, open: &[] }), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&open, "bar-tray-3-hover").is_some(), "lit while its menu is open");
    }

    #[test]
    fn the_minimal_bar_takes_the_tray_away() {
        let t = theme();
        let tray = icons();
        let min = build(&ShellInput { tray: &tray, bar_away: Away::GONE, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&min, "bar-tray").is_none() && !min.hits.iter().any(|h| matches!(h.action, Action::Tray(_))));
    }
}

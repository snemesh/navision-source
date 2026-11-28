// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Раскладка плиток» of Стол и Док: a row per desktop with three pop-up
//! buttons — its layout, how many windows its master area holds, the
//! master's share of the screen — as the window menu and the tiling keys
//! set them; a number the layout does not read shows as «—». The open menu
//! goes over the page ([`super::super::picker::list`]).

use super::super::picker::{self, pk};
use super::*;
use nova_settings::{DeskTile, TileMenu, TILE_MASTERS, TILE_RATIOS};

/// Between the buttons of a row.
const GAP: f32 = 8.0;
/// The words of a number the layout does not read.
const NONE: &str = "—";

fn masters_label(n: usize) -> String {
    format!("Главных: {n}")
}

fn ratio_label(r: u8) -> String {
    format!("{r} %")
}

/// The place of the choice nearest `value` in `list`: a number the keys set
/// past Settings' choices ticks the nearest one.
fn nearest<T: Copy + Into<f32>>(list: &[T], value: T) -> usize {
    let v: f32 = value.into();
    (0..list.len()).min_by(|&a, &b| (list[a].into() - v).abs().total_cmp(&(list[b].into() - v).abs())).unwrap_or(0)
}

/// What a desktop's row says under its name.
fn sub(d: &DeskTile) -> &'static str {
    if d.tiled {
        "Окна в плитках"
    } else {
        "Окна лежат свободно: раскладка встанет, когда стол перейдёт в плитки"
    }
}

/// Where the desktops' buttons went, for the menu drawn over the page last.
#[derive(Default)]
pub(super) struct Menu {
    anchors: Vec<[RectF; 3]>,
}

/// The labels of the three menus' choices.
fn choices(v: &DockModel) -> [Vec<String>; 3] {
    [
        v.layouts.iter().map(|l| l.title.clone()).collect(),
        TILE_MASTERS.iter().map(|n| masters_label(*n)).collect(),
        TILE_RATIOS.iter().map(|r| ratio_label(*r)).collect(),
    ]
}

/// The group of desktops from `y`, its footnote under it: the y under both,
/// and where its buttons are for [`menu`].
pub(super) fn draw(v: &DockModel, c: &mut Ctx, x: f32, y: f32, w: f32, bottom: f32, m: &mut dyn Measure) -> (f32, Menu) {
    let [titles, masters, ratios] = choices(v);
    let widths = [picker::width(c, &titles, m), picker::width(c, &masters, m), picker::width(c, &ratios, m)];
    let space = widths.iter().sum::<f32>() + 2.0 * GAP;
    let y = c.group_title(x, y, "Раскладка плиток");
    let mut g = Group::new(c, "set-tiles-group", x, y, w);
    let names: Vec<String> = (0..v.desks.len()).map(|i| format!("Стол {}", i + 1)).collect();
    let beside = v.desks.iter().zip(&names).all(|(d, n)| g.fits_beside(c, n, sub(d), space, m));
    let mut anchors = Vec::with_capacity(v.desks.len());
    for (i, d) in v.desks.iter().enumerate() {
        let id = format!("set-tiles-{i}");
        let at = g.row(c, Row::new(&id, &names[i], sub(d), Trail::Space(space, pk::H)).under(!beside), m).control;
        let layout = v.layouts.get(d.layout);
        let labels = [
            layout.map_or_else(|| NONE.to_string(), |l| l.title.clone()),
            if layout.is_some_and(|l| l.masters) { masters_label(d.masters) } else { NONE.into() },
            if layout.is_some_and(|l| l.ratio) { ratio_label(d.ratio) } else { NONE.into() },
        ];
        let menus = [TileMenu::Layout, TileMenu::Masters, TileMenu::Ratio];
        let mut bx = at.x + at.w - space;
        let mut row = [RectF::default(); 3];
        for (k, (menu, label)) in menus.into_iter().zip(&labels).enumerate() {
            let r = RectF::new(bx, at.y, widths[k], pk::H);
            row[k] = r;
            bx += widths[k] + GAP;
            if label == NONE {
                let st = c.ts(13.0, 400, c.text2());
                c.text((r.x + pk::PAD, r.y + (r.h - 13.0 * 1.3) / 2.0), NONE, st);
                continue;
            }
            let open = v.menu == Some((i, menu));
            picker::button(c, &format!("{id}-{menu:?}"), r, label, open, DockAction::Menu(i, menu).into(), m);
        }
        anchors.push(row);
    }
    let end = g.end(c);
    let note = "Раскладку стола меняют и сочетания клавиш, и меню окна; здесь видно, какая у какого стола, и её можно выбрать.";
    (c.footnotes(x, end, w, bottom, &[note], m), Menu { anchors })
}

/// The menu open over a desktop's button, when one is.
pub(super) fn menu(v: &DockModel, c: &mut Ctx, at: &Menu, m: &mut dyn Measure) {
    let Some((i, menu)) = v.menu else { return };
    let (Some(d), Some(row)) = (v.desks.get(i), at.anchors.get(i)) else { return };
    let [titles, masters, ratios] = choices(v);
    let close: Action = DockAction::CloseMenu.into();
    let id = format!("set-tiles-{i}-menu");
    match menu {
        TileMenu::Layout => {
            let pick = move |k| DockAction::Layout(i, k).into();
            picker::list(c, &id, row[0], (&titles, d.layout), &pick, close, m);
        }
        TileMenu::Masters => {
            let pick = move |k| DockAction::Masters(i, TILE_MASTERS[k]).into();
            let chosen = nearest(&TILE_MASTERS.map(|n| n as u16), d.masters.min(u16::MAX as usize) as u16);
            picker::list(c, &id, row[1], (&masters, chosen), &pick, close, m);
        }
        TileMenu::Ratio => {
            let pick = move |k| DockAction::Ratio(i, TILE_RATIOS[k]).into();
            picker::list(c, &id, row[2], (&ratios, nearest(&TILE_RATIOS, d.ratio)), &pick, close, m);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::super::testkit::*;
    use super::*;
    use nova_settings::LayoutName;

    pub(in super::super) fn layouts() -> Vec<LayoutName> {
        let l = |id: &str, title: &str, masters, ratio| LayoutName { id: id.into(), title: title.into(), masters, ratio };
        vec![l("columns", "Колонки", false, false), l("master", "Главное окно", true, true), l("centered", "По центру", true, true), l("monocle", "Одно окно", false, false)]
    }

    /// The page on a screen tall enough for all of it.
    fn scene(v: DockModel) -> Scene {
        super::super::super::tests::scene_on(&theme(), (1920.0, 2400.0), v.into())
    }

    fn desks() -> DockModel {
        let desks = vec![DeskTile { layout: 2, masters: 1, ratio: 60, tiled: true }, DeskTile { layout: 3, masters: 1, ratio: 55, tiled: false }];
        DockModel { layouts: layouts(), desks, ..Default::default() }
    }

    #[test]
    fn a_row_per_desktop_with_its_layout_and_numbers_and_a_dash_for_what_it_does_not_read() {
        let s = scene(desks());
        let texts = texts(&s);
        for want in ["Раскладка плиток", "Стол 1", "Стол 2", "По центру", "Главных: 1", "60 %", "Одно окно", NONE] {
            assert!(texts.contains(&want), "{want:?} in {texts:?}");
        }
        assert_eq!(texts.iter().filter(|t| **t == NONE).count(), 2, "Одно окно reads neither number");
        let menus: Vec<_> = s.hits.iter().filter_map(|h| match h.action {
            Action::Settings(SettingsAction::Dock(DockAction::Menu(i, m))) => Some((i, m)),
            _ => None,
        }).collect();
        assert_eq!(menus.len(), 4, "three buttons on desk 1, the layout's alone on desk 2: {menus:?}");
        assert!(menus.contains(&(1, TileMenu::Layout)));
        assert!(menus.contains(&(1, TileMenu::Layout)) && !menus.contains(&(1, TileMenu::Ratio)));
    }

    #[test]
    fn an_open_menu_offers_every_choice_and_closes_on_a_click_off_it() {
        let s = scene(DockModel { menu: Some((0, TileMenu::Layout)), ..desks() });
        for k in 0..layouts().len() {
            assert!(s.hits.iter().any(|h| h.action == DockAction::Layout(0, k).into()), "layout {k}");
        }
        let s = scene(DockModel { menu: Some((0, TileMenu::Ratio)), ..desks() });
        for r in TILE_RATIOS {
            assert!(s.hits.iter().any(|h| h.action == DockAction::Ratio(0, r).into()), "{r} %");
        }
        let s = scene(DockModel { menu: Some((0, TileMenu::Masters)), ..desks() });
        assert!(s.hits.iter().any(|h| h.action == DockAction::Masters(0, 0).into()));
    }

    #[test]
    fn a_number_off_the_choices_ticks_the_nearest() {
        assert_eq!(nearest(&TILE_RATIOS, 62), TILE_RATIOS.iter().position(|r| *r == 60).unwrap());
        assert_eq!(nearest(&TILE_RATIOS, 90), TILE_RATIOS.len() - 1);
        assert_eq!(nearest(&TILE_MASTERS.map(|n| n as u16), 9), TILE_MASTERS.len() - 1);
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menus' row of tag circles, as Finder's: on a file's menu the first
//! seven tags of the sidebar, each a circle that puts its tag on the
//! selection or takes it off (a check: all of it has the tag, a dash: some
//! of it), the one under the pointer named beside them; on a tag's menu
//! the seven colours and «none», the tag's own checked.

use super::{FileAction, F};
use nova_anim::RectF;
use nova_app::Measure;
use nova_files::{tags::Hue, FilesApp, MenuItem, TagMark};
use nova_paint::{Icon, Ids, PlateStyle};
use nova_theme::Color;

/// A circle's size and the room between circles.
const CIRCLE: f32 = 18.0;
const GAP: f32 = 8.0;
/// Where the first circle starts in its row (the rows' icons start there).
const LEFT: f32 = 12.0;

/// How wide `n` circles stand from the row's start, with the room after them.
pub(super) fn row_width(n: usize) -> f32 {
    LEFT + n as f32 * (CIRCLE + GAP) + 2.0
}

/// The row `item` (`TagRow` or `TagHues`) in `r`; `hot`: the menu's row under the pointer.
pub(super) fn circles(f: &mut F, app: &FilesApp, item: MenuItem, r: RectF, hot: Option<MenuItem>, m: &mut dyn Measure) {
    let spots: Vec<(MenuItem, Option<u32>, Mark)> = match item {
        MenuItem::TagRow => app.menu_circles().iter().enumerate().map(|(i, d)| {
            let mark = match app.tag_mark(&d.name) {
                TagMark::All => Mark::Check,
                TagMark::Some => Mark::Dash,
                TagMark::None => Mark::None,
            };
            (MenuItem::Tag(i as u8), d.hue.map(Hue::rgb), mark)
        }).collect(),
        _ => {
            let own = app.menu_tag().and_then(|d| d.hue);
            let colours = Hue::ALL.into_iter().map(Some).chain([None]);
            colours.map(|h| (MenuItem::TagHue(h), h.map(Hue::rgb), if h == own { Mark::Check } else { Mark::None })).collect()
        }
    };
    let mut x = r.x + LEFT;
    let y = r.y + (r.h - CIRCLE) / 2.0;
    for (spot, color, mark) in &spots {
        let c = RectF::new(x, y, CIRCLE, CIRCLE);
        let lit = hot == Some(*spot);
        let was = f.ids.item(Some(Ids::key(&format!("{spot:?}"))));
        if lit {
            let halo = RectF::new(c.x - 3.0, c.y - 3.0, c.w + 6.0, c.h + 6.0);
            let fill = f.accent[1].with_alpha(if f.dark { 0.36 } else { 0.22 });
            f.plate("tag-halo", halo, PlateStyle::fill(halo.w / 2.0, fill, fill));
        }
        super::sidebar::tag_dot(f, c, *color);
        let ink = if color.is_some() { Color::WHITE } else { f.text1() };
        match mark {
            Mark::Check => f.icon(RectF::new(c.x + 3.0, c.y + 3.0, 12.0, 12.0), Icon::Check, ink),
            Mark::Dash => f.plate("tag-dash", RectF::new(c.x + 5.0, c.y + 8.0, 8.0, 2.0), PlateStyle::fill(1.0, ink, ink)),
            Mark::None => {}
        }
        f.ids.item(was);
        // The hit a little larger than the circle: the room between them counts too.
        f.hit(RectF::new(c.x - GAP / 2.0, r.y, CIRCLE + GAP, r.h), FileAction::Menu(*spot));
        x += CIRCLE + GAP;
    }
    // The circle under the pointer, named: «Добавить тег «Зелёный»».
    if let Some(lit) = hot.filter(|h| spots.iter().any(|s| s.0 == *h)) {
        let st = f.ts(12.5, 500, f.text2());
        let left = x + 2.0;
        let text = super::menu::label(app, lit);
        let text = m.ellipsize(&text, (r.x + r.w - 10.0 - left).max(0.0), &st);
        f.line(left, r.y, r.h, text, st);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    None,
    Check,
    Dash,
}

#[cfg(test)]
mod tests {
    use super::super::tests::body;
    use super::*;
    use std::fs;

    #[test]
    fn the_file_menu_has_a_circle_for_each_of_the_first_seven_tags() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-tagrow-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.txt"), "a").unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.open_menu(0, 0, (300.0, 100.0));
        let b = body(&mut app);
        let circles: Vec<RectF> = b.hits.iter().filter(|h| matches!(h.action, FileAction::Menu(MenuItem::Tag(_)))).map(|h| h.rect).collect();
        assert_eq!(circles.len(), 7);
        assert!(circles.windows(2).all(|w| w[1].x > w[0].x && w[1].y == w[0].y), "one row, left to right");
        assert!(b.hits.iter().any(|h| h.action == FileAction::Menu(MenuItem::TagsMore)), "«Теги…» under them");
        fs::remove_dir_all(d).unwrap();
    }
}

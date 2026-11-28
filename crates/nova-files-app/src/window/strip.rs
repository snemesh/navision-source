// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The title strip the window takes from the compositor's frame
//! ([`crate::ui::STRIP`]): the toolbar is the title bar, and a press on it
//! where nothing is drawn moves the window (a double click maximizes it),
//! as on Finder's. While a menu is open such a press closes it instead.

use super::{under, FilesWindow};

impl FilesWindow {
    /// Whether a press at `pos` on the strip moves the window.
    pub(super) fn strip_moves(&self, pos: (f32, f32)) -> bool {
        self.app.menu.is_none() && under(&self.hits, pos).is_none()
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::{self, Body, FileAction, STRIP};
    use crate::window::FilesWindow;
    use nova_app::{App, Look, Measure, Mode, Prim, Strip, Theme};
    use nova_paint::TextStyle;
    use std::sync::Arc;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    const SIZE: (f32, f32) = (1018.0, 648.0);
    const CONTROLS: f32 = 106.0;

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    fn window(name: &str) -> FilesWindow {
        let home = std::env::temp_dir().join(format!("nova-files-strip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("projects")).unwrap();
        let mut w = FilesWindow::new(&home, Arc::new(|| {}));
        w.app.wait_idle();
        w
    }

    fn draw(w: &mut FilesWindow, theme: &Theme, strip: Option<Strip>) -> Vec<Prim> {
        draw_at(w, theme, strip, SIZE)
    }

    fn draw_at(w: &mut FilesWindow, theme: &Theme, strip: Option<Strip>, size: (f32, f32)) -> Vec<Prim> {
        let look = Look { size, theme, mode: Mode::Light, focused: true, scale: 1.0, now: std::time::Instant::now(), motion: false, strip };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    fn strip() -> Option<Strip> {
        Some(Strip { height: STRIP as f32, controls: CONTROLS })
    }

    #[test]
    fn the_toolbar_is_the_title_strip_and_clear_of_the_controls() {
        let theme = theme();
        let mut w = window("bar");
        draw(&mut w, &theme, strip());
        let rect = |what: &FileAction| w.hits.iter().find(|h| h.action == *what).map(|h| h.rect).expect("drawn");
        let more = rect(&FileAction::ActionMenu);
        let h = STRIP as f32;
        assert!((more.y + more.h / 2.0 - h / 2.0).abs() < 0.5, "centred in the strip: {more:?}");
        let right = w.hits.iter().filter(|hit| hit.rect.y + hit.rect.h <= h).map(|hit| hit.rect.x + hit.rect.w).fold(0.0, f32::max);
        assert!(right <= SIZE.0 - CONTROLS, "the controls' end of the strip is left empty: {right}");
        let content = w.hits.iter().filter(|h| matches!(h.action, FileAction::Item { .. })).map(|h| h.rect.y).fold(f32::MAX, f32::min);
        assert!(content >= h, "the list starts under the strip: {content}");
    }

    #[test]
    fn without_the_strip_the_body_starts_under_the_title_bar_as_before() {
        let theme = theme();
        let mut w = window("plain");
        draw(&mut w, &theme, None);
        let more = w.hits.iter().find(|h| h.action == FileAction::ActionMenu).map(|h| h.rect).unwrap();
        // The toolbar's row 8 px under the body's top, its buttons centred
        // in it: where they are in the strip, the strip being as much taller.
        assert!(more.y + more.h / 2.0 <= 8.0 + 18.0 + 0.5, "the toolbar at the top of the body: {more:?}");
    }

    #[test]
    fn the_empty_strip_moves_the_window_and_its_buttons_do_not() {
        let theme = theme();
        let mut w = window("moves");
        draw(&mut w, &theme, strip());
        let more = w.hits.iter().find(|h| h.action == FileAction::ActionMenu).map(|h| h.rect).unwrap();
        assert!(!w.moves_window((more.x + 4.0, more.y + 4.0)), "a button");
        // Between the folder's name and the views: nothing drawn.
        assert!(w.moves_window((SIZE.0 / 2.0 + 60.0, 4.0)));
        w.app.open_folder_menu(0, (300.0, 300.0));
        assert!(!w.moves_window((SIZE.0 / 2.0 + 60.0, 4.0)), "an open menu closes first");
    }

    #[test]
    fn the_sidebar_runs_the_full_height_under_the_strip() {
        let theme = theme();
        let mut w = window("side");
        let Body { prims, .. } = ui::files_body(&mut w.app, &mut Default::default(), SIZE, strip(), &theme, Mode::Light, "", &[], &mut Default::default(), &mut Mono);
        let panel = prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id.starts_with("f-side-") => Some(*rect),
            _ => None,
        });
        let panel = panel.expect("the sidebar's panel");
        assert!(panel.y <= 8.0 && panel.y >= 6.0, "as far from the top as from the left: {panel:?}");
    }

    /// A person's click on what does `what`: over it, down, a frame drawn
    /// while the button is held (a person holds it ~100 ms), up.
    fn click(w: &mut FilesWindow, theme: &Theme, size: (f32, f32), what: impl Fn(&FileAction) -> bool) {
        use nova_app::{Button, Cx, Event, Mods};
        let h = w.hits.iter().find(|h| what(&h.action)).map(|h| h.rect).expect("drawn");
        let pos = (h.x + h.w / 2.0, h.y + h.h / 2.0);
        let mut cx = Cx::default();
        // As a person's click: over it first, then down and up.
        w.event(&mut cx, Event::Motion { pos, mods: Mods::default() });
        w.event(&mut cx, Event::Press { pos, button: Button::Left, clicks: 1, mods: Mods::default() });
        draw_at(w, theme, strip(), size);
        w.event(&mut cx, Event::Release { pos, button: Button::Left, mods: Mods::default() });
        w.event(&mut cx, Event::Motion { pos: (pos.0 + 1.0, pos.1), mods: Mods::default() });
        draw_at(w, theme, strip(), size);
    }

    #[test]
    fn in_a_narrow_tile_more_opens_its_menu_and_search_opens_a_field() {
        use nova_files::{Focus, MenuItem, View};
        let theme = theme();
        let mut w = window("narrow");
        let size = (350.0, 600.0);
        draw_at(&mut w, &theme, strip(), size);
        click(&mut w, &theme, size, |a| matches!(a, FileAction::Overflow(_)));
        draw_at(&mut w, &theme, strip(), size);
        click(&mut w, &theme, size, |a| *a == FileAction::Menu(MenuItem::View(View::List)));
        assert_eq!(w.app.view, View::List);
        draw_at(&mut w, &theme, strip(), size);
        click(&mut w, &theme, size, |a| matches!(a, FileAction::Overflow(_)));
        draw_at(&mut w, &theme, strip(), size);
        // On the way down to «Поиск» the pointer goes over every row: none
        // opens anything over the rows under it.
        let rows: Vec<(f32, f32)> = w.hits.iter().filter(|h| matches!(h.action, FileAction::Menu(_))).map(|h| (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0)).collect();
        for pos in rows.into_iter().rev() {
            let mut cx = nova_app::Cx::default();
            w.event(&mut cx, nova_app::Event::Motion { pos, mods: Default::default() });
            draw_at(&mut w, &theme, strip(), size);
        }
        click(&mut w, &theme, size, |a| *a == FileAction::Menu(MenuItem::Search));
        assert_eq!(w.app.focus(), Some(Focus::Search), "the search has the keys");
        draw_at(&mut w, &theme, strip(), size);
        let field = w.hits.iter().find(|h| h.action == FileAction::Field(Focus::Search)).map(|h| h.rect).expect("the field in the toolbar");
        assert!(field.w > field.h && field.x >= 0.0 && field.x + field.w <= size.0, "a field inside the window: {field:?}");
    }
}

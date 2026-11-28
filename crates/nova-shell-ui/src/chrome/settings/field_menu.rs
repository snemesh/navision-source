// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A text field's own menu, as the right button opens it in macOS: cut,
//! copy, paste, select all and undo with their keys, drawn as the pop-up
//! list of Settings ([`super::picker`]) at the pointer. The window keeps
//! it open and turns a line into the field's command.

use super::*;

/// The lines of the menu, with their keys; [`Action::FieldMenu`] carries
/// the line's place here.
pub const FIELD_MENU: [&str; 5] = ["Вырезать  ⌘X", "Копировать  ⌘C", "Вставить  ⌘V", "Выделить всё  ⌘A", "Отменить  ⌘Z"];

/// The menu opened at `at`, alone in its scene: the app draws it over the
/// page and presses it first. A click off it is `FieldMenu(len)`.
pub fn build_field_menu(input: &ShellInput<'_>, at: (f32, f32), m: &mut dyn Measure) -> Scene {
    let mut c = Ctx::new(input);
    let labels: Vec<String> = FIELD_MENU.iter().map(|s| s.to_string()).collect();
    // The list drops under its anchor, right edges lined up: the anchor is
    // as wide as the list, so the menu opens right of the pointer.
    let anchor = RectF::new(at.0, at.1 - picker::pk::H - picker::pk::DROP, 190.0, picker::pk::H);
    let pick = Action::FieldMenu;
    picker::list(&mut c, "field-menu", anchor, (&labels, usize::MAX), &pick, Action::FieldMenu(FIELD_MENU.len()), m);
    c.popup = None;
    c.finish(Parts::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::testkit::*;

    #[test]
    fn the_menu_opens_at_the_pointer_with_each_line_pressable() {
        let t = theme();
        let inp = input(&t, &[]);
        let scene = build_field_menu(&inp, (300.0, 200.0), &mut Mono);
        for (i, label) in FIELD_MENU.iter().enumerate() {
            let hit = scene.hits.iter().find(|h| h.action == Action::FieldMenu(i)).expect(label);
            assert!(hit.rect.y >= 200.0 - 1.0 && hit.rect.x >= 300.0 - 10.0, "{label} at {:?}", hit.rect);
        }
        let texts: Vec<_> = scene.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"Копировать  ⌘C"), "{texts:?}");
    }
}

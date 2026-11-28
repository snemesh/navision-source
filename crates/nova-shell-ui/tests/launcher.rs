// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T21: a launcher cell is drawn from outside the crate, as the Mac draws
//! the «Программы» wave: `nova_shell_ui::launcher::{cell, Face}`.

use nova_anim::RectF;
use nova_paint::{Bitmap, Measure, TextStyle};
use nova_shell_ui::launcher::{cell, Face};
use nova_shell_ui::{Prim, ShellInput};
use nova_theme::{Mode, Theme};

struct Mono;

impl Measure for Mono {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        text.chars().count() as f32 * style.size * 0.55
    }
}

fn theme() -> Theme {
    Theme::from_json(include_str!("../../../design/tokens.json")).unwrap()
}

#[test]
fn launcher_cell_and_face_are_reachable_from_outside() {
    let t = theme();
    let input = ShellInput::bare((1280.0, 800.0), RectF::new(0.0, 0.0, 1280.0, 800.0), &t, Mode::Light, false);
    let icon = RectF::new(20.0, 64.0, 52.0, 52.0);
    let bitmap = Bitmap::new(1, 1, vec![255; 4]);
    let got = cell(&input, "apps-0", &Face::Picture(bitmap.clone()), icon, &mut Mono);
    assert_eq!(got, vec![Prim::Bitmap { rect: icon, bitmap, src: None }]);
    let letter = cell(&input, "apps-1", &Face::Letter { letter: "Ф".into(), fill: t.accent.chosen }, icon, &mut Mono);
    assert!(letter.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "Ф")), "the letter is drawn: {letter:?}");
}

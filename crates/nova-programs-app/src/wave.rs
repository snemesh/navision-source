// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The icons' wave when the window's viewer runs it itself
//! (`Hint::Wave`): the grid is drawn at rest, and each icon's cell goes
//! with the frame — its row and column, its icon at rest, its face and its
//! prims in the frame's list — for the viewer to draw with the launcher's
//! own `Wave::of` and `launcher::cell`.

use nova_app::{Measure, Prim};
use nova_paint::hint::{self, Face, Hint, WaveCell};
use nova_shell_ui::launcher::{self, letter_fill, own_face};
use nova_shell_ui::{LauncherApp, ShellInput};

/// Puts `Hint::Wave` for the grid at rest `prims`, which begin at `at` in
/// the frame's list, `t` seconds into the wave: a cell for each program of
/// `apps` the grid shows, in the order drawn. The window waves once, when
/// it first shows its icons: one event.
pub(crate) fn put(input: &ShellInput<'_>, apps: &[LauncherApp], show_hidden: bool, prims: &[Prim], at: usize, t: f32, m: &mut dyn Measure) {
    match cells(input, apps, show_hidden, prims, at, m) {
        Some(cells) => hint::put(Hint::Wave { event: 1, ago_ms: (t * 1000.0).round() as u32, cells }),
        None => tracing::warn!(programs = apps.len(), "programs: an icon is not in the grid as the launcher draws it; no wave hinted"),
    }
}

/// The cells of the grid at rest `prims`; `None` when an icon is not
/// there as `launcher::cell` draws it.
fn cells(input: &ShellInput<'_>, apps: &[LauncherApp], show_hidden: bool, prims: &[Prim], at: usize, m: &mut dyn Measure) -> Option<Vec<WaveCell>> {
    let theme = input.theme;
    let (mut cells, mut from, mut top) = (Vec::new(), 0, None);
    let (mut row, mut col) = (0u16, 0u16);
    for (i, app) in apps.iter().enumerate().filter(|(_, app)| show_hidden || !app.hidden) {
        let id = format!("apps-{i}");
        // The launcher's own faces (launcher.rs `launcher_body`).
        let (face, drawn) = match (&app.icon, own_face(theme, &app.app_id)) {
            (Some(bitmap), _) => (Face::picture(bitmap), launcher::Face::Picture(bitmap.clone())),
            (None, Some(own)) => (Face::Own { icon: own.icon, fill: own.fill, fg: own.fg }, launcher::Face::Own { icon: own.icon, fill: own.fill, fg: own.fg }),
            (None, None) => {
                let letter: String = app.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                let fill = letter_fill(theme, &app.name);
                (Face::Letter { letter: letter.clone(), fill }, launcher::Face::Letter { letter, fill })
            }
        };
        // Its icon at rest: the picture, or its tile's plate.
        let rect = prims[from..].iter().find_map(|prim| match (prim, &drawn) {
            (Prim::Bitmap { rect, bitmap, .. }, launcher::Face::Picture(own)) if bitmap == own => Some(*rect),
            (Prim::Plate { id: plate, rect, .. }, launcher::Face::Own { .. } | launcher::Face::Letter { .. }) if *plate == id => Some(*rect),
            _ => None,
        })?;
        let icon = launcher::cell(input, &id, &drawn, rect, m);
        let start = (from..prims.len()).find(|&p| prims[p..].starts_with(&icon))?;
        // To its name, after its icon (and a hidden one's veil).
        let end = (start + icon.len()..prims.len()).find(|&p| matches!(prims[p], Prim::Text { .. }))? + 1;
        // A row is the icons of one top at rest.
        match top {
            Some(y) if y < rect.y => (row, col) = (row + 1, 0),
            Some(_) => col += 1,
            None => {}
        }
        top = Some(rect.y);
        cells.push(WaveCell { range: ((at + start) as u32, (at + end) as u32), row, col, rect, id, face });
        from = end;
    }
    Some(cells)
}

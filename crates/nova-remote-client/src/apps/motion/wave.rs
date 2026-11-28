// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The launcher's icons coming in as a wave (`Hint::Wave`). It lies on
//! its frame when every cell's range does. The server draws the grid at
//! rest; the client runs the wave on its own clock from the frame's coming
//! (its first draw after it), `ago_ms` on, each cell's icon redrawn by the
//! launcher's own `cell` at its size then (`Wave::of`); the server's next
//! frames carry the same event, which goes on rather than over again.

use super::{point, range, span, Paint, Skip};
use nova_anim::{clock, RectF};
use nova_paint::hint::{self, HintKind, WaveCell};
use nova_paint::{Measure, Prim};
use nova_remote_protocol::blob::BlobId;
use nova_remote_protocol::scene::BitmapRef;
use nova_remote_protocol::surface::Hint;
use nova_shell_ui::launcher::{self, Face, Wave};
use nova_shell_ui::ShellInput;
use std::ops::Range;
use std::time::Instant;

/// Whether every cell lies in a list of `len` pieces; the first that does
/// not is said.
pub(super) fn lies(cells: &[WaveCell], len: usize) -> Result<(), Skip> {
    cells.iter().try_for_each(|cell| range(HintKind::Wave, cell.range, len))
}

/// One cell of the wave as the client draws it: the hint's cell, its face
/// resolved to what the launcher draws (a picture by its bitmap).
/// `range`: its positions in the frame at rest, from the first prim of its
/// icon to its name; `rect`: its icon at rest; `id`: its tile's
/// (`apps-{i}`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cell {
    pub range: (u32, u32),
    pub row: u16,
    pub col: u16,
    pub rect: RectF,
    pub id: String,
    pub face: Face,
}

impl Cell {
    /// The hint's `cell`, its picture taken by its hash from `bitmap`;
    /// `None` while the picture is not here.
    fn of(cell: &WaveCell, bitmap: &mut dyn FnMut(&BitmapRef) -> Option<nova_paint::Bitmap>) -> Option<Self> {
        let face = match &cell.face {
            hint::Face::Picture { blob, width, height } => Face::Picture(bitmap(&BitmapRef { width: *width, height: *height, blob: BlobId(*blob) })?),
            hint::Face::Own { icon, fill, fg } => Face::Own { icon: *icon, fill: *fill, fg: *fg },
            hint::Face::Letter { letter, fill } => Face::Letter { letter: letter.clone(), fill: *fill },
        };
        Some(Cell { range: cell.range, row: cell.row, col: cell.col, rect: cell.rect, id: cell.id.clone(), face })
    }
}

/// [`at_placed`] of the frame at rest `prims`, each at its index as its
/// position.
#[cfg(test)]
pub(crate) fn at(t: f32, cells: &[Cell], prims: &mut Vec<Prim>, input: &ShellInput<'_>, m: &mut dyn Measure) {
    let mut placed: Vec<(u32, Prim)> = (0..).zip(std::mem::take(prims)).collect();
    at_placed(t, cells, &mut placed, input, m);
    prims.extend(placed.into_iter().map(|(_, prim)| prim));
}

/// The frame at rest `prims` as the launcher draws it `t` seconds into
/// its wave: each cell's icon redrawn by `nova_shell_ui::launcher::cell`
/// for its size then, under its fade, `Opacity(1.0)` after the last. A
/// cell that begins before the one before it ends (not as the launcher
/// lays them out) stays at rest. Each prim is at its position in the
/// frame's list, ascending: a cell's range counts these positions, so a
/// prim left out before it (a picture not here yet) shifts none. A prim
/// the wave puts in has no position (`u32::MAX`).
#[allow(clippy::ptr_arg)] // a `Vec`: the wave puts prims in
fn at_placed(t: f32, cells: &[Cell], prims: &mut Vec<(u32, Prim)>, input: &ShellInput<'_>, m: &mut dyn Measure) {
    let wave = Wave { t };
    let rest = std::mem::take(prims);
    let (mut from, mut waved) = (0, false);
    for cell in cells {
        let Range { start, end } = span(&rest, cell.range);
        if start < from {
            continue;
        }
        prims.extend_from_slice(&rest[from..start]);
        let (k, alpha) = wave.of(cell.row as usize, cell.col as usize);
        let icon = launcher::scaled(cell.rect, k);
        // As many prims at any size as at rest: the rest of the cell
        // follows them (a hidden program's veil, its name).
        let drawn = launcher::cell(input, &cell.id, &cell.face, icon, m);
        let after = point(&rest, cell.range.0.saturating_add(drawn.len() as u32).min(cell.range.1));
        prims.push((u32::MAX, Prim::Opacity(alpha)));
        prims.extend(drawn.into_iter().map(|prim| (u32::MAX, prim)));
        // The veil lies over the icon as it is now (launcher.rs `veil`).
        let veil = format!("apps-veil-{}", cell.id.trim_start_matches("apps-"));
        let over = RectF::new(icon.x - 1.0, icon.y - 1.0, icon.w + 2.0, icon.h + 2.0);
        prims.extend(rest[after..end].iter().cloned().map(|(at, prim)| match prim {
            Prim::Plate { id, style, .. } if id == veil => (at, Prim::Plate { id, rect: over, style }),
            prim => (at, prim),
        }));
        (from, waved) = (end, true);
    }
    if waved {
        prims.push((u32::MAX, Prim::Opacity(1.0)));
    }
    prims.extend_from_slice(&rest[from..]);
}

/// The wave running on the Mac's clock: its event, when it came and how
/// far the server's was then (seconds).
#[derive(Debug)]
struct Run {
    event: u32,
    came: Instant,
    ago: f32,
}

impl Run {
    /// Seconds into the wave at `now`.
    fn t(&self, now: Instant) -> f32 {
        self.ago + clock::between(self.came, now)
    }
}

/// The launcher's wave in one window.
#[derive(Debug, Default)]
pub(super) struct Clock {
    run: Option<Run>,
}

impl Clock {
    /// `prims` (the frame at rest, each at its position in its list) as
    /// the wave among the `laid` hints draws it at `now` with `paint`;
    /// without it the grid stays at rest. A new event starts its clock here.
    pub(super) fn frame(&mut self, laid: &[Hint], prims: &mut Vec<(u32, Prim)>, now: Instant, paint: Option<&mut Paint<'_>>) {
        let Some(Hint::Wave { event, ago_ms, cells }) = laid.iter().find(|h| h.kind() == HintKind::Wave) else {
            self.run = None;
            return;
        };
        if !matches!(&self.run, Some(run) if run.event == *event) {
            self.run = Some(Run { event: *event, came: now, ago: seconds(*ago_ms) });
        }
        let (Some(run), Some(paint)) = (&self.run, paint) else { return };
        let t = run.t(now);
        if t >= Wave::SECS {
            return;
        }
        let cells: Vec<Cell> = cells.iter().filter_map(|cell| Cell::of(cell, paint.bitmap)).collect();
        let input = ShellInput::bare(paint.size, RectF::new(0.0, 0.0, paint.size.0, paint.size.1), paint.theme, paint.mode, false);
        at_placed(t, &cells, prims, &input, paint.m);
    }

    /// Whether the wave among the `laid` hints moves at `now`.
    pub(super) fn moving(&self, laid: &[Hint], now: Instant) -> bool {
        let Some(Hint::Wave { event, ago_ms, .. }) = laid.iter().find(|h| h.kind() == HintKind::Wave) else { return false };
        let t = match &self.run {
            Some(run) if run.event == *event => run.t(now),
            _ => seconds(*ago_ms),
        };
        t < Wave::SECS
    }
}

/// `ms` milliseconds of the server's wave, in seconds.
fn seconds(ms: u32) -> f32 {
    ms as f32 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::super::tests::{known, op, wave};
    use super::super::Motion;
    use super::*;
    use crate::local::testkit::Mono;
    use nova_remote_protocol::surface::Hint;
    use nova_paint::Bitmap;
    use nova_remote_protocol::scene::{Lenient, Piece};
    use nova_shell_ui::{build_launcher, launcher_rect, AppsWave, LauncherApp, LauncherView, ScrollAsk};
    use nova_theme::{Mode, Theme};
    use std::time::{Duration, Instant};

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
    }

    /// Eight columns, two rows for eleven programs: the window «Программы»
    /// is on a 1920×1080 screen.
    fn size(t: &Theme, n: usize) -> (f32, f32) {
        let win = launcher_rect(t, (1920.0, 1080.0), n, false);
        (win.w, win.h)
    }

    const COLS: usize = 8;

    /// Eleven programs: every third with its own picture, one of NovaOS's
    /// own («Диски»), the rest a letter.
    fn apps() -> Vec<LauncherApp> {
        (0..11)
            .map(|i| LauncherApp {
                name: format!("Прога {i}"),
                icon: (i % 3 == 0).then(|| Bitmap::new(2, 2, vec![i as u8; 16])),
                app_id: if i == 4 { nova_apps::OwnApp::Disks.app_id().into() } else { String::new() },
                ..Default::default()
            })
            .collect()
    }

    /// The face the launcher gives `app` (launcher.rs `launcher_body`,
    /// `letter_fill`; own_apps.rs for «Диски»): checked against the frame
    /// by [`cells`].
    fn face(t: &Theme, app: &LauncherApp) -> Face {
        if let Some(bitmap) = &app.icon {
            return Face::Picture(bitmap.clone());
        }
        if app.app_id == nova_apps::OwnApp::Disks.app_id() {
            return Face::Own { icon: nova_paint::Icon::Hdd, fill: t.apps.disks.fill, fg: t.apps.disks.fg };
        }
        let a = &t.apps;
        let tiles = [a.files.fill, a.editor.fill, a.monitor.fill, a.claude.fill, t.accent.focus_on];
        let letter = app.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
        Face::Letter { letter, fill: tiles[app.name.bytes().map(usize::from).sum::<usize>() % tiles.len()] }
    }

    /// The icon of `app` at rest in `rest`: its picture's place, or its
    /// tile's plate `id`.
    fn icon_rect(rest: &[Prim], app: &LauncherApp, id: &str) -> RectF {
        let found = rest.iter().find_map(|p| match (p, &app.icon) {
            (Prim::Bitmap { rect, bitmap, .. }, Some(own)) if bitmap == own => Some(*rect),
            (Prim::Plate { id: plate, rect, .. }, None) if plate == id => Some(*rect),
            _ => None,
        });
        found.unwrap_or_else(|| panic!("the icon of «{}» is in the frame at rest", app.name))
    }

    /// The cells of the frame at rest `rest`, as the hint gives them: each
    /// icon is the prims `launcher::cell` draws at rest, its name's text
    /// right after it.
    fn cells(input: &ShellInput<'_>, apps: &[LauncherApp], rest: &[Prim]) -> Vec<Cell> {
        let mut from = 0;
        apps.iter()
            .enumerate()
            .map(|(i, app)| {
                let id = format!("apps-{i}");
                let face = face(input.theme, app);
                let rect = icon_rect(rest, app, &id);
                let icon = nova_shell_ui::launcher::cell(input, &id, &face, rect, &mut Mono);
                let at = (from..rest.len()).find(|&p| rest[p..].starts_with(&icon)).unwrap_or_else(|| panic!("the icon of «{}» at rest is in the frame", app.name));
                assert!(matches!(&rest[at + icon.len()], Prim::Text { .. }), "its name right after the icon of «{}»", app.name);
                from = at + icon.len() + 1;
                Cell { range: (at as u32, from as u32), row: (i / COLS) as u16, col: (i % COLS) as u16, rect, id, face }
            })
            .collect()
    }

    /// T40: the client draws the wave of «Программы» from the frame at
    /// rest and the hint's cells — each cell's range replaced by
    /// `Opacity(alpha)` and the icon `cell(face, scaled(rect, k))` by
    /// `Wave::of(row, col)`, `Opacity(1.0)` after the last — and gets the
    /// launcher's own frames at the start, in the middle and at the end of
    /// it: pictures, a NovaOS app's own face and letters, on two rows.
    #[test]
    fn wave_matches_local_launcher() {
        let t = theme();
        let apps = apps();
        let size = size(&t, apps.len());
        let input = ShellInput::bare(size, RectF::new(0.0, 0.0, size.0, size.1), &t, Mode::Light, false);
        let view = |wave| LauncherView { wave, ..LauncherView::new(&apps) };
        let rest = build_launcher(&input, &view(None), size, ScrollAsk::default(), &mut Mono).prims;
        let cells = cells(&input, &apps, &rest);
        assert_eq!((cells[7].row, cells[8].row, cells[8].col), (0, 1, 0), "two rows of eight");
        assert!(cells[8].rect.y > cells[0].rect.y, "the second row under the first");
        for secs in [0.0, 0.016, 0.07, 0.15, 0.24, 0.3, AppsWave::SECS - 0.01, AppsWave::SECS] {
            let local = build_launcher(&input, &view(Some(AppsWave { t: secs })), size, ScrollAsk::default(), &mut Mono).prims;
            let mut drawn = rest.clone();
            at(secs, &cells, &mut drawn, &input, &mut Mono);
            assert_eq!(drawn.len(), local.len(), "{secs} s: as many prims as the launcher's");
            assert_eq!(drawn, local, "{secs} s into the wave");
        }
    }

    /// The window's list at rest for [`wave`]'s two cells.
    fn list() -> Vec<Lenient<Piece>> {
        known(&(0..6).map(|i| op(i as f32 / 10.0)).collect::<Vec<_>>())
    }

    fn hint(event: u32, ago_ms: u32) -> Lenient<Hint> {
        let Hint::Wave { cells, .. } = wave(&[(0, 2), (2, 4)]) else { unreachable!("wave() is a wave") };
        Lenient::Known(Hint::Wave { event, ago_ms, cells })
    }

    fn at_ms(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// The wave's length, in ms.
    fn secs_ms() -> u64 {
        (AppsWave::SECS * 1000.0).round() as u64
    }

    /// T40: the wave runs on the Mac's clock from the frame's coming (its
    /// first draw after it), `ago_ms` being how far the server's was: the
    /// window is drawn again while it runs, and at rest after it.
    #[test]
    fn the_wave_moves_on_the_macs_clock() {
        let rest: Vec<Prim> = (0..6).map(|i| Prim::Opacity(i as f32 / 10.0)).collect();
        let end = secs_ms();
        for ago in [0u64, 200] {
            let mut motion = Motion::default();
            assert_eq!(motion.bind(&[hint(1, ago as u32)], &list()), [], "the wave lies on its frame");
            let t0 = Instant::now();
            let mut prims = rest.clone();
            motion.frame(&mut prims, t0);
            assert!(motion.moving(t0), "{ago} ms ago: it moves from the frame's coming");
            assert!(motion.moving(at_ms(t0, end - ago - 10)), "{ago} ms ago: still in its last 10 ms");
            assert!(!motion.moving(at_ms(t0, end - ago + 10)), "{ago} ms ago: over");
            let mut after = rest.clone();
            motion.frame(&mut after, at_ms(t0, end - ago + 10));
            assert_eq!(after, rest, "{ago} ms ago: at rest once over");
        }
        // A wave long over by the frame's coming moves nothing.
        let mut motion = Motion::default();
        motion.bind(&[hint(1, end as u32 + 100)], &list());
        let t0 = Instant::now();
        let mut prims = rest.clone();
        motion.frame(&mut prims, t0);
        assert_eq!(prims, rest, "over before it came");
        assert!(!motion.moving(t0));
    }

    /// T40: the server's next frames carry the same wave (the same event):
    /// it goes on, not over again from the start, nor does a frame that
    /// keeps the hints; a new event is a new wave.
    #[test]
    fn the_same_wave_does_not_restart() {
        let rest: Vec<Prim> = (0..6).map(|i| Prim::Opacity(i as f32 / 10.0)).collect();
        let end = secs_ms();
        let mut motion = Motion::default();
        motion.bind(&[hint(7, 0)], &list());
        let t0 = Instant::now();
        motion.frame(&mut rest.clone(), t0);
        assert_eq!(motion.keep(&list()), [], "a frame that keeps the hints");
        motion.frame(&mut rest.clone(), at_ms(t0, 100));
        motion.bind(&[hint(7, 0)], &list());
        motion.frame(&mut rest.clone(), at_ms(t0, 300));
        assert!(motion.moving(at_ms(t0, end - 10)), "the same wave goes on");
        assert!(!motion.moving(at_ms(t0, end + 10)), "and is over when it was to be, not {end} ms after its repeat");
        let t1 = at_ms(t0, end + 100);
        motion.bind(&[hint(8, 0)], &list());
        motion.frame(&mut rest.clone(), t1);
        assert!(motion.moving(at_ms(t1, end - 10)), "a new event: a new wave from its start");
        assert!(!motion.moving(at_ms(t1, end + 10)));
    }

    /// The test's own check: [`face`] is the launcher's, so a wrong copy
    /// of its colours fails here and not as a wave that does not match.
    #[test]
    fn the_cells_are_the_launchers_at_rest() {
        let t = theme();
        let apps = apps();
        let size = size(&t, apps.len());
        let input = ShellInput::bare(size, RectF::new(0.0, 0.0, size.0, size.1), &t, Mode::Light, false);
        let rest = build_launcher(&input, &LauncherView::new(&apps), size, ScrollAsk::default(), &mut Mono).prims;
        let cells = cells(&input, &apps, &rest);
        assert_eq!(cells.len(), apps.len());
        assert!(cells.windows(2).all(|w| w[0].range.1 <= w[1].range.0), "in the frame's order, apart");
        assert!(matches!(cells[4].face, Face::Own { .. }) && matches!(cells[0].face, Face::Picture(_)) && matches!(cells[1].face, Face::Letter { .. }));
    }
}

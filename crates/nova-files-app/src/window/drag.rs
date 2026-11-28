// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files dragged out of the window and dropped onto it. A drag of the
//! selection becomes the desktop's ([`Cx::start_drag`]): other apps under
//! the pointer (a chat, a browser's upload, a terminal) take a copy, and let
//! go over this window it moves the files, or copies them with Alt or Ctrl;
//! over «Корзина» in the sidebar it trashes them. Files other apps drop here
//! are copied into the folder under the pointer. Folders let go between
//! rows of «Избранное» are pinned there; a pinned row dragged within the
//! sidebar moves among the pins and nothing else.

use super::{under, FilesWindow};
use crate::ui::FileAction;
use nova_app::{Cx, DragFiles, DragOut, DragOver, PasteKind, Pasted, Prim, RectF};
use nova_paint::{Icon, PlateStyle, ShadowStyle, TextStyle};
use nova_files::Place;
use nova_theme::{Color, Theme};
use std::path::PathBuf;

/// Where files let go land.
#[derive(Debug, Clone, PartialEq)]
enum Landing {
    Into(PathBuf),
    /// «Корзина» in the sidebar: the window's own files go to the trash.
    Trash,
    /// Between rows of «Избранное»: pinned before pin `at`.
    Pin(usize),
    /// A tag of the sidebar: the files get it and stay where they are.
    Tag(String),
}

/// The selection being dragged.
pub struct Drag {
    pub paths: Vec<PathBuf>,
    pub label: String,
    pub icon_dir: bool,
    /// The desktop carries it, its picture too: the window draws no ghost.
    pub carried: bool,
    /// A pinned row of the sidebar, moved among the pins: the window keeps
    /// it to itself, and it lands nowhere else.
    pub side: bool,
}

/// Height of the ghost's pill; the pointer holds it this far into it.
const PILL: f32 = 36.0;
const HOLD: f32 = 18.0;
/// Room around the pill for its shadow in the desktop's picture.
const PAD: f32 = 28.0;

impl Drag {
    fn width(&self) -> f32 {
        6.0 + 24.0 + 8.0 + self.label.chars().count() as f32 * 7.2 + 12.0 + if self.paths.len() > 1 { 30.0 } else { 0.0 }
    }

    /// What the desktop carries: the files, and the ghost with its shadow.
    pub fn files(&self) -> DragFiles {
        let hotspot = (PAD + HOLD, PAD + HOLD);
        let mut icon = Vec::new();
        drag_ghost(self, hotspot, &mut icon);
        DragFiles { paths: self.paths.clone(), icon, icon_size: (self.width() + 2.0 * PAD, PILL + 2.0 * PAD), hotspot }
    }
}

/// Drag ghost (`.dragghost`): white pill with icon, first name and a count.
pub fn drag_ghost(drag: &Drag, pos: (f32, f32), out: &mut Vec<Prim>) {
    let st = TextStyle { size: 13.0, weight: 500, color: Color::hex(0x1B1D2E), mono: false, read: 0, tracking: 0.0, italic: false };
    let r = RectF::new(pos.0 - HOLD, pos.1 - HOLD, drag.width(), PILL);
    out.push(Prim::Shadow { id: "drag-ghost-sh0".into(), frame: r, style: ShadowStyle { radius: 18.0, offset_y: 8.0, blur: 20.0, spread: -6.0, color: Color::rgba(30.0 / 255.0, 30.0 / 255.0, 80.0 / 255.0, 0.35) } });
    out.push(Prim::Plate { id: "drag-ghost".into(), rect: r, style: PlateStyle::fill(18.0, Color::WHITE, Color::WHITE) });
    out.push(Prim::Icon { rect: RectF::new(r.x + 6.0, r.y + 6.0, 24.0, 24.0), icon: if drag.icon_dir { Icon::FolderArt(0xA9B4D8) } else { Icon::FileArt(0x8C92AC) }, color: Color::WHITE });
    out.push(Prim::Text { pos: (r.x + 38.0, r.y + (PILL - 13.0 * 1.3) / 2.0), text: drag.label.clone(), style: st });
    if drag.paths.len() > 1 {
        let b = RectF::new(r.x + r.w - 12.0 - 22.0, r.y + 8.0, 22.0, 20.0);
        let nova = Color::hex(0x5B5BF0);
        out.push(Prim::Plate { id: "drag-ghost-count".into(), rect: b, style: PlateStyle::fill(10.0, nova, nova) });
        let n = drag.paths.len().to_string();
        let cs = TextStyle { size: 11.0, weight: 600, color: Color::WHITE, ..st };
        out.push(Prim::Text { pos: (b.x + (22.0 - n.len() as f32 * 6.5) / 2.0, b.y + (20.0 - 11.0 * 1.3) / 2.0), text: n, style: cs });
    }
}

impl FilesWindow {
    /// Where files let go at `pos` land, and the region that stands for
    /// it: a folder under the pointer, else the folder shown; «Корзина» for
    /// the window's `own` files (another app's are never trashed by a drop).
    fn drop_target(&self, pos: (f32, f32), own: bool) -> Option<(Landing, RectF)> {
        let hit = under(&self.hits, pos)?;
        let app = &self.app;
        let dest = match &hit.action {
            FileAction::Item { pane, index, path } | FileAction::Blank { pane, index, path } => {
                let p = &app.panes[*pane];
                match p.locate(*index, path).map(|i| p.item(i)) {
                    // A folder in the trash takes nothing in (#490 п.5).
                    Some(e) if e.is_dir() && !nova_files::ops::within_trash(&e.path) => e.path.clone(),
                    _ => return (!p.is_virtual()).then(|| (Landing::Into(p.cwd.clone()), self.pane_rect(*pane).unwrap_or(hit.rect))),
                }
            }
            FileAction::Background { pane } if !app.panes[*pane].is_virtual() => app.panes[*pane].cwd.clone(),
            FileAction::GoPath(p) => p.clone(),
            FileAction::Column { dir, name } => app.column_target(dir, name),
            FileAction::GoPlace(Place::Trash) if own => return Some((Landing::Trash, hit.rect)),
            FileAction::PinSlot(at) => return Some((Landing::Pin(*at), hit.rect)),
            FileAction::Tag(name) => return Some((Landing::Tag(name.clone()), hit.rect)),
            _ => return None,
        };
        Some((Landing::Into(dest), hit.rect))
    }

    /// The empty area of `pane` as last drawn: a file's own row stands for
    /// the folder it is in no better than the rest of the list.
    fn pane_rect(&self, pane: usize) -> Option<RectF> {
        self.hits.iter().find(|h| h.action == FileAction::Background { pane }).map(|h| h.rect)
    }

    /// `paths` let go at `pos`: moved there, or copied; the window's
    /// `own` files over «Корзина» go to the trash.
    pub(super) fn drop_files(&mut self, paths: &[PathBuf], pos: (f32, f32), copy: bool, own: bool) {
        match self.drop_target(pos, own) {
            Some((Landing::Into(dest), _)) => self.app.transfer(paths, &dest, copy),
            Some((Landing::Trash, _)) => self.app.trash_paths(paths),
            Some((Landing::Pin(at), _)) => self.app.pin_paths(paths, Some(at)),
            Some((Landing::Tag(name), _)) => self.app.tag_paths(paths, &name),
            None => {}
        }
    }

    /// A pinned row dragged within the sidebar let go at `pos`: moved
    /// there among the pins, or left where it was.
    pub(super) fn drop_side(&mut self, drag: &Drag, pos: (f32, f32)) {
        self.drop_hover = None;
        if let Some((Landing::Pin(at), _)) = self.drop_target(pos, true) {
            self.app.pin_paths(&drag.paths, Some(at));
        }
    }

    /// The pointer moved with a pinned row of the sidebar held: once far
    /// enough, the row is dragged among the pins (the window draws it).
    /// True when that drag goes on.
    pub(super) fn side_drag(&mut self, pos: (f32, f32)) -> bool {
        if self.gesture.drag.as_ref().is_some_and(|d| d.side) {
            self.drop_hover = Some(pos);
            return true;
        }
        let Some(path) = self.gesture.side_drag_from(pos).filter(|p| self.app.pins().iter().any(|pin| pin.path == *p)) else { return false };
        let label = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        self.gesture.drag = Some(Drag { paths: vec![path], label, icon_dir: true, carried: false, side: true });
        self.drop_hover = Some(pos);
        true
    }

    /// What became of the selection the window let the desktop carry.
    pub(super) fn dragged_out(&mut self, cx: &mut Cx, out: DragOut) {
        cx.redraw();
        match out {
            DragOut::Started => {
                if let Some(d) = &mut self.gesture.drag {
                    d.carried = true;
                }
            }
            DragOut::Here { pos, mods } => {
                self.drop_hover = None;
                self.fields.release();
                if let Some(drag) = self.gesture.release() {
                    // Alt or Ctrl held: copy (prototype), otherwise move.
                    self.drop_files(&drag.paths, pos, mods.alt || mods.ctrl, true);
                }
            }
            DragOut::Taken | DragOut::Cancelled => {
                self.drop_hover = None;
                self.fields.release();
                self.gesture.release();
            }
        }
    }

    /// Files from other apps, or the window's own drag, are taken where
    /// files may land; a picker changes no files.
    pub(super) fn takes_drop(&self, kind: PasteKind) -> bool {
        kind == PasteKind::Files && self.pick.is_none()
    }

    /// A drag that may be dropped moves over the window: where it would land lights up.
    pub(super) fn drop_over(&mut self, cx: &mut Cx, over: DragOver) {
        let hover = match over {
            DragOver::Enter { pos, .. } | DragOver::Motion { pos } => Some(pos),
            DragOver::Leave => None,
        };
        let own = self.gesture.drag.is_some();
        let before = self.drop_hover.and_then(|p| self.drop_target(p, own)).map(|(_, r)| r);
        self.drop_hover = hover;
        if before != hover.and_then(|p| self.drop_target(p, own)).map(|(_, r)| r) {
            cx.redraw();
        }
    }

    /// Another app's files dropped at `pos`: copied there, never moved.
    pub(super) fn dropped_files(&mut self, cx: &mut Cx, pos: (f32, f32), what: Pasted) {
        self.drop_hover = None;
        if let Pasted::Files { paths, .. } = what {
            self.drop_files(&paths, pos, true, false);
        }
        cx.redraw();
    }

    /// Over the body: the ghost the window draws itself, and the place a
    /// drop would land (`.dropin`).
    pub(super) fn draw_drag(&self, theme: &Theme, out: &mut Vec<Prim>) {
        let side = self.gesture.drag.as_ref().is_some_and(|d| d.side);
        match self.drop_hover.and_then(|p| self.drop_target(p, self.gesture.drag.is_some())) {
            // Where the folder will stand: a line between the rows, a ring at its start.
            Some((Landing::Pin(_), r)) => {
                let acc = theme.accent.chosen[0];
                let mid = r.y + r.h / 2.0;
                let line = RectF::new(r.x + 12.0, mid - 1.0, r.w - 16.0, 2.0);
                out.push(Prim::Plate { id: "pin-line".into(), rect: line, style: PlateStyle::fill(1.0, acc, acc) });
                let ring = RectF::new(r.x + 4.0, mid - 4.0, 8.0, 8.0);
                let clear = Color::TRANSPARENT;
                let style = PlateStyle { ring: acc, ring_w: 2.0, ..PlateStyle::fill(4.0, clear, clear) };
                out.push(Prim::Plate { id: "pin-ring".into(), rect: ring, style });
            }
            Some((_, r)) if !side => {
                let acc = theme.accent.chosen[0];
                let fill = acc.with_alpha(0.16);
                out.push(Prim::Plate { id: "drop-in".into(), rect: r, style: PlateStyle { ring: acc, ring_w: 2.0, ..PlateStyle::fill(8.0, fill, fill) } });
            }
            _ => {}
        }
        if let Some(drag) = self.gesture.drag.as_ref().filter(|d| !d.carried) {
            drag_ghost(drag, self.pointer, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(n: usize) -> Drag {
        Drag { paths: (0..n).map(|i| PathBuf::from(format!("/home/u/f{i}"))).collect(), label: "Отчёт.pdf".into(), icon_dir: false, carried: false, side: false }
    }

    #[test]
    fn the_desktop_carries_the_ghost_with_room_for_its_shadow() {
        let d = drag(3);
        let files = d.files();
        assert_eq!(files.paths.len(), 3);
        assert_eq!(files.hotspot, (PAD + HOLD, PAD + HOLD));
        let pill = files.icon.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == "drag-ghost" => Some(*rect),
            _ => None,
        });
        let pill = pill.expect("the pill is in the picture");
        assert_eq!((pill.x, pill.y), (PAD, PAD), "the pointer holds it where the window's ghost is held");
        assert!(pill.x + pill.w + PAD <= files.icon_size.0 + 0.01 && pill.y + pill.h + PAD <= files.icon_size.1 + 0.01, "inside, shadow and all");
        assert!(files.icon.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "drag-ghost-count")), "three files say so");
    }
}

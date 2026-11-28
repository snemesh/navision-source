// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Диски» window: the session with the disks service, what is chosen,
//! the sheet and menu open, the springs and the segments' sliding plates
//! (`nova_app::slide`), and the toolkit's events turned
//! into actions (`act`) and keys (`keys`); what screen readers and agents
//! see of it is `access`'s. It draws only when something
//! changed or moves; the service wakes it when the disks change.

mod access;
mod act;
mod image;
mod keys;
mod probe;
mod rename;
mod sheets;

use crate::model::{select, Group, Selection, Target};
use crate::motion::{Motion, Want};
use crate::session::Session;
use crate::sheet::{FieldId, Sheet};
use crate::speed::Speed;
use crate::ui::{self, pixels::Pixels, Act, Body, FieldSpots, Frame, Hit, Marks};
use nova_anim::RectF;
use nova_app::press::Buttons;
use nova_app::slide::{Plates, Segments};
use nova_app::{App, Button, Cx, Event, Look, Measure, Prim, Scroller};
use nova_disks::DiskSource;
use nova_paint::hint::Axis;
use std::sync::Arc;
use std::time::Instant;

pub struct DisksWindow {
    pub(crate) session: Session,
    /// Questions about image files and /etc/fstab, answered off this thread.
    files: crate::files::Files,
    /// /etc/fstab and /etc/crypttab as last read, for renames.
    pub(crate) tabs: Option<nova_disks::tabs::Tabs>,
    /// The user's names for drives, loaded and saved off this thread.
    names: crate::alias::Names,
    /// Speed tests: saved results and the run under way.
    pub(crate) speed: Speed,
    pub(crate) sel: Selection,
    rows: Vec<(Group, Target)>,
    /// The sheet shown or sliding away; `sheet_open`: it is wanted.
    pub(crate) sheet: Option<Sheet>,
    sheet_open: bool,
    /// What the sheet's drive or volume was when it opened ([`sheets`]).
    sheet_of: Option<(nova_disks::ObjectId, Option<nova_disks::Identity>)>,
    pub(crate) menu: bool,
    motion: Motion,
    buttons: Buttons<Act>,
    /// The plates of the sheet's segments.
    segments: Segments<&'static str>,
    /// Hits of the last drawn body, topmost first.
    hits: Vec<Hit>,
    fields: FieldSpots,
    pixels: Pixels,
    hover: Option<(f32, f32)>,
    focused: bool,
    /// The focused field as drawn, for the input method.
    field: Option<RectF>,
    /// A field being selected with the pointer.
    dragging: Option<FieldId>,
    /// The track of a slider held by the pointer.
    sliding: Option<RectF>,
    scroll: f32,
    /// The main pane's scrolling: the wheel gliding, a flick coasting on.
    scroller: Scroller,
    content_h: f32,
    size: (f32, f32),
    /// What the window shows, for check scripts (`NOVA_DISKS_PROBE`).
    probe: probe::Probe,
}

/// The topmost of `hits` (topmost first) at `pos`.
fn under(hits: &[Hit], pos: (f32, f32)) -> Option<&Hit> {
    hits.iter().find(|h| h.rect.contains(pos))
}

impl DisksWindow {
    /// The window over `source`; `wake` wakes the toolkit's loop.
    pub fn new(source: Box<dyn DiskSource>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let (opener, ops) = (source.bench(), source.ops());
        let (w, s) = (wake.clone(), wake.clone());
        DisksWindow {
            speed: Speed::start(opener, ops, move || w()),
            session: Session::start(source, move || s()),
            names: crate::alias::Names::start(wake.clone()),
            files: crate::files::Files::new(wake),
            tabs: None,
            sel: Selection::default(),
            rows: Vec::new(),
            sheet: None,
            sheet_open: false,
            sheet_of: None,
            menu: false,
            motion: Motion::default(),
            buttons: Buttons::default(),
            segments: Segments::default(),
            hits: Vec::new(),
            fields: FieldSpots::default(),
            pixels: Pixels::default(),
            hover: None,
            focused: true,
            field: None,
            dragging: None,
            sliding: None,
            scroll: 0.0,
            scroller: Scroller::default().keyed("disks"),
            content_h: 0.0,
            size: (0.0, 0.0),
            probe: probe::Probe::from_env(),
        }
    }

    /// Take in the service's answers; whether anything changed.
    fn pump(&mut self) -> bool {
        let measured = self.speed.pump();
        if let Some(w) = self.speed.take_warning() {
            self.session.toasts.fail(w, Instant::now());
        }
        let changed = self.session.pump(Instant::now()) | self.file_answers() | self.names_in();
        if measured && !changed {
            return true;
        }
        if changed {
            self.rows = select::rows(&self.session.snap, &self.session.images);
            self.sheet_stands();
        }
        changed
    }

    pub(crate) fn open_sheet(&mut self, sheet: Sheet) {
        // Its plates are where its choices are, not sliding in from the last sheet's.
        self.segments.forget();
        self.sheet_of = sheet.target().map(|id| (id.clone(), self.session.snap.identity(id)));
        self.sheet = Some(sheet);
        self.sheet_open = true;
        self.menu = false;
        self.dragging = None;
    }

    pub(crate) fn close_sheet(&mut self) {
        // Nothing measures behind a closed sheet.
        if let Some(Sheet::Bench(b)) = self.sheet.as_ref().filter(|_| self.sheet_open) {
            if self.speed.running(&b.drive) {
                self.speed.stop();
            }
        }
        self.sheet_open = false;
        self.dragging = None;
        self.sliding = None;
    }

    /// The sheet that takes input: shown and not on its way out.
    pub(crate) fn live_sheet(&mut self) -> Option<&mut Sheet> {
        if self.sheet_open { self.sheet.as_mut() } else { None }
    }

    fn want(&self, now: Instant) -> Want {
        Want { sheet: self.sheet_open, menu: self.menu, toast: self.session.toasts.at(now).is_some() }
    }

    /// Lay out the body with the segments' `plates`; `m` measures text.
    fn lay_out(&mut self, look: &Look<'_>, plates: &mut Plates<&'static str>, m: &mut dyn Measure) -> Body {
        let snap = self.session.snap.clone();
        let images = self.session.images.clone();
        let shown = self.sel.show(&snap, &images);
        let target = self.sel.target.clone();
        let session = &self.session;
        let busy = |id: &nova_disks::ObjectId| session.busy(id);
        let max = (self.content_h - look.size.1).max(0.0);
        self.scroll = self.scroller.frame(look, self.scroll).clamp(0.0, max);
        self.scroller.laid(self.scroll);
        let pressed = self.buttons.view();
        let frame = Frame {
            snap: &snap,
            shown: shown.as_ref(),
            rows: &self.rows,
            images: &images,
            target: target.as_ref(),
            unavailable: session.unavailable.as_deref(),
            read: session.read,
            busy: &busy,
            speed: &self.speed,
            aliases: &session.aliases,
            sheet: self.sheet.as_ref(),
            menu: self.menu,
            toast: session.toasts.last(),
            motion: &self.motion,
            scroll: self.scroll + self.scroller.over(),
        };
        let marks = Marks { hover: self.hover, pressed: &pressed, plates, fields: &mut self.fields, pixels: &mut self.pixels, focused: look.focused, scale: look.scale };
        ui::body(&frame, marks, look.size, look.theme, look.mode, m)
    }

    /// Whether the region under `a` and under `b` differ (hover).
    fn same_hit(&self, a: Option<(f32, f32)>, b: Option<(f32, f32)>) -> bool {
        let at = |p: Option<(f32, f32)>| p.and_then(|p| under(&self.hits, p)).map(|h| (h.act.clone(), h.rect.x, h.rect.y));
        at(a) == at(b)
    }
}

impl App for DisksWindow {
    fn title(&self) -> String {
        crate::words::title(&self.session.snap.drives)
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        self.size = look.size;
        self.focused = look.focused;
        let want = self.want(look.now);
        self.motion.frame(look.now, look.motion, want);
        if !self.sheet_open && self.motion.sheet.value() <= 0.001 {
            self.sheet = None;
        }
        let drawn = &self.hits;
        self.buttons.frame(look.now, look.motion, |a| drawn.iter().any(|h| h.glass && h.act == *a));
        let mut plates = self.segments.frame(look.now, look.motion);
        let Body { prims, mut hits, field, content_h, pane } = self.lay_out(look, &mut plates, m);
        self.segments.drawn(plates);
        hits.reverse();
        self.hits = hits;
        self.probe.show(&self.hits, self.sheet.as_ref().filter(|_| self.sheet_open), self.menu, self.session.toasts.last());
        self.field = field;
        self.content_h = content_h;
        if let Some((view, (from, to))) = pane {
            let base = out.len() as u32;
            self.scroller.hint(Axis::Vertical, (base + from, base + to), view, (content_h - look.size.1).max(0.0));
        }
        out.extend(prims);
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Press { pos, button: Button::Left, clicks, mods } => {
                let Some(hit) = under(&self.hits, pos).cloned() else { return };
                if hit.glass {
                    self.buttons.press(hit.act, hit.rect, pos);
                } else {
                    self.press(cx, hit.act, pos, clicks, mods.shift);
                }
                cx.redraw();
            }
            Event::Motion { pos, .. } => {
                let before = self.hover.replace(pos);
                let moved = self.buttons.follow(under(&self.hits, pos).map(|h| (&h.act, h.rect)), pos);
                let dragged = self.drag(pos);
                if moved || dragged || !self.same_hit(before, Some(pos)) {
                    cx.redraw();
                }
            }
            Event::Release { pos, button: Button::Left, .. } => {
                self.dragging = None;
                self.let_go();
                let over = under(&self.hits, pos).map(|h| h.act.clone());
                if let Some(act) = self.buttons.release(over.as_ref()) {
                    self.act(cx, act);
                }
                cx.redraw();
            }
            Event::Leave => {
                if self.hover.take().is_some() {
                    cx.redraw();
                }
            }
            Event::Scroll { dy, source, time, stop, .. } => {
                if self.sheet.is_none() {
                    self.scroller.scroll(dy, source, time, stop);
                    if self.scroller.moving() {
                        cx.redraw();
                    }
                }
            }
            Event::Key(k) => self.key(cx, &k),
            Event::Text(text) | Event::Paste(text) => {
                if self.type_in(&text) {
                    cx.redraw();
                }
            }
            // The window came forward: free space may have changed.
            Event::Focus(true) => {
                self.session.refresh();
                cx.redraw();
            }
            Event::Focus(false) => cx.redraw(),
            Event::LaunchFailed(why) => {
                self.session.toasts.fail(format!("Не запускается: {why}"), Instant::now());
                cx.redraw();
            }
            Event::Press { .. } | Event::Release { .. } | Event::Preedit(_) => {}
        }
        if self.pump() {
            cx.redraw();
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        if self.pump() {
            cx.redraw();
        }
    }

    fn animating(&self) -> bool {
        self.buttons.moving() || self.motion.moving() || self.segments.moving() || self.scroller.moving()
    }

    fn redraw_at(&self) -> Option<Instant> {
        self.session.toasts.due(Instant::now())
    }

    fn text_field(&self) -> Option<RectF> {
        self.field
    }

    fn access(&self, drawn: &[Prim]) -> Vec<nova_app::access::Node> {
        self.access_nodes(drawn)
    }

    fn access_act(&mut self, cx: &mut Cx, node: &nova_app::access::Node, act: &nova_app::access::Act) -> bool {
        self.access_do(cx, node, act)
    }

    fn remote(&mut self, cx: &mut Cx, _args: Vec<String>) {
        self.session.refresh();
        cx.redraw();
    }
}


/// T47: the window's scroller has a key, which its viewer (Remote
/// Navision's Mac) names it by.
#[cfg(test)]
mod scroll_keys {
    use super::DisksWindow;
    use nova_disks::fake::Fake;

    #[test]
    fn scroll_keys_name_the_windows_scroller() {
        let w = DisksWindow::new(Box::new(Fake::new()), || {});
        assert!(w.scroller.key().is_some(), "the scroller is keyed");
    }
}

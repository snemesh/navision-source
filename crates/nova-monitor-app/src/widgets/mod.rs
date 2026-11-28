// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Мониторинг»'s widgets on the desktop (`nova-monitor --widgets`): a
//! surface of the desktop's bottom layer over the whole output, see-through
//! but for the widgets, which alone take the pointer. They read as the
//! window does — once a second on a worker, and only from a drawn frame:
//! under windows that cover them the compositor sends no frame callbacks
//! (`nova-comp` `frame::layer_cover`), so they read nothing.
//!
//! A widget is dragged to move (it lands on a cell of the desk's grid,
//! [`cells`], shown while it is dragged), clicked to open
//! «Мониторинг» on what it shows, right-clicked for its size (S, M, L) or
//! to take it away. The gallery (`--gallery`, from «Мониторинг»'s
//! «Виджеты») adds them. With none left and the gallery closed, the
//! process ends; the desktop starts it with the session and it ends at
//! once when there are none ([`layout`] keeps them). The bright widgets
//! ([`vivid`]) draw their own pictures; the week's heat map keeps its
//! hours in [`week_store`].

pub mod card;
mod cells;
mod figure;
mod glide;
pub mod layout;
mod paint;
mod panels;
mod vivid;
mod week_store;

use crate::feed::Feed;
use crate::sampling::Sampling;
use crate::ui::{chart::Pixels, Marks, D};
use layout::{Kind, Layout, Size};
use nova_anim::RectF;
use nova_app::{App, Button, Cx, Event, Key, Look, Measure, Prim, Waker};
use nova_monitor::week::{Mark, Week};
use glide::Glide;
use std::cell::RefCell;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A press moves a widget once it went this far, logical px.
const DRAG_FROM: f32 = 4.0;

/// What a place on the surface does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Widget(usize),
    Remove(usize),
    Resize(usize, Size),
    Open(usize),
    Add(Kind),
    Done,
    /// The gallery's glass: dragged, it moves the gallery aside.
    Gallery,
    /// The menu's glass: takes the click, does nothing.
    Nothing,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    i: usize,
    /// Where on the widget it was taken.
    grab: (f32, f32),
    from: (f32, f32),
    /// Where it stood: it goes back there when the grid has no room.
    was: (f32, f32),
    moving: bool,
}

pub struct Widgets {
    feed: Feed,
    sampling: Sampling,
    layout: Layout,
    gallery: bool,
    /// The widget whose menu is open.
    menu: Option<usize>,
    drag: Option<Drag>,
    /// The gallery being dragged: where on it it was taken, from its left edge.
    sliding: Option<f32>,
    hover: Option<(f32, f32)>,
    /// The output's size, from the last frame.
    area: (f32, f32),
    pixels: Pixels,
    /// What the last frame drew that takes the pointer, topmost first.
    hits: Vec<(RectF, Act)>,
    /// The processor's load by hour, for «Нагрузка за неделю».
    week: Week,
    /// When the surface started: where the fan and the liquid are.
    born: Instant,
    /// When the next frame is due, if something on the last one moves:
    /// turns by itself ([`vivid::MOTION`]) or glides ([`GLIDE_FRAME`]).
    moving: Option<Instant>,
    /// Readings as they glide to their new values.
    glide: RefCell<Glide>,
    /// Whether the layout was put on the grid of this output ([`Layout::align`]).
    aligned: bool,
}

/// Frames a second while a reading glides ([`glide::GLIDE`]). Why: a glide
/// lasts 0.4 s after a reading; 30 frames make it smooth, and a surface as
/// big as the output costs no more than that for the moment it moves.
const GLIDE_FRAME: Duration = Duration::from_millis(33);

/// Unix seconds now.
fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The slot of the week Unix time `t` is in, local time.
fn slot_at(t: u64) -> usize {
    vivid::Local::at(t).map_or(0, vivid::Local::slot)
}

impl Widgets {
    pub fn new(wake: Waker, layout: Layout, args: &[String]) -> Self {
        let mut w = Widgets {
            feed: Feed::default(),
            sampling: Sampling::new(wake),
            layout,
            gallery: false,
            menu: None,
            drag: None,
            sliding: None,
            hover: None,
            area: (1920.0, 1080.0),
            pixels: Pixels::default(),
            hits: Vec::new(),
            week: week_store::load(),
            born: Instant::now(),
            moving: None,
            glide: RefCell::default(),
            aligned: false,
        };
        w.open_with(args);
        w
    }

    fn open_with(&mut self, args: &[String]) {
        if args.iter().any(|a| a == "--gallery") {
            self.gallery = true;
        }
    }

    fn under(&self, pos: (f32, f32)) -> Option<Act> {
        self.hits.iter().find(|(r, _)| r.contains(pos)).map(|(_, a)| *a)
    }

    /// Write the layout down, off this thread.
    fn save(&self) {
        let (path, json) = (layout::path(), self.layout.to_json());
        let job = move || {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(err) = nova_paths::file::write_atomic(&path, json.as_bytes()) {
                tracing::warn!(%err, path = %path.display(), "widgets: cannot save the layout");
            }
        };
        if let Err(err) = std::thread::Builder::new().name("widgets-save".into()).spawn(job) {
            tracing::warn!(%err, "widgets: no thread to save the layout");
        }
    }

    fn act(&mut self, cx: &mut Cx, act: Act) {
        match act {
            Act::Widget(i) => {
                if let Some(w) = self.layout.widgets.get(i) {
                    let argv = std::iter::once(nova_launch::sibling("nova-monitor").into_os_string()).chain(w.kind.opens().iter().map(Into::into));
                    cx.launch(argv.collect());
                }
            }
            Act::Open(i) => {
                self.menu = None;
                self.act(cx, Act::Widget(i));
            }
            Act::Remove(i) => {
                self.layout.remove(i);
                self.menu = None;
                self.save();
            }
            Act::Resize(i, size) => {
                self.layout.resize(i, size, self.area);
                self.menu = None;
                self.save();
            }
            Act::Add(kind) => {
                self.menu = None;
                if !self.layout.has(kind) {
                    // Clear of the gallery it is added from, wherever it stands.
                    let panel = panels::gallery_rect(self.area, self.layout.gallery_x);
                    self.layout.add_clear_of(kind, self.area, Some(panel));
                    self.save();
                    self.sampling.refresh();
                }
            }
            Act::Done => {
                self.gallery = false;
                self.menu = None;
            }
            Act::Gallery | Act::Nothing => {}
        }
        if self.layout.widgets.is_empty() && !self.gallery {
            cx.close();
        }
        cx.redraw();
    }

    fn pump(&mut self) -> bool {
        let mut changed = false;
        for s in self.sampling.snapshots() {
            if self.week.take(Mark::new(unix_now(), s.uptime, s.ticks), slot_at) {
                week_store::save(&self.week);
            }
            self.feed.take(s);
            self.glide.get_mut().reading(Instant::now());
            changed = true;
        }
        for j in self.sampling.journals() {
            self.feed.journal(j, Instant::now());
            changed = true;
        }
        changed
    }
}

impl App for Widgets {
    fn title(&self) -> String {
        "Виджеты".into()
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        self.sampling.frame(look.now);
        self.glide.get_mut().frame(look.now);
        // On the grid of this output: a layout from before the grid or
        // from another output size moves onto it once.
        if self.area != look.size || !self.aligned {
            self.aligned = true;
            if self.layout.align(look.size) {
                self.save();
            }
        }
        self.area = look.size;
        let mut hits = Vec::new();
        let (mut ui_hits, mut plates) = (Vec::new(), nova_app::slide::Plates::default());
        let marks = Marks { hover: self.hover, pressed: &[], plates: &mut plates, pixels: &mut self.pixels, scale: look.scale };
        let mut d = D::new(out, &mut ui_hits, look.theme, look.mode, marks, "wid");
        let now = unix_now();
        let loads = self.week.loads(now);
        let local = vivid::Local::at(now).unwrap_or_default();
        let phase = nova_anim::clock::between(self.born, look.now);
        let cx = vivid::Ctx { feed: &self.feed, week: &loads, local, phase, glide: &self.glide };
        let mut moving = false;
        let gallery = self.gallery.then(|| panels::gallery_rect(look.size, self.layout.gallery_x));
        // The grid under a widget being dragged, and the place it will land.
        if let Some(drag) = self.drag.filter(|d| d.moving && d.i < self.layout.widgets.len()) {
            let w = self.layout.widgets[drag.i];
            let landing = self.layout.landing(drag.i, (w.x, w.y), look.size).map(|(x, y)| RectF::new(x, y, w.rect().w, w.rect().h));
            panels::grid(&mut d, cells::Cells::on(look.size), landing);
        }
        let lifted = self.drag.filter(|d| d.moving).map(|d| d.i);
        for i in paint_order(self.layout.widgets.len(), lifted) {
            let w = &self.layout.widgets[i];
            if w.kind.vivid() {
                paint::glass(&mut d, &format!("w{i}"), w.rect(), look.size);
                vivid::draw(&mut d, i, w.kind, w.rect(), &cx, m);
                moving |= vivid::moving(w.kind, &self.feed);
            } else {
                let card = card::of(w.kind, &self.feed);
                paint::widget(&mut d, i, w, card.as_ref(), look.size, m);
            }
            hits.push((w.rect(), Act::Widget(i)));
            // A widget's × stands out of its corner: under the gallery it
            // would show past the gallery's edge and take a click there.
            if gallery.is_some_and(|p| !layout::overlaps(paint::remover_rect(w.rect()), p)) {
                let b = paint::remover(&mut d, w.rect(), m);
                hits.push((b, Act::Remove(i)));
            }
        }
        if let Some(i) = self.menu.filter(|i| *i < self.layout.widgets.len()) {
            let w = self.layout.widgets[i];
            panels::menu(&mut d, i, &w, look.size, &mut hits, m);
        }
        if let Some(p) = gallery {
            panels::gallery(&mut d, &self.layout, p, look.size, &mut hits, m);
        }
        d.pixels.frame_done();
        hits.reverse();
        self.hits = hits;
        let glide = self.glide.get_mut();
        glide.done();
        let every = [moving.then_some(vivid::MOTION), glide.moving().then_some(GLIDE_FRAME)].into_iter().flatten().min();
        self.moving = every.map(|e| look.now + e);
    }

    /// No: the compositor starts the widgets (`--widgets`), so a restarted
    /// one starts them again, from the release it runs. Waiting for it
    /// instead kept the old release's widgets on the desk after an update
    /// (the new one handed its start to them as their single instance and
    /// left). Nothing is lost: the layout is saved as it changes, the week
    /// spreads the load since its saved mark over the hours between.
    fn reconnects(&self) -> bool {
        false
    }

    /// While the gallery is open, over the windows: what is being arranged shows.
    fn raised(&self) -> bool {
        self.gallery
    }

    /// The widgets and panels; while a widget's menu is open, all of the
    /// surface: a click anywhere (the bare desktop too) only closes it, and
    /// so does the pointer or the keys going to a window.
    fn input_region(&self) -> Option<Vec<RectF>> {
        if self.menu.is_some() {
            return Some(vec![catch_all(self.area)]);
        }
        Some(self.hits.iter().map(|(r, _)| *r).collect())
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Press { pos, button: Button::Left, .. } => match self.under(pos) {
                // With a menu open, a click off it only closes it: no drag, no «Мониторинг».
                Some(Act::Widget(_)) | None if self.menu.is_some() => {
                    self.menu = None;
                    cx.redraw();
                }
                Some(Act::Widget(i)) => {
                    let w = self.layout.widgets[i];
                    self.drag = Some(Drag { i, grab: (pos.0 - w.x, pos.1 - w.y), from: pos, was: (w.x, w.y), moving: false });
                }
                Some(Act::Gallery) => {
                    // An open menu closes as the gallery is taken.
                    if self.menu.take().is_some() {
                        cx.redraw();
                    }
                    self.sliding = Some(pos.0 - panels::gallery_rect(self.area, self.layout.gallery_x).x);
                }
                Some(act) => self.act(cx, act),
                None => {}
            },
            Event::Press { pos, button: Button::Right, .. } => {
                let menu = match self.under(pos) {
                    Some(Act::Widget(i)) if self.menu != Some(i) => Some(i),
                    _ => None,
                };
                if menu != self.menu {
                    self.menu = menu;
                    cx.redraw();
                }
            }
            Event::Motion { pos, .. } => {
                self.hover = Some(pos);
                if let Some(grab) = self.sliding {
                    // Left or right only, kept on the output (gallery_rect).
                    let x = panels::gallery_rect(self.area, Some(pos.0 - grab)).x;
                    if self.layout.gallery_x != Some(x) {
                        self.layout.gallery_x = Some(x);
                        cx.redraw();
                    }
                }
                if let Some(d) = &mut self.drag {
                    let far = (pos.0 - d.from.0).hypot(pos.1 - d.from.1) >= DRAG_FROM;
                    d.moving |= far;
                    if d.moving {
                        let w = &mut self.layout.widgets[d.i];
                        (w.x, w.y) = (pos.0 - d.grab.0, pos.1 - d.grab.1);
                        cx.redraw();
                    }
                }
            }
            Event::Release { pos, button: Button::Left, .. } => {
                if self.sliding.take().is_some() {
                    self.save();
                }
                if let Some(d) = self.drag.take() {
                    if d.moving {
                        self.layout.put(d.i, (pos.0 - d.grab.0, pos.1 - d.grab.1), self.area, d.was);
                        self.save();
                        cx.redraw();
                    } else {
                        self.act(cx, Act::Widget(d.i));
                    }
                }
            }
            // The pointer gone to a window (or the top bar), or the keys to
            // a window: the menu closes, so the widgets take the pointer only
            // where they are again and sleep once a window covers them.
            Event::Leave | Event::Focus(false) => {
                if matches!(event, Event::Leave) {
                    self.hover = None;
                }
                if self.menu.take().is_some() {
                    cx.redraw();
                }
            }
            Event::Key(k) if k.key == Key::Escape => {
                if self.menu.take().is_some() || std::mem::take(&mut self.gallery) {
                    self.act(cx, Act::Nothing);
                }
            }
            Event::LaunchFailed(why) => tracing::warn!(%why, "widgets: «Мониторинг» does not start"),
            _ => {}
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

    fn redraw_at(&self) -> Option<Instant> {
        let now = Instant::now();
        let next = self.sampling.next(now);
        // A frame past due is asked already (it waits for the compositor's
        // callback, none while covered): no deadline in the past, which
        // would wake the loop again at once.
        let turn = self.moving.filter(|at| *at > now);
        next.into_iter().chain(turn).min()
    }

    fn remote(&mut self, cx: &mut Cx, args: Vec<String>) {
        self.open_with(&args);
        cx.redraw();
    }
}

/// The order `n` widgets are drawn in: as laid out, the one being dragged
/// (`lifted`) last, over the others, as a thing picked up is (it went under
/// them on the sandbox, #690). Its hit then comes first too.
fn paint_order(n: usize, lifted: Option<usize>) -> impl Iterator<Item = usize> {
    let lifted = lifted.filter(|i| *i < n);
    (0..n).filter(move |i| Some(*i) != lifted).chain(lifted)
}

/// While a menu is open, the pointer anywhere on the desk is the widgets'
/// (a press off the menu closes it): all of the output but its top row of
/// pixels. Never the whole output: the compositor takes a layer surface
/// that takes the pointer everywhere for a wallpaper and stops drawing
/// NovaOS's own under it (`nova-comp frame/layer_cover.rs`). The top row
/// is under the top bar, which takes presses there itself.
fn catch_all(area: (f32, f32)) -> RectF {
    RectF::new(0.0, 1.0, area.0, (area.1 - 1.0).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_widget_is_drawn_over_the_others() {
        assert_eq!(paint_order(3, None).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(paint_order(3, Some(0)).collect::<Vec<_>>(), [1, 2, 0]);
        assert_eq!(paint_order(2, Some(5)).collect::<Vec<_>>(), [0, 1], "one gone meanwhile: none lifted");
    }

    #[test]
    fn with_a_menu_open_the_widgets_take_the_desk_but_not_the_whole_output() {
        let r = catch_all((1920.0, 1080.0));
        assert!(r.x <= 0.0 && r.x + r.w >= 1920.0 && r.y + r.h >= 1080.0, "all of the desk under the top bar");
        assert!(r.y > 0.0, "not the whole output, or it reads as a wallpaper");
    }
}

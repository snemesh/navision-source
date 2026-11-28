// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The viewer's window: the picture fitted, zoomed (⌘+ ⌘− ⌘0 ⌘1, Ctrl
//! with the wheel at the pointer, a double click between fitted and its
//! own pixels) and moved about (dragged, the wheel, the touchpad); ← and →
//! go through a PDF's pages, else the folder's pictures; «Разметка» opens the picture in the
//! markup editor. Reading and scaling run on workers ([`crate::load`],
//! [`crate::pixels`]).

mod keys;

use crate::{
    album::Album,
    load::{self, Job, Loaded, Picture},
    pixels::Pixels,
    ui::{Act, Bar, Hit, Ui, STRIP},
    view::{View, Zoom, MAX_ZOOM},
};
use nova_anim::RectF;
use nova_app::worker::Worker;
use nova_app::{press::Buttons, App, Button, Cx, Event, Look, Measure, Prim, Scroller, Waker};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a message stays.
const TOAST: Duration = Duration::from_millis(2000);
/// Margin around the room for the picture.
const PAD: f32 = 16.0;
/// The zooms − and + step through (screen px per picture pixel).
const STEPS: [f32; 14] = [0.1, 0.25, 0.33, 0.5, 0.67, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, MAX_ZOOM];

pub struct ViewWindow {
    /// The picture asked for (shown, or on its way).
    pub(crate) path: Option<PathBuf>,
    album: Option<Album>,
    /// The picture shown, numbered so its pixels are never another's.
    pub(crate) picture: Option<(usize, Picture)>,
    pub(crate) failed: Option<String>,
    /// The PDF shown, for its other pages.
    doc: Option<Arc<dyn nova_pdf::Document>>,
    loader: Worker<Job, Loaded>,
    pixels: Pixels,
    pub(crate) view: Option<View>,
    pub(crate) zoom: Option<Zoom>,
    /// The wheel and the touchpad moving a zoomed picture, each way.
    pan: [Scroller; 2],
    /// The picture held by the pointer: where it was.
    dragging: Option<(f32, f32)>,
    pub(crate) hits: Vec<Hit>,
    buttons: Buttons<Act>,
    hover: Option<(f32, f32)>,
    toast: Option<(String, Instant)>,
    loaded: usize,
}

impl ViewWindow {
    pub fn open(path: Option<PathBuf>, waker: Waker) -> Self {
        let mut w = Self {
            path: None,
            album: None,
            picture: None,
            failed: None,
            doc: None,
            loader: load::worker(waker.clone()),
            pixels: Pixels::new(waker),
            view: None,
            zoom: None,
            pan: [Scroller::stiff().keyed("pan-x"), Scroller::stiff().keyed("pan-y")],
            dragging: None,
            hits: Vec::new(),
            buttons: Buttons::default(),
            hover: None,
            toast: None,
            loaded: 0,
        };
        if let Some(path) = path {
            w.show(path, true);
        }
        w
    }

    /// Read `path` and show it once read (its folder's pictures too when `album`).
    fn show(&mut self, path: PathBuf, album: bool) {
        self.path = Some(path.clone());
        self.loader.push(Job { path, album });
    }

    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + TOAST));
    }

    /// The page `by` steps on in a PDF, else the picture in the folder,
    /// if there is one.
    pub(crate) fn go(&mut self, by: isize) {
        if let Some(next) = self.page_after(by) {
            self.loaded += 1;
            self.picture = Some((self.loaded, next));
            (self.zoom, self.view) = (None, None);
            self.pixels.forget();
            return;
        }
        let Some(album) = self.album.as_mut() else { return };
        let Some(next) = album.step(by).map(Path::to_path_buf) else { return };
        album.go(&next);
        self.show(next, false);
    }

    /// The PDF's page `by` steps on from the one shown.
    fn page_after(&self, by: isize) -> Option<Picture> {
        let (doc, (_, p)) = (self.doc.as_ref()?, self.picture.as_ref()?);
        let i = p.pages?.0.checked_add_signed(by)?;
        load::page(doc, i, p.bytes)
    }

    /// There is somewhere to go `by` steps on: a page or a picture.
    fn can_go(&self, by: isize) -> bool {
        self.picture.as_ref().and_then(|(_, p)| p.pages).is_some_and(|(i, n)| i.checked_add_signed(by).is_some_and(|j| j < n)) || self.album.as_ref().is_some_and(|a| a.step(by).is_some())
    }

    pub(crate) fn zoom_to(&mut self, k: f32, pos: Option<(f32, f32)>) {
        if let Some(v) = self.view {
            self.zoom = v.zoom_to(k, pos);
        }
    }

    /// − or + (`up`): the next of [`STEPS`], stopping at fitted.
    pub(crate) fn zoom_step(&mut self, up: bool) {
        let Some(v) = self.view else { return };
        let at = v.percent();
        let next = if up { STEPS.iter().copied().find(|s| *s > at * 1.01).unwrap_or(MAX_ZOOM) } else { STEPS.iter().rev().copied().find(|s| *s < at * 0.99).unwrap_or(0.0) };
        self.zoom_to((next * v.actual).max(v.fit), None);
    }

    /// Fitted ↔ the picture's own pixels, about `pos`.
    pub(crate) fn toggle_actual(&mut self, pos: Option<(f32, f32)>) {
        match self.view {
            Some(v) if v.zoomed() => self.zoom = None,
            Some(v) => self.zoom_to(v.actual, pos),
            None => {}
        }
    }

    fn pan_by(&mut self, dx: f32, dy: f32) -> bool {
        let Some(z) = self.zoom.as_mut() else { return false };
        z.center = (z.center.0 + dx / z.k, z.center.1 + dy / z.k);
        true
    }

    pub(crate) fn act(&mut self, cx: &mut Cx, act: Act) {
        match act {
            Act::Prev => self.go(-1),
            Act::Next => self.go(1),
            Act::ZoomOut => self.zoom_step(false),
            Act::ZoomIn => self.zoom_step(true),
            Act::Actual => self.toggle_actual(None),
            Act::Markup if self.doc.is_some() => {}
            Act::Markup => {
                if let Some(path) = &self.path {
                    cx.launch(vec![nova_launch::sibling("nova-shot").into(), path.into()]);
                }
            }
        }
        cx.redraw();
    }

    fn hit_at(&self, pos: (f32, f32)) -> Option<Hit> {
        self.hits.iter().find(|h| h.rect.contains(pos)).copied()
    }

    /// The name, and what the picture is: its size and place in the folder.
    fn heading(&self) -> (String, String) {
        let name = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Просмотр".into());
        let mut detail = Vec::new();
        if let Some((_, p)) = &self.picture {
            match p.pages {
                Some((i, n)) => detail.push(format!("стр. {} из {n}", i + 1)),
                None => detail.push(format!("{} × {}", p.width, p.height)),
            }
            detail.push(nova_words::size(p.bytes));
        }
        detail.extend(self.album.as_ref().and_then(Album::position));
        (name, detail.join(" · "))
    }

    /// The zoom in words.
    fn zoom_words(&self) -> String {
        match self.view {
            Some(v) if !v.zoomed() && v.fit < v.actual * 0.999 => "По размеру".into(),
            Some(v) if self.picture.is_some() => format!("{} %", (v.percent() * 100.0).round()),
            _ => String::new(),
        }
    }
}

impl App for ViewWindow {
    fn title(&self) -> String {
        self.heading().0
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        let now = Instant::now();
        if self.toast.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.toast = None;
        }
        let top = STRIP as f32;
        let room = RectF::new(PAD, top + PAD / 2.0, (look.size.0 - 2.0 * PAD).max(1.0), (look.size.1 - top - 1.5 * PAD).max(1.0));
        let drawn = &self.hits;
        self.buttons.frame(look.now, look.motion, |a| drawn.iter().any(|h| h.act == *a));
        let pressed = self.buttons.view();
        let mut hits = Vec::new();
        let (name, detail) = self.heading();
        let zoom_words = self.zoom_words();
        let mut ui = Ui::new(out, &mut hits, look.theme, look.mode, self.hover, &pressed);
        match &self.picture {
            Some((id, picture)) => {
                if let Some(z) = self.zoom.as_mut() {
                    z.center = (self.pan[0].frame(look, z.center.0 * z.k) / z.k, self.pan[1].frame(look, z.center.1 * z.k) / z.k);
                }
                let view = View::show(room, (picture.width, picture.height), self.zoom, look.scale as f32);
                self.view = Some(view);
                // The zoom keeps the centre it could show, and goes once fitted.
                self.zoom = self.zoom.and(view.zoomed().then(|| Zoom { k: view.k, center: view.center() }));
                match self.zoom {
                    Some(z) => {
                        self.pan[0].laid(z.center.0 * z.k);
                        self.pan[1].laid(z.center.1 * z.k);
                    }
                    None => self.pan.iter_mut().for_each(Scroller::halt),
                }
                if !view.zoomed() {
                    ui.shadow(view.rect);
                }
                if let Some((rect, bitmap, src)) = self.pixels.frame(*id, picture, &view, look.scale) {
                    ui.out.push(Prim::Bitmap { rect, bitmap, src: Some(src) });
                }
            }
            None => {
                self.view = None;
                let words = match (&self.failed, &self.path) {
                    (Some(err), _) => format!("Не удалось открыть: {err}"),
                    (None, Some(_)) => String::new(),
                    (None, None) => "Откройте картинку из Файлов".into(),
                };
                ui.words(&words, room, m);
            }
        }
        let bar = Bar {
            name: &name,
            detail: &detail,
            zoom: &zoom_words,
            prev: self.can_go(-1),
            next: self.can_go(1),
            zoom_out: self.view.is_some_and(View::zoomed),
            zoom_in: self.view.is_some_and(|v| v.percent() < MAX_ZOOM * 0.999),
            shown: self.picture.is_some(),
            markup: self.picture.as_ref().is_some_and(|(_, p)| p.pages.is_none()),
        };
        let controls = look.strip.map_or(0.0, |s| s.controls);
        ui.toolbar(&bar, look.size.0, top, controls, m);
        if let Some((text, _)) = &self.toast {
            ui.toast(text, room, m);
        }
        self.hits = hits;
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Press { pos, button: Button::Left, clicks, .. } => {
                match self.hit_at(pos) {
                    Some(h) => self.buttons.press(h.act, h.rect, pos),
                    None if self.view.is_some_and(|v| v.room.contains(pos)) && clicks == 2 => self.toggle_actual(Some(pos)),
                    None if self.zoom.is_some() => self.dragging = Some(pos),
                    None => {}
                }
                cx.redraw();
            }
            Event::Press { pos, button: Button::Middle, .. } if self.zoom.is_some() => self.dragging = Some(pos),
            Event::Motion { pos, .. } => {
                self.hover = Some(pos);
                if let Some(last) = self.dragging {
                    self.dragging = Some(pos);
                    self.pan_by(last.0 - pos.0, last.1 - pos.1);
                }
                let under = self.hit_at(pos);
                self.buttons.follow(under.as_ref().map(|h| (&h.act, h.rect)), pos);
                cx.redraw();
            }
            Event::Leave => {
                self.hover = None;
                cx.redraw();
            }
            Event::Release { pos, button, .. } => {
                if button == Button::Left && self.buttons.held().is_some() {
                    if let Some(act) = self.buttons.release(self.hit_at(pos).map(|h| h.act).as_ref()) {
                        self.act(cx, act);
                    }
                }
                self.dragging = None;
                cx.redraw();
            }
            Event::Scroll { pos, dx, dy, mods, source, time, stop } => {
                if mods.cmd() {
                    if let Some(v) = self.view {
                        self.zoom_to(v.k * 2f32.powf(-dy / 100.0), Some(pos));
                    }
                } else if self.zoom.is_some() {
                    self.pan[0].scroll(dx, source, time, stop);
                    self.pan[1].scroll(dy, source, time, stop);
                }
                cx.redraw();
            }
            Event::Key(k) => self.key(cx, &k),
            Event::LaunchFailed(err) => {
                self.say(format!("Не открылась Разметка: {err}"));
                cx.redraw();
            }
            _ => {}
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        for done in self.loader.answers() {
            if self.path.as_ref() != Some(&done.path) {
                continue;
            }
            if let Some(album) = done.album {
                self.album = Some(album);
            }
            match done.picture {
                Ok((picture, doc)) => {
                    self.loaded += 1;
                    self.picture = Some((self.loaded, picture));
                    (self.doc, self.failed) = (doc, None);
                }
                Err(err) => (self.picture, self.doc, self.failed) = (None, None, Some(err)),
            }
            self.pixels.forget();
            self.zoom = None;
        }
        cx.redraw();
    }

    fn redraw_at(&self) -> Option<Instant> {
        self.toast.as_ref().map(|(_, until)| *until)
    }

    fn animating(&self) -> bool {
        self.buttons.moving() || self.pan.iter().any(Scroller::moving)
    }

    fn moves_window(&self, pos: (f32, f32)) -> bool {
        pos.1 < STRIP as f32 && self.hit_at(pos).is_none()
    }
}

#[cfg(test)]
pub(crate) mod tests;

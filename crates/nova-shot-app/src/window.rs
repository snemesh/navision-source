// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The editor's window: the pointer over the toolbar, the picture and the
//! AI card becomes the document's calls; saving, copying and the AI run
//! off the main thread. Closing the window keeps what was drawn (it is
//! written first). Glass buttons act when let go over them
//! ([`nova_app::press`]). What screen readers and agents see of it is
//! [`access`]'s.

mod access;

use crate::{
    ai::Analyst,
    claim::Claim,
    style_menu::{Popover, Samples},
    card::layout::{self as card_layout, Place},
    handoff::Handoff,
    layers::Layers,
    original::Originals,
    prompts::Prompts,
    save::{Job, Saver},
    tips::{self, Tips},
    sheet::Sheet,
    ui::{Act, Hit, Ui},
    view::{Edges, View, Zoom},
};
use nova_anim::RectF;
use nova_app::{press::Buttons, App, Button, Cx, Event, Look, Measure, Mode, Prim, Scroller, Waker};
use nova_shot::{image::Image, Document, Edit, ToolKind, PALETTE};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a message stays.
const TOAST: Duration = Duration::from_millis(2400);
/// How near (logical px) a press finds a mark or a handle.
const REACH: f32 = 7.0;

pub struct ShotWindow {
    /// Where the marked-up picture is written: the picture itself, or
    /// beside it when it is not a PNG.
    pub(crate) path: PathBuf,
    /// Nothing is at [`Self::path`] yet (a picture that is not a PNG, not
    /// written yet): an unchanged copy is drawn, not read from it.
    pub(crate) fresh: bool,
    /// [`Self::path`] is only the name the marked copy wants until its first
    /// write takes it (another window may take it first): [`Claim`].
    pub(crate) claim: Option<Arc<Claim>>,
    /// The AI answer's `.md` beside the picture: its own once the first
    /// answer took the name, never a file it did not write.
    pub(crate) answer: Arc<Claim>,
    pub(crate) doc: Option<Document>,
    failed: Option<String>,
    pub(crate) waker: Waker,
    layers: Layers,
    pub(crate) saver: Saver,
    /// Where the picture was in the last frame.
    pub(crate) view: Option<View>,
    /// Zoomed in (fitted without it).
    pub(crate) zoom: Option<Zoom>,
    /// The middle button drags the zoomed picture: where it was.
    panning: Option<(f32, f32)>,
    /// The wheel and the touchpad moving the zoomed picture about, each
    /// way in px at its zoom; and the AI card's answer.
    pan: [Scroller; 2],
    card_scroll: Scroller,
    pub(crate) hits: Vec<Hit>,
    /// The left button went down on the picture.
    pub(crate) pressing: bool,
    /// The glass buttons held down or springing back.
    buttons: Buttons<Act>,
    toast: Option<(String, Instant)>,
    pub(crate) analyst: Analyst,
    pub(crate) prompts: Prompts,
    /// Where the prompts are kept (another file in tests).
    pub(crate) prompts_path: PathBuf,
    /// The AI card is folded to its header.
    pub(crate) folded: bool,
    /// The menu of prompts is open.
    pub(crate) menu: bool,
    /// What hangs open from the toolbar (a tool's styles, the colours,
    /// the weights), and the menus' samples.
    pub(crate) style_menu: Option<Popover>,
    arrow_samples: Samples<(nova_shot::Head, bool)>,
    text_samples: Samples<nova_shot::TextFrame>,
    width_samples: Samples<nova_shot::Width>,
    pub(crate) handoff: Handoff,
    /// The picture's text being read (⇧⌘C).
    pub(crate) ocr: crate::ocr::Ocr,
    tips: Tips,
    /// The user's own prompt being written.
    pub(crate) sheet: Option<Sheet>,
    /// The CLI the AI asks through, instead of the one found (tests).
    pub(crate) agent_program: Option<PathBuf>,
    /// The screenshot as it was before it was first written over.
    pub(crate) originals: Originals,
}

impl ShotWindow {
    /// The picture at `path`, read here (tests).
    #[cfg(test)]
    pub fn open(path: PathBuf, waker: Waker) -> Self {
        let image = nova_shot::image::load(&path);
        Self::with(path, image, waker)
    }

    /// The picture at `source`, already read (`image`).
    pub fn with(source: PathBuf, image: Result<Image, String>, waker: Waker) -> Self {
        let family = nova_app::look::load_theme().fonts.ui.clone();
        let png = nova_shot::image::is_png(&source);
        let claim = (!png).then(|| Arc::new(Claim::new(source.clone())));
        let path = if png { source } else { nova_shot::image::marked_path(&source) };
        let fresh = !path.exists();
        let (doc, failed) = match image {
            Ok(image) => (Some(Document::new(image, &family)), None),
            Err(err) => {
                tracing::warn!(%err, "cannot open the picture");
                (None, Some(format!("Не удалось открыть снимок: {err}")))
            }
        };
        let originals = Originals::new(Originals::default_dir(), &path);
        Self {
            path,
            fresh,
            claim,
            answer: Arc::new(Claim::numbered()),
            doc,
            failed,
            waker,
            layers: Layers::default(),
            saver: Saver::default(),
            view: None,
            zoom: None,
            panning: None,
            pan: [Scroller::stiff().keyed("pan-x"), Scroller::stiff().keyed("pan-y")],
            card_scroll: Scroller::stiff().keyed("card"),
            hits: Vec::new(),
            pressing: false,
            buttons: Buttons::default(),
            toast: None,
            analyst: Analyst::default(),
            prompts: Prompts::load_from(&Prompts::path()),
            prompts_path: Prompts::path(),
            folded: false,
            menu: false,
            style_menu: None,
            arrow_samples: Samples::default(),
            text_samples: Samples::default(),
            width_samples: Samples::default(),
            handoff: Handoff::default(),
            ocr: Default::default(),
            tips: Tips::default(),
            sheet: None,
            agent_program: None,
            originals,
        }
    }

    /// The tool to start with.
    pub fn pick_tool(&mut self, tool: ToolKind) {
        if let Some(doc) = self.doc.as_mut() {
            doc.set_tool(tool);
        }
    }

    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + TOAST));
    }

    /// What the picture shows: while cropping, all the crop can reach (the
    /// picture and the canvas the marks grew); else what is kept.
    fn region(doc: &Document) -> RectF {
        if doc.tool == ToolKind::Crop { doc.world() } else { doc.crop() }
    }

    /// Save, copy, or both, on the saver's thread.
    pub(crate) fn save(&mut self, write: bool, copy: bool, close: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.end_typing();
        let dirty = doc.dirty();
        let job = Job {
            write: (write && dirty).then(|| self.path.clone()),
            claim: self.claim.clone(),
            originals: Some(self.originals.dir.clone()),
            unchanged: Self::unchanged(&self.path, self.fresh, dirty),
            copy,
            close,
            ..Job::new(doc.export(), doc.fonts(), doc.family().to_owned(), doc.changes())
        };
        self.saver.start(job, &self.waker);
    }

    /// The file to copy when nothing changed: none while nothing is
    /// written yet (the picture is drawn then).
    pub(crate) fn unchanged(path: &std::path::Path, fresh: bool, dirty: bool) -> Option<PathBuf> {
        (!dirty && !fresh).then(|| path.to_path_buf())
    }

    pub(crate) fn act(&mut self, cx: &mut Cx, act: Act) {
        let now = Instant::now();
        // A line of the «»» menu does what its button does, and the menu closes.
        if self.style_menu == Some(Popover::More) && !matches!(act, Act::More | Act::Bar) {
            self.style_menu = None;
        }
        match act {
            Act::Copy => self.save(false, true, false),
            Act::Revert => self.revert(),
            Act::Done => self.save(true, true, true),
            Act::Preset => self.menu = !self.menu,
            Act::MenuAway => (self.menu, self.style_menu) = (false, None),
            Act::More => self.toggle(Popover::More),
            Act::Tool(t) => self.tool_act(t),
            Act::Head(_) | Act::Curved => self.arrow_act(act),
            Act::TextFrame(frame) => self.text_act(frame),
            Act::Colors => self.toggle(Popover::Colors),
            Act::Widths => self.toggle(Popover::Widths),
            Act::Prompt(i) => self.pick_prompt(i, now),
            Act::AiSend => self.hand_on(),
            Act::AiCopy => self.copy_answer(),
            Act::AiText => {
                cx.copy(self.analyst.text.trim().to_owned());
                self.say("Текст скопирован");
            }
            Act::AiAgain => self.ask_again(now),
            Act::AiFold => self.folded = !self.folded,
            Act::AiClose => {
                (self.menu, self.folded) = (false, false);
                self.analyst.dismiss();
            }
            Act::EditPrompt => {
                self.menu = false;
                self.sheet = Some(Sheet::new(&self.prompts.own));
            }
            Act::SheetSave => self.save_sheet(now),
            Act::SheetCancel => self.sheet = None,
            Act::Bar | Act::Card | Act::Sheet | Act::SheetField => {}
            Act::Color(_) | Act::Width(_) | Act::Undo | Act::Redo => {
                let Some(doc) = self.doc.as_mut() else { return };
                self.style_menu = None;
                match act {
                    Act::Color(i) => doc.set_color(PALETTE[i].1),
                    Act::Width(w) => doc.set_width(w),
                    Act::Undo => {
                        doc.undo();
                    }
                    _ => {
                        doc.redo();
                    }
                }
            }
        }
        self.changed(now);
        cx.redraw();
    }

    /// Where the button doing `act` was last drawn.
    #[cfg(test)]
    pub(crate) fn hits_for(&self, act: Act) -> Option<RectF> {
        self.hits.iter().find(|h| h.act == act).map(|h| h.rect)
    }

    /// The topmost button or surface under `pos`, as last drawn.
    fn hit_at(&self, pos: (f32, f32)) -> Option<Hit> {
        self.hits.iter().find(|h| nova_shot::geom::contains(h.rect, pos)).copied()
    }

    /// A press on the stage: on the picture or beside it, where a mark
    /// takes the canvas along ([`nova_shot::doc`]); off the stage it lets go.
    fn press(&mut self, pos: (f32, f32), clicks: u32, shift: bool) {
        let (Some(doc), Some(view)) = (self.doc.as_mut(), self.view) else { return };
        if !nova_shot::geom::contains(view.stage(), pos) {
            doc.escape();
            return;
        }
        doc.press_with(view.to_picture(pos), REACH / view.k, clicks, shift);
        self.pressing = true;
    }
}

impl App for ShotWindow {
    fn title(&self) -> String {
        let name = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Снимок".into());
        match &self.doc {
            Some(doc) if doc.dirty() => format!("{name} — изменён"),
            _ => name,
        }
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        let now = Instant::now();
        self.tick(now);
        if self.toast.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.toast = None;
        }
        let mut hits = Vec::new();
        let busy = self.saver.busy();
        // Messages go above the card under the picture, or under the picture beside it.
        let mut toast_at = (look.size.0 / 2.0, look.size.1);
        let drawn = &self.hits;
        self.buttons.frame(look.now, look.motion, |a| drawn.iter().any(|h| h.act == *a));
        let pressed = self.buttons.view();
        {
            let hover = if self.pressing { None } else { self.tips.pos };
            let mut ui = Ui::new(out, &mut hits, look.theme, look.mode).hovering(hover).pressing(&pressed);
            match &self.doc {
                None => ui.failure(self.failed.as_deref().unwrap_or(""), look.size, m),
                Some(doc) => {
                    let region = Self::region(doc);
                    let card = self.analyst.shown().then(|| card_layout::layout(&self.analyst, self.folded, look.size, (region.w, region.h), m));
                    if let Some(c) = &card {
                        self.analyst.scroll = self.card_scroll.frame(look, self.analyst.scroll).clamp(0.0, c.max_scroll());
                        self.card_scroll.laid(self.analyst.scroll);
                    }
                    let edges = card.as_ref().map_or(Edges::default(), |c| c.edges(look.size));
                    if let Some(z) = self.zoom.as_mut() {
                        z.center = (self.pan[0].frame(look, z.center.0 * z.k) / z.k, self.pan[1].frame(look, z.center.1 * z.k) / z.k);
                    }
                    let view = View::show(look.size, region, edges, self.zoom);
                    self.view = Some(view);
                    // The zoom keeps the centre it could show (a scroll past
                    // the edge does not pile up), and goes once the picture fits.
                    self.zoom = self.zoom.and((!view.fitted()).then(|| Zoom { k: view.k, center: view.center() }));
                    match self.zoom {
                        Some(z) => {
                            self.pan[0].laid(z.center.0 * z.k);
                            self.pan[1].laid(z.center.1 * z.k);
                        }
                        None => self.pan.iter_mut().for_each(Scroller::halt),
                    }
                    toast_at = match &card {
                        Some(c) if c.place == Place::Side => (view.room.x + view.room.w / 2.0, look.size.1),
                        Some(c) => (look.size.0 / 2.0, c.rect.y),
                        None => toast_at,
                    };
                    ui.stage(view.room);
                    ui.picture_shadow(view.rect);
                    if let Some((rect, bitmap, src)) = self.layers.picture(doc.image(), doc.backdrop(), &view, look.scale, look.mode == Mode::Dark, &self.waker) {
                        ui.out.push(Prim::Bitmap { rect, bitmap, src: Some(src) });
                    }
                    // Spotlights dim the picture under the marks.
                    if let Some((rect, bitmap)) = self.layers.spotlight(&doc.spots(), doc.unit, &view, look.scale) {
                        ui.out.push(Prim::Bitmap { rect, bitmap, src: None });
                    }
                    // The mark being drawn shows past the picture, where the canvas will grow.
                    let live = doc.live();
                    // A spotlight is drawn by the dim layer alone.
                    for mark in doc.marks().iter().filter(|m| !matches!(m.shape, nova_shot::Shape::Spot(_))) {
                        let clip = if live == Some(mark.id) { view.stage() } else { view.rect };
                        if let Some((rect, bitmap)) = self.layers.mark(mark, doc, &view, clip, look.scale) {
                            ui.out.push(Prim::Bitmap { rect, bitmap, src: None });
                        }
                    }
                    self.layers.keep_only(doc.marks());
                    if doc.tool == ToolKind::Crop {
                        ui.crop(doc, &view);
                    }
                    ui.selection(doc, &view);
                    ui.caret(doc, &view);
                    let title = self.heading();
                    let tucked = ui.toolbar(doc, self.style_menu, look.size, look.strip, &title, busy, self.originals.kept, m);
                    if let Some(open) = self.style_menu {
                        let opener = match open {
                            Popover::Tool(t) => Act::Tool(t),
                            Popover::Colors => Act::Colors,
                            Popover::Widths => Act::Widths,
                            Popover::More => Act::More,
                        };
                        // What opened from the «»» menu hangs from «»».
                        let anchor = |a: Act| ui.hits.iter().find(|h| h.act == a).map(|h| h.rect);
                        if let Some(anchor) = anchor(opener).or_else(|| anchor(Act::More)) {
                            let color = doc.selected().map_or(doc.color, |m| m.color);
                            match open {
                                Popover::More => ui.more_menu(anchor, &tucked, doc.tool, look.size, m),
                                Popover::Colors => ui.color_popover(anchor, color, look.size),
                                Popover::Widths => {
                                    let width = doc.selected().map_or(doc.width, |m| m.width);
                                    ui.style_menu(anchor, crate::wells::width_rows(width, color, &mut self.width_samples, look.scale), look.size, m);
                                }
                                Popover::Tool(ToolKind::Text) => ui.style_menu(anchor, crate::text_menu::rows(doc, &mut self.text_samples, look.scale), look.size, m),
                                Popover::Tool(_) => ui.style_menu(anchor, crate::arrow_menu::rows(doc, &mut self.arrow_samples, look.scale), look.size, m),
                            }
                        }
                    }
                    if let Some(c) = &card {
                        let anchor = ui.card(c, &self.analyst, self.prompts.name(), now, m);
                        if self.menu {
                            ui.prompt_menu(anchor, self.prompts.preset, look.size, m);
                        }
                    }
                }
            }
            if let Some(sheet) = self.sheet.as_mut() {
                ui.sheet(sheet, look.size, m);
            }
            if let Some((text, _)) = &self.toast {
                ui.toast(text, toast_at, m);
            }
            // The tooltip of the button the pointer rests on, if it is still there.
            if let Some(h) = self.tips.tip(now).filter(|h| self.sheet.is_none() && ui.hits.contains(h)) {
                if let Some(words) = tips::text(h.act, self.folded) {
                    ui.tooltip(&words, h.rect, look.size, m);
                }
            }
        }
        // Each region was pushed after what lies under it: topmost first.
        hits.reverse();
        self.hits = hits;
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        let now = Instant::now();
        match event {
            Event::Press { pos, button: Button::Left, clicks, mods } => {
                self.tips.quiet();
                match self.hit_at(pos) {
                    // A glass button goes in now and acts when let go over it.
                    Some(h) if h.act.glass() => self.buttons.press(h.act, h.rect, pos),
                    Some(h) if h.act == Act::SheetField => {
                        if let Some(sheet) = self.sheet.as_mut() {
                            sheet.press(pos, clicks, mods.shift);
                        }
                    }
                    Some(h) => self.act(cx, h.act),
                    None if self.sheet.is_none() => self.press(pos, clicks, mods.shift),
                    None => {}
                }
                cx.redraw();
            }
            Event::Press { pos, button: Button::Middle, .. } if self.zoom.is_some() => self.panning = Some(pos),
            Event::Motion { pos, .. } if self.panning.is_some() => {
                let last = self.panning.replace(pos).unwrap_or(pos);
                if self.pan(last.0 - pos.0, last.1 - pos.1) {
                    cx.redraw();
                }
            }
            Event::Release { button: Button::Middle, .. } => self.panning = None,
            Event::Motion { pos, .. } if self.sheet.as_ref().is_some_and(Sheet::held) => {
                if let Some(sheet) = self.sheet.as_mut() {
                    sheet.drag_to(pos);
                }
                cx.redraw();
            }
            Event::Release { button: Button::Left, .. } if self.sheet.as_ref().is_some_and(Sheet::held) => {
                if let Some(sheet) = self.sheet.as_mut() {
                    sheet.release();
                }
            }
            Event::Motion { pos, mods } if self.pressing => {
                if let (Some(doc), Some(view)) = (self.doc.as_mut(), self.view) {
                    doc.drag(view.on_stage(pos), mods.shift);
                    cx.redraw();
                }
            }
            Event::Motion { pos, .. } => {
                let under = self.hit_at(pos);
                let pressed = self.buttons.follow(under.as_ref().map(|h| (&h.act, h.rect)), pos);
                if self.tips.moved(pos, under, now) || pressed {
                    cx.redraw();
                }
            }
            Event::Leave => {
                if self.tips.left() {
                    cx.redraw();
                }
            }
            Event::Release { pos, button: Button::Left, .. } if self.buttons.held().is_some() => {
                if let Some(act) = self.buttons.release(self.hit_at(pos).map(|h| h.act).as_ref()) {
                    self.act(cx, act);
                }
                cx.redraw();
            }
            Event::Release { button: Button::Left, .. } if self.pressing => {
                self.pressing = false;
                if let Some(doc) = self.doc.as_mut() {
                    doc.release();
                }
                self.changed(now);
                cx.redraw();
            }
            Event::Scroll { pos, dx, dy, mods, source, time, stop } => {
                if self.hit_at(pos).is_some_and(|h| h.act == Act::Card) {
                    self.card_scroll.scroll(dy, source, time, stop);
                    cx.redraw();
                } else if mods.cmd() {
                    self.zoom_by(2f32.powf(-dy / 100.0), Some(pos));
                    cx.redraw();
                } else if self.zoom.is_some() {
                    self.pan[0].scroll(dx, source, time, stop);
                    self.pan[1].scroll(dy, source, time, stop);
                    cx.redraw();
                }
            }
            Event::Key(k) => self.key(cx, &k),
            Event::Paste(text) => {
                if let Some(sheet) = self.sheet.as_mut() {
                    sheet.field.paste(&text);
                } else if let Some(doc) = self.doc.as_mut() {
                    doc.edit(Edit::Paste(text));
                }
                cx.redraw();
            }
            // Dictation's words as they are heard, before they are committed.
            Event::Preedit(text) => {
                if self.sheet.is_none() && self.doc.as_mut().is_some_and(|d| d.set_preedit(&text)) {
                    cx.redraw();
                }
            }
            Event::Text(text) => {
                if let Some(sheet) = self.sheet.as_mut() {
                    sheet.field.paste(&text);
                    cx.redraw();
                } else if let Some(doc) = self.doc.as_mut() {
                    if doc.edit(Edit::Paste(text)) != nova_shot::Typed::Not {
                        cx.redraw();
                    }
                }
            }
            _ => {}
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        let now = Instant::now();
        for done in self.saver.poll() {
            self.finished(cx, done);
        }
        self.poll_revert(cx);
        if let Some(read) = self.ocr.poll() {
            self.text_read(cx, read);
        }
        if self.analyst.poll(now) {
            self.answered();
        }
        match self.handoff.poll() {
            Some(Ok(())) => self.say("Открыт чат Помощника: проверьте текст и отправьте"),
            Some(Err(err)) => {
                tracing::warn!(%err, "cannot hand the answer to Помощник");
                self.say("Помощник недоступен");
            }
            None => {}
        }
        self.tick(now);
        cx.redraw();
    }

    fn redraw_at(&self) -> Option<Instant> {
        let now = Instant::now();
        [self.toast.as_ref().map(|(_, until)| *until), self.analyst.next_wake(now), self.tips.due(now)].into_iter().flatten().min()
    }

    fn animating(&self) -> bool {
        self.buttons.moving() || self.card_scroll.moving() || self.pan.iter().any(Scroller::moving)
    }

    fn moves_window(&self, pos: (f32, f32)) -> bool {
        self.strip_moves(pos, self.hit_at(pos).map(|h| h.act))
    }

    fn text_field(&self) -> Option<RectF> {
        let (doc, view) = (self.doc.as_ref()?, self.view?);
        doc.caret().map(|c| view.window_rect(c))
    }

    fn busy(&self) -> bool {
        self.saver.busy() || self.originals.busy()
    }

    fn access(&self, drawn: &[Prim]) -> Vec<nova_app::access::Node> {
        self.access_nodes(drawn)
    }

    fn access_act(&mut self, cx: &mut Cx, node: &nova_app::access::Node, act: &nova_app::access::Act) -> bool {
        self.access_do(cx, node, act)
    }

    /// Closing keeps the marks (the picture is written first); the AI stops.
    fn closing(&mut self, _cx: &mut Cx) {
        self.analyst.cancel();
        if self.doc.as_ref().is_some_and(|d| d.dirty()) && !self.saver.busy() {
            self.save(true, false, false);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nova_app::{Key, KeyEvent, Mods};
    use nova_shot::Image;
    use std::sync::Arc;

    pub(crate) fn window() -> (ShotWindow, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nova-shot-win-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("shot.png");
        let img = Image { width: 800, height: 450, rgba: [200u8, 210, 230, 255].repeat(800 * 450) };
        std::fs::write(&path, nova_shot::image::encode_png(800, 450, &img.rgba).unwrap()).unwrap();
        let mut w = ShotWindow::open(path.clone(), Arc::new(|| {}));
        w.originals = Originals::new(dir.join("originals"), &path);
        w.prompts = Prompts::default();
        w.prompts_path = dir.join("ai-arrow.json");
        (w, path)
    }

    /// T47: the picture's two pans and the card's list each have a key of
    /// their own, and stay stiff (no rubber band past an edge).
    #[test]
    fn scroll_keys_each_scroller_its_own() {
        let (w, path) = window();
        let all = [&w.pan[0], &w.pan[1], &w.card_scroll];
        let keys: Vec<Option<String>> = all.iter().map(|s| s.key().map(str::to_owned)).collect();
        assert!(all.iter().all(|s| s.is_stiff()), "the pans and the card stop dead at an edge, keyed or not");
        assert!(keys.iter().all(Option::is_some), "every scroller is keyed: {keys:?}");
        let distinct: std::collections::HashSet<_> = keys.iter().flatten().collect();
        assert_eq!(distinct.len(), keys.len(), "no two share a key: {keys:?}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
    }

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    pub(crate) fn draw(w: &mut ShotWindow) -> Vec<Prim> {
        draw_with(w, None, (1000.0, 700.0))
    }

    /// A frame of `size` with the title strip (or without).
    pub(crate) fn draw_with(w: &mut ShotWindow, strip: Option<nova_app::Strip>, size: (f32, f32)) -> Vec<Prim> {
        let theme = nova_app::look::load_theme();
        let look = Look { size, theme: &theme, mode: nova_app::Mode::Light, focused: true, scale: 1.0, now: Instant::now(), motion: true, strip };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    pub(crate) fn drag(w: &mut ShotWindow, from: (f32, f32), to: (f32, f32)) {
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: from, button: Button::Left, clicks: 1, mods: Mods::default() });
        w.event(&mut cx, Event::Motion { pos: to, mods: Mods::default() });
        w.event(&mut cx, Event::Release { pos: to, button: Button::Left, mods: Mods::default() });
    }

    /// Where `act` was last drawn to be pressed.
    pub(crate) fn hit_rect(w: &ShotWindow, act: Act) -> Option<RectF> {
        w.hits.iter().find(|h| h.act == act).map(|h| h.rect)
    }

    /// Wake until the saver is done (it runs on a thread).
    pub(crate) fn settle(w: &mut ShotWindow) {
        let until = Instant::now() + Duration::from_secs(20);
        while w.saver.busy() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
            w.wake(&mut Cx::default());
        }
    }

    #[test]
    fn an_arrow_dragged_on_the_picture_is_drawn_over_it() {
        let (mut w, path) = window();
        let prims = draw(&mut w);
        let bitmaps = |p: &[Prim]| p.iter().filter(|p| matches!(p, Prim::Bitmap { .. })).count();
        assert_eq!(bitmaps(&prims), 1, "the picture");
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 50.0, v.rect.y + 50.0), (v.rect.x + 300.0, v.rect.y + 200.0));
        assert_eq!(w.doc.as_ref().unwrap().marks().len(), 1);
        assert!(w.title().ends_with("изменён"));
        assert_eq!(bitmaps(&draw(&mut w)), 2, "the picture and the arrow");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_arrow_from_beside_the_picture_grows_what_is_saved() {
        let (mut w, path) = window();
        draw(&mut w);
        let v = w.view.unwrap();
        // From the stage left of the picture onto it.
        let from = (v.rect.x - 60.0, v.rect.y + 100.0);
        drag(&mut w, from, (v.rect.x + 200.0, v.rect.y + 100.0));
        let crop = w.doc.as_ref().unwrap().crop();
        assert!(crop.x < -50.0 && crop.w > 850.0, "{crop:?}");
        draw(&mut w);
        assert!(w.view.unwrap().rect.w > v.rect.w || w.view.unwrap().k < v.k, "the canvas is shown whole");
        w.save(true, false, false);
        settle(&mut w);
        let (pw, ph) = nova_shot::image::png_size(&path).unwrap();
        assert!(pw > 850 && ph == 450, "{pw}×{ph}");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_spotlight_lays_one_dim_layer_over_the_picture() {
        let (mut w, path) = window();
        let bitmaps = |p: &[Prim]| p.iter().filter(|p| matches!(p, Prim::Bitmap { .. })).count();
        assert_eq!(bitmaps(&draw(&mut w)), 1);
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: Key::Char('ы'), mods: Mods::default(), text: Some("ы".into()), repeat: false }));
        assert_eq!(w.doc.as_ref().unwrap().tool, ToolKind::Spot, "S on the Russian layout");
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 100.0, v.rect.y + 100.0), (v.rect.x + 300.0, v.rect.y + 200.0));
        drag(&mut w, (v.rect.x + 400.0, v.rect.y + 100.0), (v.rect.x + 500.0, v.rect.y + 200.0));
        let prims = draw(&mut w);
        let spot = prims.iter().filter_map(|p| if let Prim::Bitmap { rect, bitmap, src: None } = p { Some((*rect, bitmap.clone())) } else { None }).find(|(r, _)| *r == w.view.unwrap().rect);
        assert!(spot.is_some(), "one layer the picture's size for both");
        assert_eq!(bitmaps(&prims), 2, "the picture and the dim; a spotlight itself draws nothing");
        assert_eq!(draw(&mut w).iter().filter_map(|p| if let Prim::Bitmap { bitmap, src: None, .. } = p { Some(bitmap.id()) } else { None }).next(), spot.map(|s| s.1.id()), "kept while nothing changes");
        w.act(&mut Cx::default(), Act::Undo);
        w.act(&mut Cx::default(), Act::Undo);
        assert_eq!(bitmaps(&draw(&mut w)), 1, "gone with them");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn dictated_words_show_while_they_are_heard() {
        let (mut w, path) = window();
        draw(&mut w);
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Text));
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 40.0, v.rect.y + 40.0), (v.rect.x + 40.0, v.rect.y + 40.0));
        let text = |w: &ShotWindow| match &w.doc.as_ref().unwrap().marks()[0].shape {
            nova_shot::Shape::Text { text, .. } => text.clone(),
            _ => panic!(),
        };
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Preedit("Кнопка съе".into()));
        assert!(cx.redraws());
        assert_eq!(text(&w), "Кнопка съе", "before dictation ends");
        w.event(&mut cx, Event::Text("Кнопка съехала ".into()));
        w.event(&mut cx, Event::Preedit("вправо".into()));
        assert_eq!(text(&w), "Кнопка съехала вправо");
        w.event(&mut cx, Event::Text("вправо".into()));
        w.event(&mut cx, Event::Preedit(String::new()));
        assert_eq!(text(&w), "Кнопка съехала вправо");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn keys_pick_tools_in_either_layout_and_type_text() {
        let (mut w, path) = window();
        draw(&mut w);
        let key = |w: &mut ShotWindow, key: Key, text: Option<&str>| {
            w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods: Mods::default(), text: text.map(Into::into), repeat: false }));
        };
        key(&mut w, Key::Char('е'), Some("е"));
        assert_eq!(w.doc.as_ref().unwrap().tool, ToolKind::Text, "T on the Russian layout");
        let v = w.view.unwrap();
        w.event(&mut Cx::default(), Event::Press { pos: (v.rect.x + 40.0, v.rect.y + 40.0), button: Button::Left, clicks: 1, mods: Mods::default() });
        w.event(&mut Cx::default(), Event::Release { pos: (v.rect.x + 40.0, v.rect.y + 40.0), button: Button::Left, mods: Mods::default() });
        key(&mut w, Key::Char('О'), Some("О"));
        key(&mut w, Key::Char('к'), Some("к"));
        assert!(w.text_field().is_some(), "the caret for the input method");
        key(&mut w, Key::Enter, None);
        let doc = w.doc.as_ref().unwrap();
        assert!(matches!(&doc.marks()[0].shape, nova_shot::Shape::Text { text, .. } if text == "Ок"));
        assert!(doc.editing().is_none());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn done_goes_in_where_pressed_and_saves_when_let_go_over_it() {
        let (mut w, path) = window();
        draw(&mut w);
        let done = w.hits.iter().find(|h| h.act == Act::Done).map(|h| h.rect).expect("«Готово» is drawn");
        let on = (done.x + done.w * 0.8, done.y + done.h * 0.5);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: on, button: Button::Left, clicks: 1, mods: Mods::default() });
        assert!(cx.redraws() && w.animating() && !w.saver.busy(), "held: nothing saved yet");
        std::thread::sleep(Duration::from_millis(40));
        let prims = draw(&mut w);
        let lit = prims.iter().find_map(|p| match p {
            Prim::Plate { id, style, .. } if id.starts_with("shot-done-") && style.grow > 1.0 => Some(style.spot_at),
            _ => None,
        });
        assert!(lit.is_some_and(|(x, y)| (x - 0.8).abs() < 1e-3 && (y - 0.5).abs() < 1e-3), "lit from where it was touched: {lit:?}");
        // Off it and let go: nothing.
        w.event(&mut cx, Event::Motion { pos: (on.0, on.1 + 300.0), mods: Mods::default() });
        w.event(&mut cx, Event::Release { pos: (on.0, on.1 + 300.0), button: Button::Left, mods: Mods::default() });
        assert!(!w.saver.busy(), "let go elsewhere");
        w.event(&mut cx, Event::Press { pos: on, button: Button::Left, clicks: 1, mods: Mods::default() });
        w.event(&mut cx, Event::Release { pos: on, button: Button::Left, mods: Mods::default() });
        assert!(w.saver.busy(), "let go over it, it saves");
        settle(&mut w);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn closing_writes_what_was_drawn() {
        let (mut w, path) = window();
        draw(&mut w);
        let v = w.view.unwrap();
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Box));
        drag(&mut w, (v.rect.x + 20.0, v.rect.y + 20.0), (v.rect.x + 200.0, v.rect.y + 120.0));
        let before = std::fs::read(&path).unwrap();
        w.closing(&mut Cx::default());
        assert!(w.busy());
        settle(&mut w);
        assert!(!w.busy());
        assert_ne!(std::fs::read(&path).unwrap(), before, "the file has the box now");
        assert!(!w.doc.as_ref().unwrap().dirty());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

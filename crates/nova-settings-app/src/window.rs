// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Settings window: the open section's model as the compositor sends
//! it, drawn by `nova-shell-ui` as the panel draws it, and what a press,
//! a slider or a key on it means — sent back as a [`SettingsAction`]. The
//! window holds nothing of its own but which section is open, where the
//! pointer is, the slider it holds and how far its page and sidebar are
//! scrolled ([`nova_app::Scroller`], as macOS scrolls).

mod dispatcher;
mod fields;
mod phone;

use crate::link::{Heard, Link};
use crate::nav::{Nav, Typed};
use crate::{keys, TITLE_STRIP};
use nova_anim::RectF;
use nova_app::{access, App, Button, Cx, Event, Look, Measure, Prim, ScrollSource, Scroller};
use nova_ipc::{Request, SectionId, SectionModel, SettingsAction, SliderKey};
use nova_paint::hint::HintKind;
use nova_paint::TextStyle;
use nova_shell_ui::settings::NavAction;
use nova_shell_ui::{Action, Hit, Scene, ScrollAsk, ScrollPart, Scrolls, SettingsView, ShellInput};

/// Between the header's text and the frame's controls.
const HEAD_GAP: f32 = 16.0;

pub struct SettingsWindow {
    dispatcher: Option<crate::dispatcher::Local>,
    /// Телефон's page, owned here ([`crate::phone`]).
    phone: Option<crate::phone::Local>,
    link: Box<dyn Link>,
    /// The section shown, the sections seen, the search.
    nav: Nav,
    model: Option<SectionModel>,
    /// Why there is no model, in the user's words.
    note: Option<String>,
    /// The last frame, for presses and for screen readers.
    scene: Scene,
    pointer: (f32, f32),
    hover: Option<Hit>,
    /// The slider the pointer holds, and its track.
    slide: Option<(SliderKey, RectF)>,
    /// «Уменьшить прозрачность»: glass drawn nearly opaque, as the panel
    /// draws it ([`ShellInput::solid`]); read from the settings file.
    solid: bool,
    /// The places to press the compositor was last told of.
    told_hits: Vec<nova_ipc::ShellHit>,
    /// Segments' chosen plates sliding to a new choice, as the panel's did
    /// on the compositor's frame clock: here on the window's frames.
    slides: nova_paint::Slides<String>,
    /// The page and the sidebar: their scrollers and offsets as last laid out.
    page: Scrolling,
    sidebar: Scrolling,
    /// The part the fingers on the touchpad scroll, from their first move
    /// to their lifting.
    fingers: Option<ScrollPart>,
    /// The page left fading out as the next section's comes in.
    turn: crate::turn::Turn,
    /// The pointer in the text fields: a drag, the lines shown, the menu.
    fields: fields::Fields,
}

/// One scrolled part of the window.
#[derive(Default)]
struct Scrolling {
    scroller: Scroller,
    at: f32,
    /// What the page last asked to keep in sight ([`nova_shell_ui::Scrolled::keep`]).
    kept: Option<RectF>,
    /// It was moved to bring that into sight: one more frame to show it.
    again: bool,
}

/// Room left over and under what is brought into sight.
const KEEP_MARGIN: f32 = 16.0;

impl Scrolling {
    /// The part's, its scroller keyed as its `Hint::Scroll` ([`ScrollPart::key`]).
    fn of(part: ScrollPart) -> Self {
        Self { scroller: Scroller::default().keyed(part.key()), ..Self::default() }
    }

    /// This frame's ask ([`Scroller::frame`]).
    fn ask(&mut self, look: &Look<'_>) -> ScrollAsk {
        self.again = false;
        let offset = self.scroller.frame(look, self.at);
        ScrollAsk { offset, over: self.scroller.over() }
    }

    /// Where the layout stopped it ([`Scroller::laid`]); what the part
    /// asks to keep in sight, once it asks anew (the arrows chose another
    /// row), scrolled to for the next frame: a wheel moving away from it
    /// afterwards is left alone.
    fn laid(&mut self, scene: &Scene, part: ScrollPart) {
        let scrolled = scene.scroll(part);
        self.at = scrolled.map_or(0.0, |s| s.offset);
        self.scroller.laid(self.at);
        let keep = scrolled.and_then(|s| s.keep);
        if keep == self.kept {
            return;
        }
        self.kept = keep;
        let (Some(s), Some(k)) = (scrolled, keep) else { return };
        let to = into_sight(self.at, s.view.h, s.max, k);
        if to != self.at {
            self.at = to;
            self.again = true;
        }
    }
}

/// The offset from `at` that brings `keep` (in the part's own lengths) into
/// a view `h` tall, at most `max`: as little a move as does it, its top
/// first when it is taller than the view.
fn into_sight(at: f32, h: f32, max: f32, keep: RectF) -> f32 {
    let (top, bottom) = (keep.y - KEEP_MARGIN, keep.y + keep.h + KEEP_MARGIN);
    let to = if top < at || bottom - top > h {
        top
    } else if bottom > at + h {
        bottom - h
    } else {
        at
    };
    to.clamp(0.0, max)
}

impl SettingsWindow {
    pub fn new(link: Box<dyn Link>, section: SectionId) -> Self {
        Self::with(link, Nav::new(section))
    }

    /// The Помощник's own window of settings, at `section`.
    pub fn assistant(link: Box<dyn Link>, section: SectionId) -> Self {
        Self::with(link, Nav::of_assistant(section))
    }

    /// The account card names `user` (the login the app runs as).
    pub fn for_user(mut self, user: String) -> Self {
        self.nav.user = user;
        self
    }

    fn with(link: Box<dyn Link>, nav: Nav) -> Self {
        let mut w = SettingsWindow { dispatcher: None, phone: None, link, nav, model: None, note: None, scene: empty(), pointer: (0.0, 0.0), hover: None, slide: None, solid: solid_in(&settings_file()), told_hits: Vec::new(), slides: nova_paint::Slides::default(), page: Scrolling::of(ScrollPart::Page), sidebar: Scrolling::of(ScrollPart::Sidebar), fingers: None, turn: Default::default(), fields: Default::default() };
        w.watch();
        w
    }

    /// Ask for the open section's model and to hear of its changes.
    fn watch(&mut self) {
        let req = Request::SettingsModel { section: self.nav.section().key().into(), watch: true };
        if !self.link.send(&req) {
            self.note = Some(GONE.into());
        }
        self.dispatcher_shown();
        self.phone_shown();
    }

    fn act(&mut self, action: SettingsAction) {
        if let SettingsAction::Dispatcher(action) = action { self.dispatcher_action(action); return; }
        if let SettingsAction::Phone(action) = action { self.phone_action(action); return; }
        if !self.link.send(&Request::SettingsAction { action }) {
            self.note = Some(GONE.into());
        }
    }

    /// Another section of the sidebar: its model replaces this one's when it
    /// comes. One of the other window's (a link to the Помощник's) opens
    /// there: the compositor starts it, as it does for a key.
    pub fn open(&mut self, section: SectionId) {
        if !self.nav.has(section) {
            self.act(SettingsAction::OpenAt(section.index()));
        } else if self.nav.go(section) {
            self.shown();
        }
    }

    /// The section the navigation stands on came up, its page from the top.
    fn shown(&mut self) {
        self.hover = None;
        self.page.at = 0.0;
        self.watch();
    }

    /// The part under `pos` that a scroll there moves: the sidebar's rows
    /// or the page.
    fn part_at(&self, pos: (f32, f32)) -> ScrollPart {
        let side = self.scene.scroll(ScrollPart::Sidebar).map(|s| s.view);
        match side {
            Some(v) if pos.0 < v.x + v.w => ScrollPart::Sidebar,
            _ => ScrollPart::Page,
        }
    }

    /// What a press on `hit` does. Any press puts out what a search lit
    /// and takes the keyboard from the search field, unless it is there.
    fn press(&mut self, cx: &mut Cx, action: Action, at: (f32, f32)) {
        if !matches!(action, Action::SettingsNav(NavAction::Search(_) | NavAction::Result(_))) {
            self.nav.highlight = None;
            self.nav.searching = false;
        }
        match action {
            Action::SettingsNav(NavAction::Back) => {
                if self.nav.back() {
                    self.shown();
                }
            }
            Action::SettingsNav(NavAction::Forward) => {
                if self.nav.forward() {
                    self.shown();
                }
            }
            Action::SettingsNav(NavAction::Search(at)) => self.nav.focus_search(at),
            Action::SettingsNav(NavAction::Result(i)) => {
                let before = self.nav.section();
                if let Some((section, go)) = self.nav.pick(i) {
                    if section != before {
                        self.shown();
                    }
                    // Its tab or its page inside the section, once it is asked for.
                    if let Some(go) = go {
                        self.act(go.clone());
                    }
                }
            }
            Action::Settings(SettingsAction::Section(i)) => self.open(SectionId::at(i)),
            Action::Settings(SettingsAction::Close) => cx.close(),
            // «Готово» of the first login's welcome: the compositor hears it, the window goes.
            Action::Settings(SettingsAction::Accounts(a)) if a.closes() => {
                self.act(SettingsAction::Accounts(a));
                cx.close();
            }
            Action::Settings(a) => self.act(a),
            Action::Toggle(key) => self.act(SettingsAction::Toggle(key)),
            Action::Slide(key, track) => {
                self.slide = Some((key, track));
                self.act(SettingsAction::Set(key, nova_paint::slider::value_at(at.0, track)));
            }
            Action::System(change) => self.act(SettingsAction::System(change)),
            Action::JoinNetwork(ssid) => self.act(SettingsAction::JoinNetwork(ssid)),
            Action::JoinHidden => self.act(SettingsAction::JoinHidden),
            _ => {}
        }
        cx.redraw();
    }

    /// The place under the pointer that lights up there.
    fn hovered(&self) -> Option<Hit> {
        self.scene.top_hit(self.pointer.0, self.pointer.1).filter(|h| nova_shell_ui::highlights(&h.action)).cloned()
    }
}

/// The app id of each of the two windows: what the compositor knows a
/// window by, and so where it puts the places to press it is told of.
pub const APP_ID: &str = "nova-settings";
pub const ASSISTANT_APP_ID: &str = "nova-assistant-settings";

impl SettingsWindow {
    /// The app id of this window ([`APP_ID`], or [`ASSISTANT_APP_ID`] for
    /// the Помощник's own).
    pub fn app_id(&self) -> &'static str {
        if self.nav.assistant { ASSISTANT_APP_ID } else { APP_ID }
    }

    /// The compositor hears where the controls are when that changed: its
    /// `shell_hits` lists them for agents and scripts, as it did the panel's.
    /// Under this window's own app id: the Помощник's window told them as
    /// Settings' was invisible to agents and laid over Settings (#1643).
    fn tell_hits(&mut self) {
        let hits = nova_shell_ui::access::app_hits(&self.scene);
        if hits != self.told_hits {
            self.link.send(&Request::AppHits { app_id: self.app_id().into(), hits: hits.clone() });
            self.told_hits = hits;
        }
    }
}

/// The compositor's settings file as it is now; empty when unreadable.
fn settings_file() -> String {
    std::fs::read_to_string(nova_app::look::settings_path()).unwrap_or_default()
}

/// «Уменьшить прозрачность» in the settings file `text`.
fn solid_in(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).ok().and_then(|v| v.get("solid")?.as_bool()).unwrap_or(false)
}

/// What the window says when the compositor is not there to ask.
const GONE: &str = "Нет связи с Navision: настройки покажутся, когда она ответит";

fn empty() -> Scene {
    Scene::default()
}

impl App for SettingsWindow {
    // Unsaved Dispatcher rules go to disk on the form's worker; the process stays until it wrote them.
    fn closing(&mut self, _: &mut Cx) { self.dispatcher_closing(); }
    fn busy(&self) -> bool { self.dispatcher_busy() }
    fn fonts(&self) -> nova_app::Fonts<'_> {
        crate::fonts::of(self.model.as_ref())
    }

    fn title(&self) -> String {
        if self.nav.assistant { "Настройки Помощника" } else { "Настройки" }.into()
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        self.phone_frame();
        let Some(model) = &self.model else {
            let text = self.note.as_deref().unwrap_or("Настройки открываются…");
            let style = TextStyle { size: 14.0, weight: 400, color: look.theme.palette(look.mode).text, mono: false, read: 0, tracking: 0.0, italic: false };
            let w = m.text_width(text, &style);
            out.push(Prim::Text { pos: (((look.size.0 - w) / 2.0).max(16.0), look.size.1 / 2.0), text: text.into(), style });
            self.scene = empty();
            return;
        };
        // A viewer that slides the plates itself (it took `Hint::Segment`)
        // gets them at rest over their choice: none is moved here.
        let viewer = nova_paint::hint::accepted(HintKind::Segment);
        if viewer {
            self.slides.keep(|_| false);
        }
        self.slides.tick(look.now);
        let at = self.slides.view();
        let scrolls = Scrolls { page: self.page.ask(look), sidebar: self.sidebar.ask(look) };
        let scene = {
            let view = SettingsView::from(model);
            let zone = RectF::new(0.0, 0.0, look.size.0, look.size.1);
            let mut input = ShellInput::bare(look.size, zone, look.theme, look.mode, self.solid);
            input.settings = Some(&view);
            let nav = self.nav.view();
            input.settings_nav = Some(&nav);
            input.hover = self.hover.as_ref();
            input.pointer = self.pointer;
            input.slides = &at;
            input.field_tops = &self.fields.tops;
            let controls = look.strip.map_or(0.0, |s| s.controls);
            let scene = nova_shell_ui::build_settings(&input, look.size, look.size.0 - controls - HEAD_GAP, scrolls, m);
            self.fields.menu_scene = match self.fields.menu {
                Some((x, y, _)) => nova_shell_ui::settings::build_field_menu(&input, (x, y), m),
                None => Scene::default(),
            };
            scene
        };
        self.fields.laid(&scene);
        self.page.laid(&scene, ScrollPart::Page);
        self.sidebar.laid(&scene, ScrollPart::Sidebar);
        // Plates whose choice moved set off; those not drawn any more are forgotten.
        self.slides.keep(|k| scene.slides.iter().any(|(id, _)| id == k));
        for (id, chosen) in scene.slides.iter().filter(|_| !viewer) {
            self.slides.aim(id.clone(), *chosen, look.now, look.motion);
        }
        self.scene = scene;
        match (self.scene.parts.page.clone(), self.scene.scroll(ScrollPart::Page)) {
            (Some(page), Some(s)) => {
                // Right of the sidebar, the title band with the page.
                let area = RectF::new(s.view.x, 0.0, s.view.w, look.size.1);
                // The viewer turns the page itself when it takes the hint.
                self.turn.hinted = nova_paint::hint::accepted(HintKind::Turn);
                self.turn.assistant = self.nav.assistant;
                out.extend(self.turn.frame(model.section(), &self.scene.prims, page, area, look.now, look.motion));
            }
            _ => out.extend(self.scene.prims.iter().cloned()),
        }
        out.extend(self.fields.menu_scene.prims.iter().cloned());
        self.tell_hits();
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Motion { pos, .. } => {
                self.pointer = pos;
                if self.field_drag(cx, pos) {
                    return;
                }
                if let Some((key, track)) = self.slide {
                    self.act(SettingsAction::Set(key, nova_paint::slider::value_at(pos.0, track)));
                }
                let hover = self.hovered();
                if hover != self.hover {
                    self.hover = hover;
                    cx.redraw();
                }
            }
            Event::Press { pos, button: button @ (Button::Left | Button::Right), clicks, mods } => {
                self.pointer = pos;
                if self.field_menu_press(cx, pos) {
                    return;
                }
                if let Some(action) = self.scene.hit_test(pos.0, pos.1).cloned() {
                    if !self.field_press(cx, &action, pos, button, (clicks, mods)) && button == Button::Left {
                        self.press(cx, action, pos);
                    }
                }
            }
            Event::Release { button: Button::Left, .. } => {
                self.field_release();
                if let Some((key, _)) = self.slide.take() {
                    self.act(SettingsAction::Let(key));
                }
            }
            Event::Leave => {
                if self.hover.take().is_some() {
                    cx.redraw();
                }
            }
            Event::Scroll { pos, dy, source, time, stop, .. } => {
                if !stop && self.field_wheel(cx, pos, dy) {
                    return;
                }
                let here = self.part_at(pos);
                let part = match source {
                    ScrollSource::Finger => *self.fingers.get_or_insert(here),
                    _ => here,
                };
                if stop {
                    self.fingers = None;
                }
                let s = if part == ScrollPart::Sidebar { &mut self.sidebar } else { &mut self.page };
                s.scroller.scroll(dy, source, time, stop);
                if s.scroller.moving() || s.scroller.stretched() {
                    cx.redraw();
                }
            }
            Event::Key(k) if self.fields.menu.is_some() && k.key == nova_app::Key::Escape => {
                self.fields.menu = None;
                cx.redraw();
            }
            Event::Key(k) if self.nav.searching => {
                self.fields.follow();
                if let keys::Key::Close = keys::press(&k) {
                    return cx.close();
                }
                let Some((key, mods)) = nova_app::edit_key(&k) else { return };
                match self.nav.key(key, mods, k.text.as_deref()) {
                    Typed::Copy(text) => cx.copy(text),
                    Typed::Paste => cx.paste(),
                    Typed::Nothing => {}
                }
                cx.redraw();
            }
            Event::Key(k) if self.nav.section() == SectionId::Dispatcher => self.dispatcher_key(cx, k),
            Event::Text(text) | Event::Paste(text) if self.nav.section() == SectionId::Dispatcher && !self.nav.searching => self.dispatcher_text(cx, text),
            Event::Key(k) => match keys::press(&k) {
                keys::Key::Close => cx.close(),
                keys::Key::Field(press) => self.act(SettingsAction::Key(press)),
                keys::Key::None => {}
            },
            Event::Text(text) | Event::Paste(text) if self.nav.searching => {
                self.nav.paste(&text);
                cx.redraw();
            }
            Event::Text(text) => {
                for c in text.chars() {
                    self.act(SettingsAction::Key(keys::char_press(c)));
                }
            }
            _ => {}
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        self.dispatcher_pump();
        self.phone_pump();
        for heard in self.link.heard() {
            match heard {
                Heard::Model(model) if model.section() == self.nav.section() && (self.nav.section() != SectionId::Dispatcher || self.dispatcher.is_none())
                    && !self.phone_owned() => {
                    self.model = Some(*model);
                    self.note = None;
                }
                Heard::Model(_) => {}
                Heard::Refused(why) => tracing::warn!(%why, "settings: the compositor refused"),
                Heard::Gone => {
                    self.model = None;
                    self.note = Some(GONE.into());
                }
            }
        }
        self.hover = self.hovered();
        cx.redraw();
    }

    /// The end of a turn the Mac runs: a frame then takes it off the daemon.
    /// A turn's end, or the QR's next second while Телефон shows it.
    fn redraw_at(&self) -> Option<std::time::Instant> {
        [self.turn.redraw_at(), self.phone_wake_at()].into_iter().flatten().min()
    }

    /// Frames come while a segment's plate slides, a page turns or a part
    /// scrolls on, and none at rest.
    fn animating(&self) -> bool {
        self.slides.moving().next().is_some() || self.turn.moving() || self.page.scroller.moving() || self.sidebar.scroller.moving() || self.page.again
    }

    fn settings_changed(&mut self, cx: &mut Cx) {
        let solid = solid_in(&settings_file());
        if solid != self.solid {
            self.solid = solid;
            cx.redraw();
        }
    }

    fn moves_window(&self, pos: (f32, f32)) -> bool {
        pos.1 < TITLE_STRIP as f32 && self.scene.hit_test(pos.0, pos.1).is_none()
    }

    fn remote(&mut self, cx: &mut Cx, args: Vec<String>) {
        if let Some(section) = args.iter().find_map(|a| SectionId::by_key(a)).map(nova_shell_ui::settings::shown_for).filter(|s| self.nav.has(*s)) {
            self.open(section);
            cx.redraw();
        }
    }

    fn access(&self, _drawn: &[Prim]) -> Vec<access::Node> {
        // The search field takes a press at each caret place: one field to a
        // screen reader, over all of them, that tells what is typed (#712).
        let is_search = |a: &Action| matches!(a, Action::SettingsNav(NavAction::Search(_)));
        let field = self.scene.hits.iter().filter(|h| is_search(&h.action)).map(|h| h.rect).reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            RectF::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
        });
        let mut told_field = false;
        self.scene
            .hits
            .iter()
            .filter_map(|h| {
                let (role, label) = nova_shell_ui::access::describe(&self.scene, h.rect, &h.action)?;
                if is_search(&h.action) {
                    if std::mem::replace(&mut told_field, true) {
                        return None;
                    }
                    let mut node = access::Node::new("SettingsNav(Search)", role, label, field.unwrap_or(h.rect));
                    node.value = Some(self.nav.view().search.text.to_owned());
                    node.focused = self.nav.searching;
                    return Some(node);
                }
                let mut node = access::Node::new(format!("{:?}", h.action), role, label, h.rect);
                node.selected = matches!(h.action, Action::Settings(SettingsAction::Section(i)) if i == nova_shell_ui::settings::sidebar_row(self.nav.section()).index());
                node.checked = nova_shell_ui::access::checked(&self.scene, h.rect);
                Some(node)
            })
            .collect()
    }

    /// The window shows the compositor's own state: it goes with the
    /// desktop it was opened on, and the new one opens it again.
    fn reconnects(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_ipc::SettingKey;
    use std::{cell::RefCell, rc::Rc};

    /// What the window sent, and what it is told next.
    #[derive(Default)]
    struct Fake {
        sent: Rc<RefCell<Vec<Request>>>,
        told: Rc<RefCell<Vec<Heard>>>,
    }

    impl Link for Fake {
        fn send(&mut self, req: &Request) -> bool {
            self.sent.borrow_mut().push(req.clone());
            true
        }
        fn heard(&mut self) -> Vec<Heard> {
            self.told.borrow_mut().drain(..).collect()
        }
    }

    type Shared<T> = Rc<RefCell<Vec<T>>>;

    #[test]
    fn dispatcher_controls_are_reported_over_the_assistant_settings_window() {
        let fake = Fake::default();
        let sent = fake.sent.clone();
        let mut window = SettingsWindow::assistant(Box::new(fake), SectionId::Dispatcher);
        window.model = Some(nova_settings::dispatcher::DispatcherModel::default().into());
        let mut frames = nova_app::prints::Frames::new((1180.0, 760.0), None);
        frames.settled(&mut window);
        let sent = sent.borrow();
        let (owner, hits) = sent.iter().find_map(|request| match request {
            Request::AppHits { app_id, hits } => Some((app_id, hits)), _ => None,
        }).expect("the rendered controls reach the compositor");
        assert_eq!(owner, "nova-assistant-settings");
        assert!(hits.iter().any(|hit| hit.action.contains("Dispatcher(ScopeMenu)")), "the scope selector is discoverable");
    }

    fn window(section: SectionId) -> (SettingsWindow, Shared<Request>, Shared<Heard>) {
        let fake = Fake::default();
        let (sent, told) = (fake.sent.clone(), fake.told.clone());
        (SettingsWindow::new(Box::new(fake), section), sent, told)
    }

    /// T47: the page's and the sidebar's scrollers are keyed as their
    /// parts' `Hint::Scroll` (`ScrollPart::key`): the viewer's offset for
    /// «page» lays the page out there, and the page moves nothing itself.
    #[test]
    fn scroll_keys_are_the_parts_hint_keys() {
        let (mut w, _, told) = window(SectionId::Appearance);
        told.borrow_mut().push(Heard::Model(Box::new(nova_settings::AppearanceModel::default().into())));
        w.wake(&mut Cx::default());
        assert_eq!(w.page.scroller.key(), Some(ScrollPart::Page.key()), "the page's scroller");
        assert_eq!(w.sidebar.scroller.key(), Some(ScrollPart::Sidebar.key()), "the sidebar's scroller");
        let mut f = nova_app::prints::Frames::new((900.0, 300.0), None);
        f.settled(&mut w);
        let drawn = f.viewed(&mut w, 16, &[("page", 0.0)]);
        let both: std::collections::HashSet<String> = ["page", "sidebar"].into_iter().map(String::from).collect();
        assert_eq!(drawn.worked, both, "both are laid out under their keys");
        assert!(drawn.taken.contains("page"), "the page took the viewer's offset");
    }

    /// T47, a guard of the check the four programs with a reach meet
    /// (`scroll_reach`): the page is laid out whole, so its prims moved by
    /// `d` are what it lays out at its offset plus `d`, to 1/256 px.
    #[test]
    fn scroll_reach_a_page_laid_out_whole_shifts_as_laid_out_anew() {
        use nova_app::prints::{assert_seen_alike, seen};
        use nova_paint::hint::Hint;
        let page = |hints: &[Hint]| {
            hints.iter().find_map(|h| match h {
                Hint::Scroll { key, range, view, laid, max, .. } if key == "page" => Some((*range, *view, *laid, *max)),
                _ => None,
            })
        };
        let (mut w, _, told) = window(SectionId::Appearance);
        let model = nova_settings::AppearanceModel { theme: 1, accent: 2, ..Default::default() };
        told.borrow_mut().push(Heard::Model(Box::new(model.into())));
        w.wake(&mut Cx::default());
        let mut f = nova_app::prints::Frames::new((900.0, 300.0), None);
        f.settled(&mut w);
        let first = f.viewed(&mut w, 16, &[]);
        let Some((_, _, _, max)) = page(&first.hints) else { panic!("the page's hint") };
        assert!(max > 200.0, "the page scrolls in a short window: max {max}");
        let at = max / 2.0;
        // Put by the app itself, so the check stands apart from the keys.
        let mut laid = |to: f32| {
            w.page.at = to;
            let drawn = f.viewed(&mut w, 0, &[]);
            let hint = page(&drawn.hints);
            assert_eq!(hint.map(|h| h.2), Some(to), "laid out where the viewer put it");
            (drawn.prims, hint.unwrap_or_default())
        };
        let (prims, (range, view, _, _)) = laid(at);
        for dy in [0.37 * at, 0.99 * at, -0.71 * at] {
            let (moved, (moved_range, _, _, _)) = laid(at + dy);
            let wanted = seen(&moved, moved_range, view, 0.0);
            assert!(!wanted.is_empty(), "the page shows at {}", at + dy);
            assert_seen_alike(&seen(&prims, range, view, -dy), &wanted, &format!("the page at {at} moved by {dy}"));
            assert_ne!(seen(&prims, range, view, -dy - 1.0), wanted, "a pixel off is told apart");
        }
    }

    #[test]
    fn reduced_transparency_is_read_from_the_settings_file() {
        assert!(solid_in(r#"{"theme":"light","solid":true}"#));
        assert!(!solid_in(r#"{"solid":false}"#) && !solid_in("") && !solid_in("{}"));
    }

    #[test]
    fn it_watches_its_section_and_takes_only_that_ones_model() {
        let (mut w, sent, told) = window(SectionId::Mouse);
        assert_eq!(sent.borrow()[0], Request::SettingsModel { section: "mouse".into(), watch: true });
        told.borrow_mut().push(Heard::Model(Box::new(nova_settings::DockModel::default().into())));
        w.wake(&mut Cx::default());
        assert!(w.model.is_none(), "another section's model is not this one's");
        told.borrow_mut().push(Heard::Model(Box::new(nova_settings::MouseModel { natural_scroll: true, ..Default::default() }.into())));
        let mut cx = Cx::default();
        w.wake(&mut cx);
        assert!(w.model.is_some() && cx.redraws());
        told.borrow_mut().push(Heard::Gone);
        w.wake(&mut Cx::default());
        assert_eq!((w.model.is_none(), w.note.as_deref()), (true, Some(GONE)));
    }

    #[test]
    fn presses_become_actions_and_the_sidebar_is_the_windows_own() {
        let (mut w, sent, _) = window(SectionId::Mouse);
        let mut cx = Cx::default();
        w.press(&mut cx, Action::Toggle(SettingKey::Autotile), (0.0, 0.0));
        w.press(&mut cx, nova_settings::DockAction::Bar(1).into_action(), (0.0, 0.0));
        w.press(&mut cx, Action::Settings(SettingsAction::Section(nova_settings::section::WIFI)), (0.0, 0.0));
        w.press(&mut cx, Action::Slide(SliderKey::Blur, RectF::new(100.0, 0.0, 200.0, 10.0)), (150.0, 5.0));
        let sent = sent.borrow();
        assert_eq!(sent[1], Request::SettingsAction { action: SettingsAction::Toggle(SettingKey::Autotile) });
        assert_eq!(sent[2], Request::SettingsAction { action: SettingsAction::Dock(nova_settings::DockAction::Bar(1)) });
        assert_eq!(sent[3], Request::SettingsModel { section: "wifi".into(), watch: true }, "the sidebar opens a section here");
        assert_eq!(sent[4], Request::SettingsAction { action: SettingsAction::Set(SliderKey::Blur, 0.25) });
        assert_eq!(w.nav.section(), SectionId::Wifi);
        assert_eq!(w.nav.view().open, Some(SectionId::Wifi), "its row is lit before Wi-Fi's model comes");
    }

    #[test]
    fn a_section_of_the_other_window_opens_there_and_this_one_stays() {
        let (mut w, sent, _) = window(SectionId::Mouse);
        let mut cx = Cx::default();
        w.press(&mut cx, Action::Settings(SettingsAction::Section(nova_settings::section::ROLES)), (0.0, 0.0));
        assert_eq!(sent.borrow()[1], Request::SettingsAction { action: SettingsAction::OpenAt(nova_settings::section::ROLES) }, "the compositor starts the Помощник's window");
        assert_eq!(w.nav.section(), SectionId::Mouse, "Settings stay where they were");
        w.remote(&mut cx, vec!["assistant".into()]);
        assert_eq!(w.nav.section(), SectionId::Mouse, "the old key is not Settings' any more");
        let fake = Fake::default();
        let mut a = SettingsWindow::assistant(Box::new(fake), SectionId::Agents);
        a.remote(&mut cx, vec!["assistant".into()]);
        assert_eq!(a.nav.section(), SectionId::Agents, "in the Помощник's window it is its first section");
        a.remote(&mut cx, vec!["speech".into()]);
        assert_eq!(a.nav.section(), SectionId::Speech, "Голос is in both");
    }

    #[test]
    fn each_window_tells_its_places_under_its_own_app_id() {
        let told = |w: &mut SettingsWindow, sent: &Rc<RefCell<Vec<Request>>>| {
            w.scene = Scene { hits: vec![Hit { rect: RectF::new(10.0, 10.0, 80.0, 28.0), action: Action::Toggle(SettingKey::Autotile) }], ..Scene::default() };
            w.tell_hits();
            sent.borrow().iter().rev().find_map(|r| match r {
                Request::AppHits { app_id, .. } => Some(app_id.clone()),
                _ => None,
            })
        };
        let (mut w, sent, _) = window(SectionId::Mouse);
        assert_eq!(told(&mut w, &sent).as_deref(), Some(APP_ID));
        let fake = Fake::default();
        let sent = fake.sent.clone();
        let mut a = SettingsWindow::assistant(Box::new(fake), SectionId::Agents);
        assert_eq!(told(&mut a, &sent).as_deref(), Some(ASSISTANT_APP_ID), "not Settings' app id (#1643)");
    }

    #[test]
    fn a_found_row_on_a_page_inside_its_section_opens_that_page() {
        let (mut w, sent, _) = window(SectionId::Mouse);
        let mut cx = Cx::default();
        w.nav.focus_search(0);
        w.nav.paste("новое слово");
        let i = w.nav.view().results.iter().position(|h| h.go.is_some()).expect("the dictionary's row is found");
        w.press(&mut cx, Action::SettingsNav(NavAction::Result(i)), (0.0, 0.0));
        let sent = sent.borrow();
        assert_eq!(sent[1], Request::SettingsModel { section: "voice".into(), watch: true });
        assert_eq!(sent[2], Request::SettingsAction { action: nova_settings::DictAction::Open.into() }, "and its page inside the section opens");
    }

    #[test]
    fn the_search_field_tells_what_is_typed_in_it() {
        let (mut w, _, _) = window(SectionId::Mouse);
        // A press at each caret place: after «wi», between the letters, before them.
        let at = |x, w, i| Hit { rect: RectF::new(x, 60.0, w, 28.0), action: Action::SettingsNav(NavAction::Search(i)) };
        w.scene = Scene { hits: vec![at(40.0, 196.0, 2), at(28.0, 12.0, 1), at(16.0, 12.0, 0)], ..Scene::default() };
        w.nav.focus_search(0);
        w.nav.paste("wi");
        let nodes = w.access(&[]);
        let fields: Vec<_> = nodes.iter().filter(|n| n.role == nova_paint::access::Role::TextField).collect();
        assert_eq!(fields.len(), 1, "one field, not one per caret place");
        let f = fields[0];
        assert_eq!((f.label.as_str(), f.value.as_deref(), f.focused), ("Поиск", Some("wi"), true));
        assert_eq!(f.rect, RectF::new(16.0, 60.0, 220.0, 28.0), "over the whole field");
    }

    #[test]
    fn a_switch_tells_whether_it_is_on() {
        let (mut w, _, _) = window(SectionId::Appearance);
        let (on, off) = (RectF::new(500.0, 100.0, 52.0, 34.0), RectF::new(500.0, 200.0, 52.0, 34.0));
        let hits = vec![Hit { rect: on, action: Action::Toggle(SettingKey::AppLook) }, Hit { rect: off, action: Action::Toggle(SettingKey::Solid) }];
        w.scene = Scene { hits, checks: vec![(on, true), (off, false)], ..Scene::default() };
        let nodes = w.access(&[]);
        let checked: Vec<Option<bool>> = nodes.iter().map(|n| n.checked).collect();
        assert_eq!(checked, [Some(true), Some(false)], "#716");
    }

    #[test]
    fn done_in_the_welcome_is_told_and_closes_the_window() {
        use nova_settings::AccountsAction;
        let (mut w, sent, _) = window(SectionId::Accounts);
        let mut cx = Cx::default();
        w.press(&mut cx, Action::Settings(AccountsAction::SignIn.into()), (0.0, 0.0));
        assert!(!cx.requests().iter().any(|r| matches!(r, nova_app::Request::Close)), "a sign-in keeps it open");
        w.press(&mut cx, Action::Settings(AccountsAction::Done.into()), (0.0, 0.0));
        assert_eq!(sent.borrow().last(), Some(&Request::SettingsAction { action: AccountsAction::Done.into() }));
        assert!(cx.requests().iter().any(|r| matches!(r, nova_app::Request::Close)));
    }

    #[test]
    fn a_wheel_scrolls_the_part_under_the_pointer_and_a_new_section_starts_at_the_top() {
        let (mut w, _, _) = window(SectionId::Mouse);
        let side = nova_shell_ui::Scrolled { part: ScrollPart::Sidebar, view: RectF::new(8.0, 90.0, 240.0, 300.0), offset: 0.0, max: 100.0, keep: None };
        w.scene = Scene { scrolled: vec![side], ..Scene::default() };
        let wheel = |x| Event::Scroll { pos: (x, 200.0), dx: 0.0, dy: 40.0, mods: Default::default(), source: ScrollSource::Wheel, time: 1, stop: false };
        let mut cx = Cx::default();
        w.event(&mut cx, wheel(100.0));
        assert!(w.sidebar.scroller.moving() && !w.page.scroller.moving(), "over the sidebar: its rows");
        w.event(&mut cx, wheel(600.0));
        assert!(w.page.scroller.moving(), "over the page: the page");
        assert!(cx.redraws() && w.animating(), "frames come while it moves");
        w.page.at = 120.0;
        w.open(SectionId::Wifi);
        assert_eq!(w.page.at, 0.0, "another section from its top");
    }

    /// T40b: the window asks for the frame at the end of a turn the Mac
    /// runs ([`crate::turn::Turn::redraw_at`]): that frame, without the
    /// hint, takes the turn off the daemon.
    #[test]
    fn a_turn_the_mac_runs_wakes_the_window_at_its_end() {
        let (mut w, _, _) = window(SectionId::Mouse);
        assert_eq!(w.redraw_at(), None, "at rest: no time to wake at");
        let area = RectF::new(200.0, 0.0, 600.0, 500.0);
        let page = vec![Prim::Opacity(1.0)];
        let t0 = std::time::Instant::now();
        w.turn.hinted = true;
        w.turn.frame(SectionId::Mouse, &page, 0..1, area, t0, true);
        w.turn.frame(SectionId::Wifi, &page, 0..1, area, t0, true);
        assert!(w.turn.redraw_at().is_some(), "the turn runs on the Mac");
        assert_eq!(w.redraw_at(), w.turn.redraw_at(), "the window wakes at the turn's end");
        assert!(!w.animating(), "and asks for no frames before it");
    }

    trait IntoAction {
        fn into_action(self) -> Action;
    }

    impl<T: Into<Action>> IntoAction for T {
        fn into_action(self) -> Action {
            self.into()
        }
    }

    #[test]
    fn the_row_the_arrows_chose_comes_into_sight_by_as_little_as_does_it() {
        let row = |y: f32| RectF::new(0.0, y, 500.0, 52.0);
        assert_eq!(into_sight(0.0, 400.0, 2000.0, row(100.0)), 0.0, "in sight: left alone");
        assert_eq!(into_sight(0.0, 400.0, 2000.0, row(900.0)), 900.0 + 52.0 + KEEP_MARGIN - 400.0, "below: up to the bottom");
        assert_eq!(into_sight(1000.0, 400.0, 2000.0, row(500.0)), 500.0 - KEEP_MARGIN, "above: down to the top");
        assert_eq!(into_sight(0.0, 400.0, 2000.0, RectF::new(0.0, 900.0, 500.0, 600.0)), 900.0 - KEEP_MARGIN, "taller: its top");
        assert_eq!(into_sight(0.0, 400.0, 300.0, row(900.0)), 300.0, "no further than the page goes");
    }
}

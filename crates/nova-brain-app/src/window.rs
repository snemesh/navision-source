// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник window (System Brain): clicks, scrolling, keys, pastes,
//! dictation and copying over the body `ui` lays out from a `BrainApp`.
//! The agents themselves run in nova-agentd; the model's worker wakes the
//! event loop whenever the service answers or a journal entry streams in.
//!
//! Two parts hold text: the transcript (read-only, `select`) and the draft
//! (a text field, `draft`). The one last clicked takes ⌘A and ⌘C; every
//! other key edits the draft, which then takes the keyboard back. While the
//! «Профили» page is open, keys, pastes and dictation go to its form.
//!
//! ⌘V in the chat takes the best of the clipboard: a picture or files
//! become the draft's attachments, text goes into it. Pictures and files
//! dragged over the window can be dropped on it the same way.
//!
//! Buttons of Liquid Glass light up while held and act when let go over
//! them ([`nova_app::press`]); everything else acts on press.
//!
//! A thumbnail opens its picture (`links`); the chips' menus pick the
//! model, effort, mode and folder, Esc closes them. Links in answers open on
//! release and previews of blocks open in the browser (`links`).
//!
//! What a press does in the chat is `act`, the wheel `scroll`; the
//! «Профили» page (`profiles`), the chips' menus (`menu`), the keyboard
//! (`keys`) and the settings new chats start from (`settings`) have modules
//! of their own.

use crate::draft::DraftView;
use crate::select::{LineKey, Selection};
use crate::thumbs::Thumbs;
use crate::ui::{self, BrainAction, BrainHit, Body, FieldSpots, Marks, Rich, TranscriptRows};
use nova_app::{press::Buttons, App, Button, Cx, DragOver, Event, Look, Measure, PasteKind, Pasted, Prim, RectF, Scroller, Waker};
use nova_brain::{layout::PaneId, settings::new_chat, BrainApp};
use std::path::PathBuf;
use std::time::Instant;

mod strip;
pub(crate) mod access;
mod act;
mod aside;
mod author;
mod chat_menu;
mod clip;
mod shelf;
mod tidy;
mod archive_work;
mod autopilot;
mod erase;
mod forget;
mod edit_menu;
mod file_menu;
mod notes;
mod choose;
mod complete;
mod keyed;
mod keys;
mod kit;
mod launch;
mod links;
mod menu;
mod menu_aim;
mod pop_hover;
mod profiles;
mod reclaim_page;
mod board_page;
mod project;
mod project_access;
mod react;
mod scroll;
mod search;
mod settings;
mod text_appearance;
mod snooze;
mod side_drag;
mod side_resize;
mod side_hover;
mod summary;
mod talk;
mod tasks_page;
mod terminal;
mod tip;
#[cfg(test)]
mod stand_in;

pub use launch::{Launch, USAGE};
use launch::default_cwd;

/// The part of the window whose text ⌘A selects and ⌘C copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Focus {
    #[default]
    Draft,
    Transcript,
    /// «Терминал»: every key goes to its programs.
    Terminal,
    /// The sidebar's search, while it is open (`search`).
    Search,
}

pub struct BrainWindow {
    pub app: BrainApp,
    /// Hits of the last drawn body, topmost first.
    hits: Vec<BrainHit>,
    /// Lines of words of the last drawn body that a screen reader is told.
    said: Vec<ui::said::Said>,
    /// The composer as last drawn.
    field: Option<RectF>,
    /// What new chats start with.
    settings: settings::Settings,
    /// Text selected in the transcript.
    selection: Selection,
    /// The transcript's rows, kept from frame to frame.
    rows: TranscriptRows,
    /// The draft's lines as drawn, for the pointer and the arrows.
    draft: DraftView,
    focus: Focus,
    /// The control Tab gave the keys to (a chip, a sidebar row: `keyed`);
    /// `None`: they are `focus`'s.
    stop: Option<BrainAction>,
    /// The code block just copied, and until when its button says so.
    copied: Option<(LineKey, Instant)>,
    /// The text place whose paste the clipboard is being read for (`clip`).
    paste_to: Option<clip::Place>,
    /// What the right click's «Копировать» copies when no text place was
    /// under it, and the words of the last frame it looks in (`edit_menu`).
    edit_words: Option<String>,
    drawn_words: Vec<Prim>,
    /// The «Профили» form's fields as drawn.
    form: FieldSpots,
    /// Files are dragged over the window.
    drop: bool,
    /// The glass buttons held down or springing back.
    buttons: Buttons<BrainAction>,
    /// The transcript's and the sidebar's scrolling: the wheel gliding, a
    /// flick coasting on.
    talk_scroll: Scroller,
    /// The transcript's bottom (its most offset) as last laid out.
    talk_bottom: f32,
    side_scroll: Scroller,
    /// The panes' scrolls, each pane's own (`Pane::offset`).
    pane_scroll: Vec<(PaneId, Scroller)>,
    /// «Разговор»'s microphone level as drawn.
    pulse: talk::Pulse,
    /// Thumbnails of attached pictures.
    thumbs: Thumbs,
    /// Answers' layouts, highlighted code and SVG pictures.
    rich: Rich,
    /// Where the pointer is, and the link under it (underlined).
    pointer: Option<(f32, f32)>,
    hovered: Option<BrainAction>,
    side_hover: side_hover::SideHover,
    /// The glass button under the pointer, as last drawn lit: the window
    /// draws anew when the pointer passes to another, or off them.
    glass_over: Option<RectF>,
    /// A group's head pressed: a click folds it, a drag moves it.
    head_press: side_drag::HeadPress,
    side_resize: side_resize::Resize,
    /// The open flyout's triangle of intent ([`BrainWindow::menu_hover`]).
    menu_aim: menu_aim::Aim<BrainAction>,
    /// The pointer over an open menu of the sidebar ([`BrainWindow::pop_hover`]).
    pop: pop_hover::PopHover,
    /// When the tooltip of what the pointer rests on shows.
    tip: tip::Tip,
    /// The link a press went down on: it opens on release.
    link_press: Option<nova_brain::markdown::Link>,
    /// Links clicked, on their way to open.
    opening: links::Opening,
    /// The theme is dark (as last drawn): previews follow it.
    dark: bool,
    /// The file chooser while it is open: true when it picks a folder.
    choosing: nova_pick::Choosing<choose::Want>,
    chooser: std::sync::Arc<dyn nova_pick::Chooser>,
    /// «Терминал»'s selecting, mouse and blinking (`terminal`).
    term: terminal::Input,
    wake: Waker,
}

/// The topmost of `hits` (topmost first) at `pos`.
fn under(hits: &[BrainHit], pos: (f32, f32)) -> Option<&BrainHit> {
    all_under(hits, pos).next()
}

/// All of `hits` at `pos`, topmost first.
fn all_under(hits: &[BrainHit], pos: (f32, f32)) -> impl Iterator<Item = &BrainHit> {
    let (x, y) = pos;
    hits.iter().filter(move |h| x >= h.rect.x && y >= h.rect.y && x < h.rect.x + h.rect.w && y < h.rect.y + h.rect.h)
}

impl BrainWindow {
    /// The window over the service at `socket`, as `launch` asks.
    pub fn new(socket: PathBuf, settings: PathBuf, waker: Waker, launch: &Launch) -> Self {
        let settings = settings::Settings::new(settings, waker.clone());
        let chat = new_chat(settings.text(), launch.cwd.clone().unwrap_or_else(default_cwd));
        let opening = links::Opening::new(waker.clone());
        let thumbs = Thumbs::new(waker.clone());
        let rich = Rich::new(waker.clone());
        let wake = waker.clone();
        let mut app = BrainApp::new(socket, chat, waker);
        app.composer.follow.read_settings(settings.text());
        app.menu.read_prefs(settings.text());
        let mut w = Self {
            app,
            hits: Vec::new(),
            said: Vec::new(),
            field: None,
            settings,
            selection: Selection::default(),
            rows: TranscriptRows::default(),
            draft: DraftView::default(),
            focus: Focus::Draft,
            stop: None,
            copied: None,
            paste_to: None,
            edit_words: None,
            drawn_words: Vec::new(),
            form: FieldSpots::default(),
            drop: false,
            buttons: Buttons::default(),
            talk_scroll: Scroller::default().keyed("transcript"),
            talk_bottom: 0.0,
            side_scroll: Scroller::default().keyed("sidebar"),
            pane_scroll: Vec::new(),
            pulse: talk::Pulse::default(),
            thumbs,
            rich,
            pointer: None,
            hovered: None,
            side_hover: Default::default(),
            glass_over: None,
            head_press: Default::default(),
            side_resize: Default::default(),
            menu_aim: Default::default(),
            pop: Default::default(),
            tip: Default::default(),
            link_press: None,
            opening,
            dark: false,
            choosing: Default::default(),
            chooser: std::sync::Arc::new(nova_pick::Files::beside_me()),
            term: Default::default(),
            wake,
        };
        w.apply(launch);
        w
    }

    /// Do what a launch asks: a new chat in a folder with a question typed
    /// in, or a session to show; with nothing, the window as it was.
    fn apply(&mut self, launch: &Launch) {
        // Any other page asked for takes the place of this one.
        if launch.starts_chat() || launch.session.is_some() || launch.servers() || launch.connect || launch.kit.is_some() || launch.board.is_some() {
            self.app.close_reclaim();
        }
        if launch.starts_chat() || launch.session.is_some() || launch.servers() || launch.connect || launch.kit.is_some() || launch.reclaim {
            self.app.close_board();
        }
        if launch.starts_chat() {
            let cwd = launch.cwd.clone().unwrap_or_else(default_cwd);
            self.app.new_chat = new_chat(self.settings.text(), cwd.clone());
            self.app.start_new(Some(cwd));
            if let Some(text) = &launch.ask {
                self.app.composer.draft = nova_brain::Draft::new(text);
            }
        } else if let Some(id) = launch.session {
            self.app.select(id);
            // «Передать Помощнику» from «Разметка»: after what the user was typing there.
            if let Some(text) = &launch.ask {
                let draft = &self.app.composer.draft;
                let typed = if draft.text().trim().is_empty() { text.clone() } else { format!("{}\n\n{text}", draft.text().trim_end()) };
                self.app.composer.draft = nova_brain::Draft::new(&typed);
            }
        } else if launch.reclaim {
            self.app.open_reclaim();
        } else if let Some(project) = &launch.board {
            self.app.open_board(project);
        } else if let Some(tab) = launch.kit {
            self.app.open_kit_at(tab);
        } else if launch.connect {
            // Telegram's steps: the app key if this computer has none, then the QR code.
            self.app.open_kit_at(nova_brain::kit::Tab::Plugins);
            self.app.connect_start();
        } else if launch.servers() {
            self.app.projects.close();
            self.app.open_profiles();
            if launch.add_server || launch.server.is_some() {
                self.app.profiles.want_form(launch.server.clone());
            }
        }
        self.app.refresh();
    }

    fn hit(&self, pos: (f32, f32)) -> Option<BrainAction> {
        under(&self.hits, pos).map(|h| h.action.clone())
    }

    /// The code block whose button still says it was copied.
    fn copied(&self) -> Option<LineKey> {
        self.copied.filter(|(_, until)| *until > Instant::now()).map(|(key, _)| key)
    }
}

impl BrainWindow {
    /// The pointer moved to `pos`: whether the window looks different
    /// (lit, hovered, dragged). What the workers answered meanwhile is
    /// not counted here: `event` takes it in after.
    fn pointer_moved(&mut self, pos: (f32, f32)) -> bool {
        if self.resize_sidebar_to(pos) {
            self.pointer = Some(pos);
            return true;
        }
        let edge_changed = self.sidebar_edge(self.pointer) != self.sidebar_edge(Some(pos));
        let pressed = self.buttons.follow(under(&self.hits, pos).map(|h| (&h.action, h.rect)), pos);
        let over = under(&self.hits, pos).map(|h| h.action.clone());
        let glass = under(&self.hits, pos).filter(|h| h.glass).map(|h| h.rect);
        let lit = std::mem::replace(&mut self.glass_over, glass) != glass;
        let now = Instant::now();
        let link = self.hover(Some(pos)) | self.side_hover.follow(&self.hits, Some(pos)) | self.tip.follow(over.as_ref(), now) | self.menu_hover(over.as_ref(), Some(pos), now);
        let link = link | self.pop_hover(Some(pos), now);
        let lit = edge_changed || lit;
        pressed || lit || link | self.head_drag(pos) | self.selection.drag_to(pos) || self.draft.drag_to(&mut self.app.composer.draft, pos) || self.project_drag(pos) || self.board_drag(pos) || self.terminal_drag(pos)
    }
}

impl App for BrainWindow {
    fn title(&self) -> String {
        nova_brain::title::shown(&self.app.title())
    }

    fn cursor(&self, pos: (f32, f32)) -> nova_app::CursorIcon {
        if self.resizing_sidebar() || self.sidebar_edge(Some(pos)) {
            nova_app::CursorIcon::ColResize
        } else {
            nova_app::CursorIcon::Default
        }
    }

    fn moves_window(&self, pos: (f32, f32)) -> bool {
        self.strip_moves(pos)
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        // A deadline of the talk is over (`redraw_at`, `talk/due.rs`): what is due is done.
        self.app.talk_tick();
        self.side_resize.available = look.size.0;
        let copied = self.copied();
        self.rows.react.now = look.now;
        let pulse = self.pulse.frame(self.level(), look.now);
        let drawn = &self.hits;
        self.buttons.frame(look.now, look.motion, |a| drawn.iter().any(|h| h.glass && h.action == *a));
        let pressed = self.buttons.view();
        self.thumbs.set_scale(look.scale);
        self.dark = look.mode == nova_app::Mode::Dark;
        self.term.window = look.focused;
        self.terminal_frame(look.now);
        self.menu_settle(look.now);
        self.pop_settle(look.now);
        self.rows.new_frame();
        self.text_appearance_frame(look);
        let marks = Marks {
            selection: &mut self.selection,
            draft: &mut self.draft,
            copied,
            form: &mut self.form,
            rows: &mut self.rows,
            drop: self.drop,
            pressed: &pressed,
            thumbs: Some(&mut self.thumbs),
            rich: Some(&mut self.rich),
            hover: self.pointer,
            pulse,
            tip: self.tip.shown(look.now),
            strip: look.strip,
            keyed: self.stop.as_ref(),
            read: ui::read::Read::of(self.settings.look()),
        };
        let app = &mut self.app;
        let was = app.scroll.transcript;
        app.scroll.transcript = self.talk_scroll.frame(look, was);
        if app.scroll.transcript != was {
            // Moved (by the window's viewer too): short of the last bottom
            // it leaves it, as the wheel does; at it (within a px) it stays
            // there as the answer grows the transcript under the viewer.
            app.scroll.stick = app.scroll.transcript >= self.talk_bottom - 1.0;
        }
        app.scroll.over = self.talk_scroll.over();
        app.scroll.sidebar = self.side_scroll.frame(look, app.scroll.sidebar);
        app.scroll.sidebar_over = self.side_scroll.over();
        for (id, s) in &mut self.pane_scroll {
            if let Some(at) = ui::pane_offset(app, *id) {
                *at = s.frame(look, *at);
            }
        }
        // The draft's caret shows only while it has the keys, not the terminal's.
        let draft_keys = look.focused && self.focus != Focus::Terminal && self.stop.is_none();
        let Body { prims, mut hits, field, scrolled, said } = ui::brain_body(app, marks, look.size, look.theme, look.mode, draft_keys, m);
        self.talk_scroll.laid(self.app.scroll.transcript);
        if let Some(((from, to), view, max)) = self.rows.take_scrolled() {
            let base = out.len() as u32;
            self.talk_scroll.hint(nova_paint::hint::Axis::Vertical, (base + from, base + to), view, max);
            self.talk_bottom = max;
        }
        self.side_scroll.laid(self.app.scroll.sidebar);
        // An open pane whose body scrolls has its scroller from its first
        // frame: the viewer scrolls only what it has a hint of.
        for s in &scrolled {
            if let ui::Part::Pane(id) = s.part {
                self.pane_scroller(id);
            }
        }
        for (id, s) in &mut self.pane_scroll {
            if let Some(at) = ui::pane_offset(&mut self.app, *id) {
                s.laid(*at);
            }
        }
        let base = out.len() as u32;
        for s in scrolled.iter().filter(|s| s.prims.0 < s.prims.1) {
            let scroller = match s.part {
                ui::Part::Sidebar => Some(&self.side_scroll),
                ui::Part::Pane(id) => self.pane_scroll.iter().find(|(p, _)| *p == id).map(|(_, s)| s),
            };
            if let Some(scroller) = scroller {
                scroller.hint(nova_paint::hint::Axis::Vertical, (base + s.prims.0, base + s.prims.1), s.view, s.max);
            }
        }
        hits.reverse();
        self.hits = hits;
        self.said = said;
        self.field = Some(field);
        self.keep_words(&prims);
        out.extend(prims);
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Press { pos, button: Button::Left, clicks, mods } => {
                self.tip.press(Instant::now());
                self.stop = None;
                self.press(cx, pos, clicks, mods.shift);
                cx.redraw();
            }
            // A drag over the transcript or the draft selects its text.
            Event::Motion { pos, .. } => {
                if self.pointer_moved(pos) {
                    cx.redraw();
                }
            }
            Event::Leave => {
                let now = Instant::now();
                let edge = self.sidebar_edge(self.pointer);
                let unlit = edge | self.glass_over.take().is_some();
                let left = unlit | self.hover(None) | self.side_hover.follow(&self.hits, None) | self.tip.follow(None, now) | self.menu_hover(None, None, now);
                if left | self.pop_hover(None, now) {
                    cx.redraw();
                }
            }
            Event::Release { pos, button: Button::Left, .. } => {
                self.release_sidebar(pos);
                // A selection made: the reaction bar over it is drawn now,
                // not with whatever wakes the window next.
                if self.selection.held() {
                    cx.redraw();
                }
                self.selection.release();
                self.draft.release();
                self.form.notes.release();
                self.terminal_release(pos);
                self.release_link(pos);
                if self.head_release(pos) {
                    cx.redraw();
                }
                let over = self.hit(pos);
                if let Some(action) = self.buttons.release(over.as_ref()) {
                    self.act(cx, action, pos, 1, false);
                }
                if self.buttons.moving() {
                    cx.redraw();
                }
            }
            Event::Scroll { pos, dy, source, time, stop, .. } => {
                self.scroll(pos, dy, source, time, stop);
                cx.redraw();
            }
            Event::Key(k) => self.key(cx, &k),
            // Dictation (VoX over text-input) types into the composer; what
            // it composed so far goes, the next preedit follows.
            Event::Text(text) if self.app.board().open => {
                self.app.board_paste(&text);
                cx.redraw();
            }
            Event::Text(text) if self.app.projects.open => {
                self.project_paste(&text);
                cx.redraw();
            }
            Event::Text(text) if self.app.profiles.open => {
                self.app.profiles.paste(&text);
                cx.redraw();
            }
            Event::Text(text) if self.rename_paste(&text) || self.snooze_paste(&text) || self.kit_paste(&text) => cx.redraw(),
            Event::Text(text) if self.terminal_text(cx, &text, false) => {}
            Event::Text(text) if self.search_has_keys() => {
                self.app.search_paste(&text);
                cx.redraw();
            }
            Event::Text(text) => {
                self.app.dictate(&text, "");
                cx.redraw();
            }
            // To the place that asked for it (`clip`).
            Event::Paste(text) => self.paste_text(cx, &text),
            // What the input method is composing shows at the cursor.
            Event::Preedit(text) => {
                if text != self.app.composer.preedit {
                    self.app.composer.preedit = text;
                    cx.redraw();
                }
            }
            // Back in front: tabs an agent opened meanwhile show up, and a
            // sign-in made meanwhile (in a terminal, «Войти») is seen.
            Event::Focus(true) => {
                self.app.relist_terminals();
                self.app.recheck_sign_in();
            }
            // A right click on a project in the sidebar opens its menu; on a
            // closed chat the search found, «Удалить навсегда»'s card; on a
            // file in the transcript, its menu; on any other text, the
            // menu that copies it (`edit_menu`).
            Event::Press { pos, button: Button::Right, .. } => {
                if self.erase_at(pos) || self.project_menu_at(pos) || self.file_menu_at(pos) || self.edit_menu_at(pos) {
                    cx.redraw();
                }
            }
            Event::Press { .. } | Event::Release { .. } | Event::Focus(_) | Event::LaunchFailed(_) => {}
        }
        // Requests go to the worker at once; anything it already answered shows.
        if self.app.pump() {
            cx.redraw();
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        let opened = self.pump_links(cx);
        if self.app.pump() | self.app.pump_terminals() | self.app.composer.complete.files.pump()
            | self.app.composer.complete.skills.pump() | self.app.hints.pump() | self.thumbs.pump()
            | self.rich.pump() | self.chosen() | self.settings_read() | opened | self.kit_skills_wake() {
            cx.redraw();
        }
        self.text_appearance_received(Instant::now());
    }

    fn animating(&self) -> bool {
        self.rows.appearance.moving() || self.buttons.moving() || self.rows.react.moving(Instant::now())
            || self.pulse.moving(self.level()) || self.talk_scroll.moving() || self.side_scroll.moving()
            || self.pane_scroll.iter().any(|(_, s)| s.moving())
    }

    fn text_field(&self) -> Option<RectF> {
        self.terminal_field().or(self.field)
    }

    /// The conversation's fonts as «Внешний вид» chose ([`ui::read`]).
    fn fonts(&self) -> nova_app::Fonts<'_> {
        nova_app::Fonts { read: ui::read::families(), mono: self.settings.look().mono.as_deref() }
    }

    /// ⌘+ / ⌘− / ⌘0 make all the window larger, as Claude's app does.
    fn zooms(&self) -> bool {
        true
    }

    fn text_purpose(&self) -> nova_app::TextPurpose {
        if self.terminal_field().is_some() { nova_app::TextPurpose::Terminal } else { nova_app::TextPurpose::Normal }
    }

    /// A copied code block's button goes back to «Копировать»; while the
    /// agent works, its line under the transcript moves on each second —
    /// only while the last frame drew it ([`TranscriptRows::ticking`], #1138);
    /// a tooltip the pointer waits for shows.
    fn redraw_at(&self) -> Option<Instant> {
        let copied = self.copied.map(|(_, until)| until).filter(|&until| until > Instant::now());
        let live = self.rows.ticking().then(ui::next_second);
        let soon = self.tip.due(Instant::now()).into_iter().chain(self.terminal_blink_at()).chain(self.menu_due()).chain(self.pop_due());
        copied.into_iter().chain(live).chain(soon).chain(self.app.talk_due()).min()
    }

    fn remote(&mut self, cx: &mut Cx, args: Vec<String>) {
        match Launch::parse(&args) {
            Ok(launch) => self.apply(&launch),
            Err(err) => tracing::warn!(%err, "a launch with arguments this window does not know"),
        }
        cx.redraw();
    }

    /// The user closes the window: «Разговор» ends by their choice and
    /// does not resume in the next window (a restart keeps it).
    fn closing(&mut self, _cx: &mut Cx) {
        self.app.talk_closing();
    }

    /// The process stays until what talk keeps is written.
    fn busy(&self) -> bool {
        self.app.talk_busy()
    }

    /// Settings changed: new chats start with the new choice, once it is
    /// read off this thread.
    fn settings_changed(&mut self, _cx: &mut Cx) {
        self.settings_change();
    }

    /// The clipboard as ⌘V found it: text is typed in, a picture (written
    /// down off this thread) and files are attached.
    fn pasted(&mut self, cx: &mut Cx, pasted: Pasted) {
        match pasted {
            Pasted::Text(text) => return self.event(cx, Event::Paste(text)),
            Pasted::Image { mime, bytes } if !self.pages_open() => self.app.paste_image(&mime, bytes),
            // A cut is attached all the same: the files stay where they are.
            // Files go to a shell as their paths, quoted (as macOS Terminal takes a drop).
            Pasted::Files { paths, .. } if self.focus == Focus::Terminal => {
                let quoted: Vec<String> = paths.iter().map(|p| format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))).collect();
                return self.event(cx, Event::Paste(quoted.join(" ") + " "));
            }
            Pasted::Files { paths, .. } if !self.pages_open() => self.app.attach_files(paths),
            Pasted::Image { .. } | Pasted::Files { .. } => {}
        }
        cx.redraw();
    }

    /// Pictures and files may be dropped on the chat.
    fn accepts_drop(&self, kind: PasteKind) -> bool {
        matches!(kind, PasteKind::Image | PasteKind::Files) && !self.pages_open()
    }

    fn drag_over(&mut self, cx: &mut Cx, over: DragOver) {
        let over = !matches!(over, DragOver::Leave);
        if over != self.drop {
            self.drop = over;
            cx.redraw();
        }
    }

    fn access(&self, drawn: &[Prim]) -> Vec<nova_app::access::Node> {
        self.access_nodes(drawn)
    }

    fn access_act(&mut self, cx: &mut Cx, node: &nova_app::access::Node, act: &nova_app::access::Act) -> bool {
        self.access_do(cx, node, act)
    }

    fn dropped(&mut self, cx: &mut Cx, _pos: (f32, f32), what: Pasted) {
        self.drop = false;
        // A drop is no paste asked for: it goes where the keys are.
        self.paste_to = None;
        self.pasted(cx, what);
    }
}

#[cfg(test)]
mod tests {
    use nova_app::ScrollSource;
    use std::time::Duration;
    use super::*;
    use nova_agent::profiles::{MemoryKeyring, Profiles};
    use nova_brain::hints::{Facts, Hints, Probe};
    use nova_brain::tree::{ByProjects, Known};
    use nova_app::{prints::Frames, KeyEvent, Mode, Request};
    use nova_brain::{Approval, Autonomy, Decision, Entry, Event as AgentEvent, Item, NewChat, Provider, Tool};
    use nova_paint::TextStyle;
    use std::sync::Arc;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    pub(super) const SIZE: (f32, f32) = (1040.0, 640.0);

    fn settings(name: &str, text: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("nova-brain-win-{name}-{}.json", std::process::id()));
        std::fs::write(&p, text).unwrap();
        p
    }

    /// A machine with nothing to hint at.
    pub(super) struct Calm;
    impl Probe for Calm {
        fn facts(&self, _: &std::path::Path) -> Facts {
            Facts::default()
        }
    }

    /// A window whose model talks to no service, of [`SIZE`]: see [`window_in`].
    pub(super) fn window(name: &str, launch: &Launch) -> (BrainWindow, Frames) {
        window_in(name, launch, SIZE)
    }

    /// A window of `size` whose model talks to no service, on the waker of
    /// its frames: it comes back at rest ([`Frames::quiet`]) — its requests
    /// failed, its lists read — so no answer of a thread it started lands
    /// in the middle of a test (#990, #1087). A test that starts a thread
    /// waits for it with the frames' `quiet` too.
    pub(super) fn window_in(name: &str, launch: &Launch, size: (f32, f32)) -> (BrainWindow, Frames) {
        window_on(name, launch, size, PathBuf::from(format!("/nonexistent/nova-brain-win-{name}.sock")))
    }

    /// [`window_in`] over the service at `socket` (a test's stand-in).
    pub(super) fn window_on(name: &str, launch: &Launch, size: (f32, f32), socket: PathBuf) -> (BrainWindow, Frames) {
        // Every thread of the window counts its job (`nova_jobs`): no silence to sit out.
        let mut f = Frames::new(size, None).counted();
        let mut w = BrainWindow::new(socket, settings(name, r#"{"assistant":1,"codex_model":"gpt-5","autonomy":1}"#), f.waker(), launch);
        // Not the user's talk.json: «Разговор» starts as on a first run, and keeps nothing.
        w.app.set_talk_prefs(Default::default(), PathBuf::from(format!("/nonexistent/nova-brain-win-{name}/talk.json")));
        // Nor the user's profiles: none, kept in memory (the user's list read meanwhile goes nowhere).
        let profiles = format!("/nonexistent/nova-brain-win-{name}/profiles.json");
        w.app.set_profiles_store(Profiles::new(profiles.into(), Arc::new(MemoryKeyring::default())));
        // Nor the machine's facts for the empty chat's hints (apt, systemd, disks, git), nor their cache.
        w.app.hints = Hints::with_probe(Arc::new(Calm));
        f.quiet(&mut w);
        // Nor the user's projects, read meanwhile (#1057): the chats group by folder.
        let known = Known::default();
        w.app.grouping = Box::new(ByProjects::new(&nova_paths::xdg::home().to_string_lossy(), known.clone()));
        w.app.projects = nova_brain::project::ProjectPage::new(known);
        (w, f)
    }

    /// The window drawn now, in the frames' f.
    pub(super) fn draw(w: &mut BrainWindow, f: &Frames) -> Vec<Prim> {
        let look = Look { size: SIZE, theme: f.theme(), mode: Mode::Light, focused: true, scale: 1.0, now: std::time::Instant::now(), motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    pub(super) fn spot(w: &BrainWindow, action: &BrainAction) -> (f32, f32) {
        let h = w.hits.iter().find(|h| h.action == *action).unwrap_or_else(|| panic!("{action:?} is drawn"));
        (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0)
    }

    pub(super) fn click(w: &mut BrainWindow, pos: (f32, f32)) -> Cx {
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos, button: Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut cx, Event::Release { pos, button: Button::Left, mods: Default::default() });
        cx
    }

    pub(super) fn key(w: &mut BrainWindow, key: nova_app::Key, ctrl: bool) -> Cx {
        let mut cx = Cx::default();
        let mods = nova_app::Mods { ctrl, ..Default::default() };
        w.event(&mut cx, Event::Key(KeyEvent { key, mods, text: None, repeat: false }));
        cx
    }

    fn texts(prims: &[Prim]) -> Vec<&str> {
        prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect()
    }

    #[test]
    fn launches_name_a_chat_or_a_session() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Launch::parse(&[]), Ok(Launch::default()));
        assert_eq!(Launch::parse(&args(&["--server", "Local agent"])), Ok(Launch { server: Some("Local agent".into()), ..Default::default() }), "Settings opens a server's form");
        assert!(Launch::parse(&args(&["--add-server"])).unwrap().servers());
        assert!(Launch::parse(&args(&["--connect", "telegram"])).unwrap().connect, "Settings → Аккаунты opens Telegram's steps");
        assert_eq!(Launch::parse(&args(&["--kit", "servers"])).unwrap().kit, Some(nova_brain::kit::Tab::Servers), "the Dispatcher page opens «Настроить»");
        assert!(Launch::parse(&args(&["--kit", "nope"])).is_err());
        assert!(Launch::parse(&args(&["--connect", "fax"])).is_err());
        assert_eq!(Launch::parse(&args(&["--session", "7"])), Ok(Launch { session: Some(7), ..Default::default() }));
        assert_eq!(Launch::parse(&args(&["--session", "7", "--beside"])), Ok(Launch { session: Some(7), beside: true, ..Default::default() }));
        let ask = Launch::parse(&args(&["--cwd", "/srv", "--ask", "Что здесь?"])).unwrap();
        assert!(ask.starts_chat() && ask.cwd.as_deref() == Some("/srv") && ask.ask.as_deref() == Some("Что здесь?"));
        assert!(Launch::parse(&args(&["--session", "x"])).is_err());
        assert!(Launch::parse(&args(&["--cwd"])).is_err());
        assert!(Launch::parse(&args(&["--bogus"])).is_err());
    }

    #[test]
    fn ask_opens_a_new_chat_in_the_folder_with_the_question() {
        let launch = Launch { cwd: Some("/srv/www".into()), ask: Some("Что в этой папке?".into()), ..Default::default() };
        let (mut w, f) = window("ask", &launch);
        assert_eq!((w.app.current, w.app.new_chat.cwd.as_str(), w.app.composer.draft.text()), (None, "/srv/www", "Что в этой папке?"));
        assert_eq!(w.app.new_chat.provider, Provider::CODEX, "from settings");
        // A second ask (Files' «Спросить» again) replaces the draft.
        w.app.current = Some(3);
        w.remote(&mut Cx::default(), vec!["--cwd".into(), "/tmp".into(), "--ask".into(), "А тут?".into()]);
        assert_eq!((w.app.current, w.app.new_chat.cwd.as_str(), w.app.composer.draft.text()), (None, "/tmp", "А тут?"));
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"А тут?"), "the question is in the composer");
        // «Передать Помощнику» from a chat's picture: that chat, the words after what was typed.
        w.remote(&mut Cx::default(), vec!["--session".into(), "9".into(), "--ask".into(), "Кнопка съехала\n\nСнимок: /s/9/shots/a.png".into()]);
        assert_eq!(w.app.current, Some(9), "the chat the picture is of, not a new one");
        assert_eq!(w.app.composer.draft.text(), "А тут?\n\nКнопка съехала\n\nСнимок: /s/9/shots/a.png");
    }

    #[test]
    fn typing_dictation_and_paste_go_to_the_composer() {
        let (mut w, f) = window("type", &Launch::default());
        draw(&mut w, &f);
        assert!(w.text_field().is_some(), "text input is on for the composer");
        key(&mut w, nova_app::Key::Char('l'), false);
        key(&mut w, nova_app::Key::Char('s'), false);
        key(&mut w, nova_app::Key::Space, false);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Text("-la".into()));
        assert_eq!(w.app.composer.draft.text(), "ls -la");
        w.event(&mut cx, Event::Preedit(" /etc".into()));
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"ls -la /etc"), "the preedit shows at the cursor");
        assert_eq!(w.app.composer.draft.text(), "ls -la", "but is not typed yet");
        w.event(&mut cx, Event::Preedit(String::new()));
        let cx = key(&mut w, nova_app::Key::Char('v'), true);
        assert_eq!(cx.requests(), [Request::PasteAny], "Ctrl+V reads the clipboard, pictures and files too");
        w.event(&mut Cx::default(), Event::Paste(" | wc".into()));
        assert_eq!(w.app.composer.draft.text(), "ls -la | wc");
        let shift = nova_app::Mods { shift: true, ..Default::default() };
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Enter, mods: shift, text: None, repeat: false }));
        assert_eq!(w.app.composer.draft.text(), "ls -la | wc\n", "Shift+Enter breaks the line");
    }

    #[test]
    fn nothing_wakes_an_idle_window_and_a_working_one_ticks_each_second() {
        let (mut w, theme) = window("tick", &Launch::default());
        draw(&mut w, &theme);
        assert_eq!(w.redraw_at(), None, "idle: nothing to wake for");
        w.app.starting = true;
        draw(&mut w, &theme);
        let at = w.redraw_at().expect("the live line moves on");
        assert!(at <= Instant::now() + Duration::from_millis(1001), "within the second");
    }

    #[test]
    fn a_permission_waiting_for_the_user_wakes_nothing() {
        // #1138: the card waits for the user; the live line is not drawn, so nothing ticks.
        let (mut w, theme) = window("tick-ask", &Launch::default());
        let s: nova_brain::SessionInfo = serde_json::from_value(serde_json::json!({ "id": 3, "provider": "claude", "cwd": "/tmp", "state": "waiting" })).unwrap();
        w.app.sessions = vec![s];
        w.app.current = Some(3);
        w.app.pending.insert("a1".into());
        assert!(w.app.working());
        draw(&mut w, &theme);
        assert_eq!(w.redraw_at(), None, "a card waits: no frame a second");
        w.app.pending.clear();
        draw(&mut w, &theme);
        assert!(w.redraw_at().is_some(), "working again: the line moves on");
        // Another page over the transcript: its line is not seen.
        w.app.open_profiles();
        draw(&mut w, &theme);
        assert_eq!(w.redraw_at(), None, "the line out of sight ticks for no one");
    }

    #[test]
    fn clicks_send_suggestions_and_answer_permissions() {
        let (mut w, f) = window("click", &Launch::default());
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Suggest(0));
        let cx = click(&mut w, at);
        assert!(cx.redraws());
        // Sent as the first message: on its way, or already failed (no service here).
        assert!(w.app.starting || w.app.status.is_some(), "the suggestion was sent");
        // A session waiting for a permission.
        w.app.starting = false;
        w.app.current = Some(1);
        let tool = Tool::Command { command: "sudo apt install docker.io".into(), cwd: None };
        w.app.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: AgentEvent::Approval(Approval { id: "ap".into(), tool, reason: None }) } });
        w.app.pending.insert("ap".into());
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Answer("ap".into(), Decision::Deny));
        // The glass button goes in on press, and answers only when let go over it.
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: at, button: Button::Left, clicks: 1, mods: Default::default() });
        assert!(cx.redraws() && w.animating() && !w.app.pending.is_empty(), "held, not answered yet");
        std::thread::sleep(Duration::from_millis(40));
        let prims = draw(&mut w, &f);
        assert!(prims.iter().any(|p| matches!(p, Prim::Plate { id, style, .. } if id.starts_with("b-deny") && style.grow > 1.0)), "drawn pressed");
        w.event(&mut cx, Event::Motion { pos: (at.0, at.1 + 200.0), mods: Default::default() });
        w.event(&mut cx, Event::Release { pos: (at.0, at.1 + 200.0), button: Button::Left, mods: Default::default() });
        assert!(!w.app.pending.is_empty(), "let go elsewhere: no answer");
        click(&mut w, at);
        assert!(w.app.pending.is_empty(), "answered");
    }

    #[test]
    fn the_wheel_scrolls_the_part_under_the_pointer() {
        let (mut w, f) = window("scroll", &Launch::default());
        draw(&mut w, &f);
        let side = spot(&w, &BrainAction::Sidebar);
        let wheel = |pos, dy| Event::Scroll { pos, dx: 0.0, dy, mods: Default::default(), source: ScrollSource::Wheel, time: 1000, stop: false };
        w.event(&mut Cx::default(), wheel(side, 30.0));
        assert!(w.side_scroll.moving() && !w.talk_scroll.moving() && w.app.scroll.stick, "the sidebar glides");
        assert!(w.animating(), "and the frames come while it does");
        w.event(&mut Cx::default(), wheel((SIZE.0 * 0.6, SIZE.1 * 0.4), -20.0));
        assert!(w.talk_scroll.moving() && !w.app.scroll.stick, "scrolling the transcript leaves the bottom");
    }

    #[test]
    fn the_wheel_over_a_chat_s_row_scrolls_the_sidebar_not_the_transcript() {
        use nova_agent::wire::{Role, SessionInfo, State};
        let (mut w, f) = window("scroll-row", &Launch::default());
        let chat = |id| SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: nova_agent::Provider::CLAUDE, cwd: "/home/u/projects/NovaOS".into(), model: None, autonomy: nova_agent::Autonomy::Ask, effort: None, profile: None, title: format!("Чат {id}"), state: State::Idle, agent_session: None, created: 0, updated: id as i64, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        w.app.sessions = (1..=40).map(chat).collect();
        draw(&mut w, &f);
        let row = spot(&w, &BrainAction::Select(40));
        let wheel = Event::Scroll { pos: row, dx: 0.0, dy: 30.0, mods: Default::default(), source: ScrollSource::Wheel, time: 1000, stop: false };
        w.event(&mut Cx::default(), wheel);
        assert!(w.side_scroll.moving() && !w.talk_scroll.moving() && w.app.scroll.stick, "the rows glide, the transcript stays");
    }

    /// Where `text` is drawn and its font size.
    pub(super) fn text_at(prims: &[Prim], text: &str) -> ((f32, f32), f32) {
        prims.iter().find_map(|p| if let Prim::Text { pos, text: t, style } = p { (t == text).then_some((*pos, style.size)) } else { None }).unwrap_or_else(|| panic!("{text:?} is drawn"))
    }

    /// A session showing one answer of the agent.
    pub(super) fn answer(name: &str, text: &str) -> (BrainWindow, Frames, Vec<Prim>) {
        let (mut w, f) = window(name, &Launch::default());
        w.app.current = Some(1);
        w.app.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: AgentEvent::Text { id: "t".into(), delta: text.into() } } });
        let prims = draw(&mut w, &f);
        (w, f, prims)
    }

    fn copied(cx: &Cx) -> Option<&str> {
        cx.requests().iter().find_map(|r| if let Request::Copy(t) = r { Some(t.as_str()) } else { None })
    }

    const ANSWER: &str = "Можно запустить его самому:\n```bash\nsudo bash ~/format.sh\n```\nИли перезапустите.";

    #[test]
    fn a_drag_over_the_transcript_selects_and_ctrl_c_copies() {
        let (mut w, f, prims) = answer("drag", ANSWER);
        let ((x0, y0), size) = text_at(&prims, "Можно запустить его самому:");
        let ((_, y1), _) = text_at(&prims, "Или перезапустите.");
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: (x0 - 3.0, y0 + size / 2.0), button: Button::Left, clicks: 1, mods: Default::default() });
        draw(&mut w, &f);
        w.event(&mut cx, Event::Motion { pos: (x0 + 400.0, y1 + size / 2.0), mods: Default::default() });
        w.event(&mut cx, Event::Release { pos: (x0 + 400.0, y1 + size / 2.0), button: Button::Left, mods: Default::default() });
        let prims = draw(&mut w, &f);
        assert!(prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("b-selection"))), "the selection is lit");
        let cx = key(&mut w, nova_app::Key::Char('c'), true);
        assert_eq!(copied(&cx), Some("Можно запустить его самому:\n\nsudo bash ~/format.sh\n\nИли перезапустите."));
        // A click without a drag clears it; Ctrl+C then copies nothing.
        click(&mut w, (x0 + 10.0, y0 + size / 2.0));
        draw(&mut w, &f);
        assert_eq!(copied(&key(&mut w, nova_app::Key::Char('c'), true)), None);
    }

    #[test]
    fn a_double_click_picks_a_word_and_ctrl_c_copies_it_on_a_russian_layout() {
        let (mut w, f, prims) = answer("word", ANSWER);
        let ((x, y), size) = text_at(&prims, "sudo bash ~/format.sh");
        // Inside the path, 14 letters in.
        let at = (x + 14.0 * size * 0.55, y + size / 2.0);
        w.event(&mut Cx::default(), Event::Press { pos: at, button: Button::Left, clicks: 2, mods: Default::default() });
        draw(&mut w, &f);
        let cx = key(&mut w, nova_app::Key::Char('с'), true);
        assert_eq!(copied(&cx), Some("~/format.sh"));
    }

    #[test]
    fn a_code_block_has_a_button_that_copies_it() {
        let (mut w, f, _) = answer("code", "Скрипт:\n```sh\nset -eu\n\nmkfs.ext4 -L kingston120 /dev/sdb1\n```");
        let at = w.hits.iter().find(|h| matches!(h.action, BrainAction::CopyCode(..))).map(|h| (h.rect.x + 4.0, h.rect.y + 4.0)).expect("the code block has a copy button");
        let cx = click(&mut w, at);
        assert_eq!(copied(&cx), Some("set -eu\n\nmkfs.ext4 -L kingston120 /dev/sdb1"), "the block as written, empty lines too");
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"Скопировано"), "the button says it was copied");
        assert!(w.redraw_at().is_some(), "and goes back on its own");
    }

    fn key_with(w: &mut BrainWindow, key: nova_app::Key, mods: nova_app::Mods) -> Cx {
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Key(KeyEvent { key, mods, text: None, repeat: false }));
        cx
    }

    fn lit(prims: &[Prim]) -> usize {
        prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("b-selection"))).count()
    }

    #[test]
    fn the_draft_selects_with_the_mouse_and_copies_cuts_and_undoes() {
        let (mut w, f) = window("draft-select", &Launch::default());
        let text = "Память. Занято около 10 ГБ из 59";
        w.app.composer.draft = nova_brain::Draft::new(text);
        let prims = draw(&mut w, &f);
        let ((x, y), size) = text_at(&prims, text);
        let (mut cx, at) = (Cx::default(), |n: f32| (x + n * size * 0.55, y + size / 2.0));
        w.event(&mut cx, Event::Press { pos: at(-0.3), button: Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut cx, Event::Motion { pos: at(6.2), mods: Default::default() });
        w.event(&mut cx, Event::Release { pos: at(6.2), button: Button::Left, mods: Default::default() });
        assert_eq!(w.app.composer.draft.selected(), Some("Память"));
        assert_eq!(lit(&draw(&mut w, &f)), 1, "the selection is lit in the field");
        assert_eq!(copied(&key(&mut w, nova_app::Key::Char('c'), true)), Some("Память"));
        // A double click picks a word; ⌘X takes it to the clipboard.
        w.event(&mut Cx::default(), Event::Press { pos: at(10.0), button: Button::Left, clicks: 2, mods: Default::default() });
        assert_eq!(w.app.composer.draft.selected(), Some("Занято"));
        assert_eq!(copied(&key(&mut w, nova_app::Key::Char('ч'), true)), Some("Занято"), "⌘X on a Russian layout");
        assert_eq!(w.app.composer.draft.text(), "Память.  около 10 ГБ из 59");
        // ⌘A, then typing replaces it all; ⌘Z brings it back.
        key(&mut w, nova_app::Key::Char('a'), true);
        assert_eq!(w.app.composer.draft.selected(), Some("Память.  около 10 ГБ из 59"));
        key(&mut w, nova_app::Key::Char('x'), false);
        assert_eq!(w.app.composer.draft.text(), "x");
        key(&mut w, nova_app::Key::Char('z'), true);
        assert_eq!(w.app.composer.draft.text(), "Память.  около 10 ГБ из 59");
        let shift_cmd = nova_app::Mods { ctrl: true, shift: true, ..Default::default() };
        key_with(&mut w, nova_app::Key::Char('Z'), shift_cmd);
        assert_eq!(w.app.composer.draft.text(), "x", "⌘⇧Z");
    }

    #[test]
    fn cmd_a_and_cmd_c_take_the_part_last_clicked() {
        let (mut w, f, prims) = answer("all", ANSWER);
        w.app.composer.draft = nova_brain::Draft::new("черновик");
        draw(&mut w, &f);
        let ((x0, y0), size) = text_at(&prims, "Можно запустить его самому:");
        click(&mut w, (x0 + 10.0, y0 + size / 2.0));
        draw(&mut w, &f);
        key(&mut w, nova_app::Key::Char('a'), true);
        assert!(lit(&draw(&mut w, &f)) >= 3, "the transcript is lit");
        let cx = key(&mut w, nova_app::Key::Char('c'), true);
        assert_eq!(copied(&cx), Some("Можно запустить его самому:\n\nsudo bash ~/format.sh\n\nИли перезапустите."));
        assert_eq!(w.app.composer.draft.selected(), None, "the draft has nothing selected");
        // Typing goes to the draft, which takes ⌘A back; the transcript lets go.
        key(&mut w, nova_app::Key::Char('!'), false);
        assert_eq!(w.app.composer.draft.text(), "черновик!");
        assert_eq!(copied(&key(&mut w, nova_app::Key::Char('c'), true)), None);
        key(&mut w, nova_app::Key::Char('a'), true);
        assert_eq!(w.app.composer.draft.selected(), Some("черновик!"));
        assert_eq!(lit(&draw(&mut w, &f)), 1, "only the draft is lit");
        // A press in the transcript drops the draft's selection.
        click(&mut w, (x0 + 10.0, y0 + size / 2.0));
        assert_eq!(w.app.composer.draft.selected(), None);
        // Esc lets go of both.
        key(&mut w, nova_app::Key::Char('a'), true);
        draw(&mut w, &f);
        key(&mut w, nova_app::Key::Escape, false);
        assert_eq!(lit(&draw(&mut w, &f)), 0);
    }

    #[test]
    fn cmd_a_over_an_empty_chat_selects_the_draft() {
        let (mut w, f) = window("empty-all", &Launch::default());
        w.app.composer.draft = nova_brain::Draft::new("ls -la");
        draw(&mut w, &f);
        click(&mut w, (SIZE.0 * 0.6, SIZE.1 * 0.3));
        key(&mut w, nova_app::Key::Char('a'), true);
        assert_eq!(w.app.composer.draft.selected(), Some("ls -la"));
    }

    #[test]
    fn arrows_go_by_the_lines_as_drawn() {
        let (mut w, f) = window("arrows", &Launch::default());
        let text = "слово ".repeat(40);
        let text = text.trim_end();
        w.app.composer.draft = nova_brain::Draft::new(text);
        draw(&mut w, &f);
        let none = nova_app::Mods::default();
        key_with(&mut w, nova_app::Key::Up, none);
        let up = w.app.composer.draft.caret();
        assert!(up > 0 && up < text.len(), "one line up: {up}");
        draw(&mut w, &f);
        key_with(&mut w, nova_app::Key::Down, none);
        assert_eq!(w.app.composer.draft.caret(), text.len(), "and back down to the end");
        // ⌘↑ arrives as Ctrl+Home; ⌘⇧→ as Shift+End.
        key_with(&mut w, nova_app::Key::Home, nova_app::Mods { ctrl: true, ..none });
        assert_eq!(w.app.composer.draft.caret(), 0);
        draw(&mut w, &f);
        key_with(&mut w, nova_app::Key::End, nova_app::Mods { shift: true, ..none });
        let line = w.app.composer.draft.selected().expect("the first line is selected").to_string();
        assert!(line.starts_with("слово") && line.len() < text.len() && !line.ends_with(' '), "{line:?}");
        // ⌥⇧← takes the last word off the selection.
        key_with(&mut w, nova_app::Key::Left, nova_app::Mods { alt: true, shift: true, ..none });
        assert_eq!(w.app.composer.draft.selected().map(str::len), Some(line.len() - "слово".len()));
    }

    #[test]
    fn settings_change_what_new_chats_start_with() {
        let (mut w, mut f) = window("settings", &Launch { cwd: Some("/srv".into()), ..Default::default() });
        settings("settings", r#"{"assistant":0,"claude_model":"opus"}"#);
        w.settings_changed(&mut Cx::default());
        // Read off the thread, a job of the window; its wake takes them in.
        f.quiet(&mut w);
        assert_eq!(w.app.new_chat, NewChat { provider: Provider::CLAUDE, model: Some("opus".into()), autonomy: Autonomy::Ask, cwd: "/srv".into(), profile: None });
    }

    #[test]
    fn a_pasted_picture_and_dropped_files_become_chips_and_go_with_the_message() {
        let (mut w, mut f) = window("attach", &Launch::default());
        let dir = std::env::temp_dir().join(format!("nova-brain-win-attach-{}", std::process::id()));
        w.app.set_pastes_dir(dir.clone());
        w.app.composer.draft = nova_brain::Draft::new("что тут?");
        w.pasted(&mut Cx::default(), Pasted::Image { mime: "image/png".into(), bytes: b"\x89PNG\r\n\x1a\n".to_vec() });
        f.quiet(&mut w);
        assert!(!w.app.composer.attachments.writing(), "the picture is written down");
        assert!(w.accepts_drop(PasteKind::Files) && w.accepts_drop(PasteKind::Image) && !w.accepts_drop(PasteKind::Text));
        w.drag_over(&mut Cx::default(), DragOver::Enter { pos: (500.0, 300.0), kind: PasteKind::Files });
        assert!(texts(&draw(&mut w, &f)).contains(&"Отпустите, чтобы приложить"), "the chat shows where to drop");
        w.dropped(&mut Cx::default(), (500.0, 300.0), Pasted::Files { paths: vec!["/home/u/notes.txt".into(), "/home/u/log.txt".into()], cut: true });
        let prims = draw(&mut w, &f);
        let shown = texts(&prims);
        assert!(!shown.contains(&"Отпустите, чтобы приложить"), "dropped: the highlight goes");
        assert!(shown.contains(&"notes.txt") && shown.contains(&"log.txt"), "chips name the files: {shown:?}");
        assert!(prims.iter().any(|p| matches!(p, Prim::Icon { icon: nova_paint::Icon::Image, .. })), "the picture has the picture glyph");
        // × takes a file off and the composer keeps the keyboard.
        click_on(&mut w, &BrainAction::Unattach(1));
        assert_eq!((w.app.composer.attachments.list().len(), w.focus), (2, Focus::Draft));
        key(&mut w, nova_app::Key::Char('!'), false);
        assert_eq!(w.app.composer.draft.text(), "что тут?!");
        assert_eq!(w.app.composer.attachments.list()[1].path, PathBuf::from("/home/u/log.txt"));
        // Text from the clipboard still types in.
        w.pasted(&mut Cx::default(), Pasted::Text(" ещё".into()));
        assert_eq!(w.app.composer.draft.text(), "что тут?! ещё");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Send);
        // There is no service here: the worker may already have given the
        // message back (text and files whole) by the time the click returns.
        let sent = w.app.composer.attachments.is_empty() && w.app.composer.draft.is_blank();
        let back = w.app.status.is_some() && w.app.composer.attachments.list().len() == 2 && w.app.composer.draft.text() == "что тут?! ещё";
        assert!(sent || back, "sent with the message: {:?} {:?}", w.app.composer.attachments.list(), w.app.composer.draft.text());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_chips_open_the_menus_of_models_efforts_and_modes() {
        use nova_brain::models::Model;
        let (mut w, mut f) = window("menu", &Launch::default());
        w.app.menu.set_loader(Arc::new(|_| vec![Model { id: "gpt-5".into(), label: "GPT-5".into(), ..Default::default() }, Model { id: "gpt-5-mini".into(), label: "GPT-5 mini".into(), ..Default::default() }]));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ModelMenu);
        f.quiet(&mut w);
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"GPT-5 mini") && texts(&prims).contains(&"Усилие"), "{:?}", texts(&prims));
        // «Усилие» opens its flyout of efforts; Esc closes the flyout first.
        click_on(&mut w, &BrainAction::Flyout(nova_brain::models::Flyout::Effort));
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"Высокое"), "{:?}", texts(&prims));
        key(&mut w, nova_app::Key::Escape, false);
        assert!(w.app.menu.open && w.app.menu.flyout.is_none(), "the flyout went, its menu stays");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::PickModel(Some("gpt-5-mini".into())));
        assert!(!w.app.menu.open, "a model picked: the menu closes");
        assert_eq!(w.app.chat().model.as_deref(), Some("gpt-5-mini"));
        // Esc and a press beside it close it too.
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ModelMenu);
        assert!(w.app.menu.open);
        key(&mut w, nova_app::Key::Escape, false);
        assert!(!w.app.menu.open);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ModelMenu);
        draw(&mut w, &f);
        click(&mut w, (SIZE.0 - 20.0, SIZE.1 / 2.0));
        assert!(!w.app.menu.open, "a press beside the menu");
        // The mode chip has a menu of its own: a mode picked closes it.
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ChipMenu(nova_brain::models::Chip::Mode));
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"Разрешения · этот чат") && texts(&prims).contains(&"Спрашивать"), "{:?}", texts(&prims));
        click_on(&mut w, &BrainAction::PickAutonomy(Autonomy::Ask));
        assert_eq!((w.app.chat().autonomy, w.app.menu.open), (Autonomy::Ask, false));
    }

    #[test]
    fn a_diff_unfolds_and_a_picture_opens() {
        let (mut w, mut f) = window("diff", &Launch::default());
        w.app.current = Some(1);
        let old: String = (0..10).map(|i| format!("old {i}\n")).collect();
        let new: String = (0..10).map(|i| format!("new {i}\n")).collect();
        let tool = Tool::Edit { path: "/p/a.rs".into(), diff: None, files: vec![nova_brain::FileDiff::edits("/p/a.rs", &[(&old, &new)], 65536)] };
        w.app.transcript.push(Entry { seq: 1, at: 0, item: Item::User { relayed: false, aloud: None, delivery: None,
            text: "почини".into(), attachments: vec!["/s/1/files/shot.png".into()], source: None, aside: None, reaction: None } });
        w.app.transcript.push(Entry { seq: 2, at: 0, item: Item::Agent { event: AgentEvent::ToolStarted { id: "e1".into(), tool } } });
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"Показать всё · ещё 8 строк"), "{:?}", texts(&prims));
        click_on(&mut w, &BrainAction::Expand("e1".into()));
        assert!(texts(&draw(&mut w, &f)).contains(&"Свернуть"));
        assert!(w.app.expanded.contains("e1"));
        let cx = click_on(&mut w, &BrainAction::Expand("e1".into()));
        assert!(cx.redraws() && w.app.expanded.is_empty());
        // A thumbnail opens its picture: a PNG in «Разметка», or the viewer.
        let mut cx = Cx::default();
        w.act(&mut cx, BrainAction::Open("/s/1/files/shot.png".into()), (0.0, 0.0), 1, false);
        f.quiet_in(&mut w, &mut cx);
        let Some(Request::Launch(argv)) = cx.requests().first() else { panic!("{:?}", cx.requests()) };
        assert_eq!(argv.last().map(|a| a.to_string_lossy().into_owned()).as_deref(), Some("/s/1/files/shot.png"));
        assert_eq!(links::open_argv(std::path::Path::new("/x/photo.jpg"), Some(1))[0], "xdg-open", "not a PNG: the default viewer");
    }

    #[test]
    fn a_link_opens_on_release_and_a_drag_over_it_selects_instead() {
        let (mut w, mut f, _) = answer("link", "Сайт https://nova.dev/docs и файл /etc/hosts.");
        let link = nova_brain::markdown::Link::Url("https://nova.dev/docs".into());
        let at = spot(&w, &BrainAction::OpenLink(link.clone()));
        assert!(click(&mut w, at).requests().is_empty(), "what the link is, is looked at off this thread");
        let mut cx = Cx::default();
        f.quiet_in(&mut w, &mut cx);
        assert!(cx.requests().iter().any(|r| matches!(r, Request::Launch(argv) if argv.iter().any(|a| a == "https://nova.dev/docs"))), "{:?}", cx.requests());
        // A press on the link and a drag away: text is selected, nothing opens.
        draw(&mut w, &f);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: at, button: Button::Left, clicks: 1, mods: Default::default() });
        draw(&mut w, &f);
        w.event(&mut cx, Event::Motion { pos: (at.0 + 120.0, at.1), mods: Default::default() });
        draw(&mut w, &f);
        w.event(&mut cx, Event::Release { pos: (at.0 + 120.0, at.1), button: Button::Left, mods: Default::default() });
        w.wake(&mut cx);
        assert!(!cx.requests().iter().any(|r| matches!(r, Request::Launch(_))) && w.opening.idle(), "a drag selects");
        assert!(w.selection.text().is_some());
        // The pointer over the link underlines it: one redraw on the way in, none while it stays.
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Motion { pos: (at.0 + 400.0, at.1 + 300.0), mods: Default::default() });
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Motion { pos: at, mods: Default::default() });
        assert!(cx.redraws(), "the link under the pointer changed");
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Motion { pos: (at.0 + 1.0, at.1), mods: Default::default() });
        assert!(!cx.redraws(), "the same link: nothing to draw");
        let prims = draw(&mut w, &f);
        assert!(prims.iter().any(|p| matches!(p, Prim::Plate { id, style, .. } if id.starts_with("b-md-link") && style.top.a > 0.8)), "underlined");
    }

    #[test]
    fn a_path_with_spaces_is_one_link_and_its_file_shows_selected_in_files() {
        let dir = std::env::temp_dir().join(format!("nova-brain-link-{}", std::process::id()));
        let folder = dir.join("Записи экрана");
        let file = folder.join("Запись экрана 2026-10-31 в 13.24.30.mp4");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&file, b"x").unwrap();
        let text = format!("Нашёл. Запись сохранилась сюда:\n\n{}\n\nЭто MP4.", file.display());
        let (mut w, mut f, _) = answer("spaced-link", &text);
        let link = nova_brain::markdown::Link::Path { path: file.to_string_lossy().into_owned(), line: None };
        let at = spot(&w, &BrainAction::OpenLink(link));
        let mut cx = click(&mut w, at);
        f.quiet_in(&mut w, &mut cx);
        let Some(Request::Launch(argv)) = cx.requests().first() else { panic!("{:?}", cx.requests()) };
        let argv: Vec<String> = argv.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(argv[0].ends_with("nova-files") && argv[1..] == ["--folder".to_string(), file.to_string_lossy().into_owned()], "Files, the file selected: {argv:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    pub(super) fn click_on(w: &mut BrainWindow, action: &BrainAction) -> Cx {
        let at = spot(w, action);
        click(w, at)
    }

    /// The window at rest: the profiles jobs under way (a job of the window each) are done.
    fn settle(w: &mut BrainWindow, f: &mut Frames) {
        f.quiet(w);
        assert!(!w.app.profiles.busy, "the job finished");
    }

    #[test]
    fn a_profile_is_added_on_its_page_and_a_new_chat_runs_on_it() {
        use nova_agent::profiles::{Keyring, MemoryKeyring, Profiles};
        use nova_brain::profiles::FormField;
        let (mut w, mut f) = window("profiles", &Launch::default());
        w.app.menu.agents.set_loader(Arc::new(|| vec![nova_agent::detect::Status {
            provider: Provider::CODEX, program: Some("/test/bin/codex".into()), signed_in: false, account: String::new(), error: None,
        }]));
        let dir = std::env::temp_dir().join(format!("nova-brain-win-profiles-{}", std::process::id()));
        let keys = MemoryKeyring::default();
        w.app.set_profiles_store(Profiles::new(dir.join("llm-profiles.json"), Arc::new(keys.clone())));
        draw(&mut w, &f);
        // «Кто делает»'s last row opens the page.
        click_on(&mut w, &BrainAction::ChipMenu(nova_brain::models::Chip::Who));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Profiles);
        settle(&mut w, &mut f);
        assert!(texts(&draw(&mut w, &f)).contains(&"Своих серверов пока нет."));
        click_on(&mut w, &BrainAction::AddProfile);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ProfileKind(nova_brain::profiles::ApiKind::OpenAi));
        for c in "vLLM".chars() {
            key(&mut w, nova_app::Key::Char(c), false);
        }
        key(&mut w, nova_app::Key::Tab, false);
        w.event(&mut Cx::default(), Event::Paste("http://gpu:8000/v1".into()));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ProfileField(FormField::Key));
        assert_eq!(key(&mut w, nova_app::Key::Char('v'), true).requests(), [Request::Paste]);
        w.event(&mut Cx::default(), Event::Paste("sk-gpu".into()));
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"••••••") && !texts(&prims).iter().any(|t| t.contains("sk-gpu")), "the key shows as dots");
        // The form is taller than the window (#1696): the wheel brings «Сохранить» into sight.
        let wheel = Event::Scroll { pos: (520.0, 300.0), dx: 0.0, dy: 2000.0, mods: Default::default(), source: nova_app::ScrollSource::Wheel, time: 1000, stop: false };
        w.event(&mut Cx::default(), wheel);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::SaveProfile);
        settle(&mut w, &mut f);
        assert_eq!(keys.lookup("vLLM"), Ok(Some("sk-gpu".into())));
        assert_eq!(w.app.profiles.list.len(), 1);
        // Back to the chat: «Кто делает» offers the profile.
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::CloseProfiles);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ChipMenu(nova_brain::models::Chip::Who));
        draw(&mut w, &f);
        let vllm = w.app.whos().iter().position(|who| who.name == "vLLM").unwrap();
        let target = w.app.whos()[vllm].target();
        click_on(&mut w, &BrainAction::Who(target));
        let chat = w.app.chat();
        assert_eq!((chat.provider, chat.profile.as_deref()), (Provider::CODEX, Some("vLLM")));
        let prims = draw(&mut w, &f);
        assert!(texts(&prims).contains(&"vLLM"), "the model chip names the profile");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #879: «Кто делает» says in the tree that it chooses the agent, and the
    /// mark where another agent took the chat over is read out.
    #[test]
    fn the_agent_chip_and_the_handoff_mark_are_in_the_tree() {
        use nova_agent::handoff::Handed;
        use nova_brain::{Entry, Item, Provider};
        let (mut w, f) = window("handoff-tree", &Launch::default());
        w.app.current = Some(1);
        let handed = Handed { from: Provider::CLAUDE, to: Provider::CODEX, profile: None, kept: 14, total: 30, file: None, lost: false, compacted: None };
        w.app.transcript = vec![Entry { seq: 1, at: 0, item: Item::Handoff { handed } }];
        let prims = draw(&mut w, &f);
        let nodes = App::access(&w, &prims);
        let mark = nova_brain::words::chat::handed("Codex", 14, 30);
        assert!(nodes.iter().any(|n| n.role == nova_app::access::Role::Label && n.label.contains(mark.as_str())), "the mark «{mark}» is read: {:?}", nodes.iter().map(|n| &n.label).collect::<Vec<_>>());
        let chip = nodes.iter().find(|n| n.key == format!("{:?}", BrainAction::ChipMenu(nova_brain::models::Chip::Who))).expect("«Кто делает» is in the tree");
        assert!(chip.label.starts_with(crate::words::access::agent_cli()), "named for what it chooses: {:?}", chip.label);
    }
}

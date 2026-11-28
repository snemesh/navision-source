// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Files window: pointer gestures, keys and effects of the body that
//! `ui` lays out over a `FilesApp`. While a text field has the keys they go
//! to it as a field takes them; otherwise they are the list's. Its glass
//! buttons act when let go over them ([`nova_app::press`]), and the views'
//! plate slides to a new choice ([`nova_app::slide`]). Picking for
//! another app (`nova-files --pick`) is [`pick`]'s, dragging files out of
//! the window and dropping them onto it [`drag`]'s, selecting with a band
//! dragged over the items [`band`]'s; what the window asks
//! of the shell and what the clipboard brings back is [`effect`]'s; the
//! panels over the list (menus, «Свойства», questions) take their clicks
//! in [`panels`]; the title strip the window takes is [`strip`]'s,
//! what screen readers and agents see of it [`access`]'s, the left
//! button from press to release [`gesture`]'s and what a launch asks
//! [`args`]'.

mod access;
mod args;
mod band;
mod drag;
mod effect;
mod gesture;
mod look;
mod panels;
mod pick;
mod scroll;
mod strip;

pub use args::{folder_of, view_of};
pub use drag::Drag;
use gesture::Gesture;
pub use pick::Session;

use crate::{
    field::FieldViews,
    ui::{self, Body, FileAction, FileHit, PickAction, Places},
};
use nova_app::{jobs::Job, press::Buttons, slide::Segments, App, Button, Cx, DragOut, DragOver, Event, KeyEvent, Look, Measure, Mods, PasteKind, Pasted, Prim, RectF, Scroller, Waker};
use nova_files::{FilesApp, Focus, Key, View};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

/// A folder that takes longer than this to read says so.
const SLOW_LOADING: Duration = Duration::from_millis(300);

pub struct FilesWindow {
    app: FilesApp,
    /// Hits of the last drawn body, topmost first.
    hits: Vec<FileHit>,
    gesture: Gesture,
    /// The glass buttons held down or springing back.
    buttons: Buttons<FileAction>,
    /// The segments' plates, sliding to a new choice.
    segments: Segments<&'static str>,
    /// Each pane's scrolling and the sidebar's ([`scroll::SIDEBAR`]): the
    /// wheel gliding, a flick coasting on.
    scrollers: [Scroller; 4],
    pointer: (f32, f32),
    /// Where a drag that may be dropped here is over the window.
    drop_hover: Option<(f32, f32)>,
    /// What the input method is composing for the focused field.
    preedit: String,
    /// The focused text field as last drawn.
    field: Option<RectF>,
    /// The text fields as last drawn, for the pointer and the arrows.
    fields: FieldViews,
    /// Where the panes' items lay in the last frame, for a band.
    places: Vec<Places>,
    waker: Waker,
    /// Answers of requests to the compositor ("Спросить"), off the event loop.
    errors: (Sender<String>, Receiver<String>),
    /// Picking for another app: where the answer goes.
    pick: Option<Session>,
    /// Quick Look's own window, while it is open ([`look`]).
    look: Option<look::Link>,
    /// One for each request the workers have not answered yet, so that
    /// what waits for the window's threads ([`nova_app::jobs`]) waits for
    /// them too: the model counts them, the workers know nothing of it.
    reads: Vec<Job>,
}

/// The round glass buttons: they light up while held and act when let go
/// over them. Everything else acts on press.
fn glass(action: &FileAction) -> bool {
    matches!(
        action,
        FileAction::Back | FileAction::Forward | FileAction::AskFolder | FileAction::CloseQuickLook | FileAction::CloseProps | FileAction::ActionMenu
            | FileAction::Overflow(_) | FileAction::SortMenu | FileAction::Answer(_) | FileAction::Clash(_)
            | FileAction::Pick(PickAction::Cancel | PickAction::Accept | PickAction::Replace(_) | PickAction::Filters | PickAction::NewFolder)
    )
}

/// The topmost of `hits` (topmost first) at `pos`.
fn under(hits: &[FileHit], pos: (f32, f32)) -> Option<&FileHit> {
    hits.iter().find(|h| h.contains(pos))
}

/// The key for the list (a text field takes keys as `nova_edit` has them).
fn file_key(k: &KeyEvent) -> Option<Key> {
    use nova_app::Key as K;
    Some(match k.key {
        K::Up => Key::Up,
        K::Down => Key::Down,
        K::Left => Key::Left,
        K::Right => Key::Right,
        K::Enter => Key::Enter,
        K::Backspace => Key::Backspace,
        K::Space => Key::Space,
        K::Tab => Key::Tab,
        K::Escape => Key::Escape,
        K::F(2) => Key::F2,
        K::F(5) => Key::F5,
        K::F(6) => Key::F6,
        K::Delete => Key::Delete,
        K::Home => Key::Home,
        K::End => Key::End,
        K::Char(c) => Key::Char(c),
        _ => return None,
    })
}

fn file_mods(m: Mods) -> nova_files::Mods {
    nova_files::Mods { cmd: m.cmd(), shift: m.shift, alt: m.alt }
}

impl FilesWindow {
    pub fn new(home: &Path, waker: Waker) -> Self {
        let app = FilesApp::with_waker(home, waker.clone());
        let mut w = Self { app, hits: Vec::new(), gesture: Gesture::default(), buttons: Buttons::default(), segments: Segments::default(), scrollers: scroll::keyed(), pointer: (0.0, 0.0), drop_hover: None, preedit: String::new(), field: None, fields: FieldViews::default(), places: Vec::new(), waker, errors: mpsc::channel(), pick: None, look: None, reads: Vec::new() };
        w.count_reads();
        w
    }

    /// [`Self::reads`] as many as the model's requests on their way: after
    /// whatever may have sent one (a draw asks for columns, sizes and
    /// previews) or taken an answer in.
    fn count_reads(&mut self) {
        let waker = &self.waker;
        self.reads.resize_with(self.app.reading(), || Job::start(waker));
    }

    pub fn set_view(&mut self, view: View) {
        self.app.set_view(view);
    }

    /// Show a folder, or a file selected in its folder.
    pub fn show(&mut self, path: &std::path::Path) {
        self.app.reveal(path);
    }

    /// What a click at `pos` hits: the pins' drop slots let it through.
    fn hit(&self, pos: (f32, f32)) -> Option<FileAction> {
        self.hits.iter().find(|h| h.contains(pos) && !matches!(h.action, FileAction::PinSlot(_))).map(|h| h.action.clone())
    }

    fn typing(&self) -> bool {
        self.app.focus().is_some()
    }

    /// Left button pressed.
    fn press(&mut self, cx: &mut Cx, pos: (f32, f32), clicks: u32, mods: nova_files::Mods) {
        let action = self.hit(pos);
        // A glass button goes in now and acts when let go ([`Self::button`]).
        if let Some(h) = under(&self.hits, pos).filter(|h| glass(&h.action)) {
            self.buttons.press(h.action.clone(), h.rect, pos);
        }
        // Only items and columns react to double clicks; anything else
        // takes the second press as a click of its own.
        let double = self.gesture.press(action.clone(), pos, clicks.is_multiple_of(2)).filter(|a| matches!(a, FileAction::Item { .. } | FileAction::Blank { .. } | FileAction::Column { .. }));
        let mut effect = None;
        let app = &mut self.app;
        // A click anywhere closes the menu; a click outside Quick Look or
        // «Свойства» closes them.
        let in_overlay = matches!(action, Some(FileAction::Field(Focus::Tag) | FileAction::PropsUntag(_))) || matches!(action, Some(FileAction::Menu(_) | FileAction::Nothing | FileAction::CloseQuickLook | FileAction::CloseProps | FileAction::Answer(_) | FileAction::Clash(_)) | Some(FileAction::Perm(_) | FileAction::PropsExec | FileAction::PropsRecursive(_) | FileAction::PropsSection(_) | FileAction::Programs | FileAction::Program(_) | FileAction::ProgramForAll));
        if !in_overlay {
            app.menu = None;
            app.quicklook &= app.look_apart;
            app.close_props();
        }
        if let Some(p) = app.picker.as_mut().filter(|_| !matches!(action, Some(FileAction::Pick(PickAction::Filters | PickAction::Filter(_)) | FileAction::Nothing))) {
            p.filter_menu = false;
        }
        // A press outside a field ends it: the search lets go of the keys,
        // a new name is saved.
        let field = match action {
            Some(FileAction::Field(which)) => Some(which),
            _ => None,
        };
        if field != Some(Focus::Search) {
            app.leave_search();
        }
        if field != Some(Focus::Rename) {
            app.commit_rename();
        }
        if field != Some(Focus::Tag) {
            app.leave_tag_field();
        }
        if field != Some(Focus::Name) {
            app.leave_name();
        }
        if field != Some(Focus::GoTo) {
            app.cancel_goto();
        }
        let is_double = double.is_some();
        let band = match action {
            Some(FileAction::Background { pane } | FileAction::Blank { pane, .. }) if self.may_band(pane) => Some(pane),
            _ => None,
        };
        let app = &mut self.app;
        match double.or(action) {
            Some(FileAction::Item { pane, index, path } | FileAction::Blank { pane, index, path }) if is_double => {
                if let Some(i) = app.panes[pane].locate(index, &path) {
                    effect = app.open(pane, i);
                }
            }
            Some(FileAction::Column { dir, name }) if is_double => effect = app.open_column(&dir, &name),
            // A pinned row may be dragged to a new place: it goes when let go, as in Finder.
            Some(FileAction::GoPath(p)) if app.pins().iter().any(|pin| pin.path == p) => {}
            Some(FileAction::GoPath(p)) => app.go(&p),
            Some(FileAction::GoPlace(pl)) => app.go_place(pl),
            Some(FileAction::Tag(name)) => app.go_place(nova_files::Place::Tags(vec![name])),
            Some(FileAction::SearchTag(name)) => app.search_tag(&name),
            Some(FileAction::DropSearchTag(name)) => app.drop_search_tag(&name),
            Some(FileAction::PropsUntag(name)) => app.remove_props_tag(&name),
            Some(FileAction::MakeXdgDirs) => app.create_xdg_dirs(),
            Some(FileAction::SetView(v)) => app.choose_view(v),
            Some(FileAction::ClearSearch) => app.clear_search(),
            Some(FileAction::Field(which)) => {
                if app.focus() != Some(which) && which == Focus::Search {
                    app.focus_search();
                }
                if which == Focus::Name {
                    app.focus_name();
                }
                if which == Focus::Tag && app.focus() != Some(Focus::Tag) {
                    app.start_tag_add();
                }
                let view = self.fields.get_mut(which);
                app.edit_field(|f| view.press(f, pos.0, clicks, mods.shift));
            }
            Some(FileAction::Item { pane, index, path }) => {
                // The row the item is in now: a listing may have arrived
                // since the frame was drawn. Gone: nothing to click.
                match app.panes[pane].locate(index, &path) {
                    // Finder: pressing on a selected item keeps the selection for dragging.
                    Some(i) if app.panes[pane].is_selected(i) && !mods.cmd && !mods.shift => {
                        app.active = if app.view == View::Dual { pane } else { 0 };
                        if app.panes[pane].selected_count() > 1 {
                            self.gesture.narrow = Some((pane, index, path));
                        }
                    }
                    Some(i) => app.click(pane, i, mods),
                    None => {}
                }
                app.pick_clicked();
            }
            Some(FileAction::Background { pane }) if band == Some(pane) => self.begin_band(pane, pos, mods, None),
            Some(FileAction::Blank { pane, index, path }) if band == Some(pane) => self.begin_band(pane, pos, mods, Some((index, path))),
            Some(FileAction::Blank { pane, index, path }) => {
                if let Some(i) = app.panes[pane].locate(index, &path) {
                    app.click(pane, i, mods);
                }
                app.pick_clicked();
            }
            Some(FileAction::Background { pane }) => app.click_empty(pane),
            Some(FileAction::Up { pane }) => {
                app.active = pane;
                app.up();
            }
            Some(FileAction::Crumb { pane, path }) => {
                if app.view == View::Dual {
                    app.active = pane;
                }
                app.go(&path);
            }
            Some(FileAction::Column { dir, name }) => app.column_click(&dir, &name),
            Some(FileAction::Menu(item)) => effect = app.menu_action(item),
            Some(FileAction::Pick(PickAction::Filter(i))) => app.set_pick_filter(i),
            Some(action @ (FileAction::SortBy(_) | FileAction::GoTo | FileAction::Perm(_) | FileAction::PropsExec | FileAction::PropsRecursive(_) | FileAction::Section(_) | FileAction::PropsSection(_) | FileAction::Programs | FileAction::Program(_) | FileAction::ProgramForAll)) => panels::press(app, &action),
            Some(FileAction::Back | FileAction::Forward | FileAction::AskFolder | FileAction::CloseQuickLook | FileAction::CloseProps | FileAction::ActionMenu | FileAction::Overflow(_) | FileAction::SortMenu | FileAction::Answer(_) | FileAction::Clash(_) | FileAction::Pick(_) | FileAction::Nothing | FileAction::Sidebar | FileAction::PropsBody | FileAction::PinSlot(_)) | None => {}
        }
        self.effect(cx, effect);
    }

    /// A glass button let go over: what it does.
    fn button(&mut self, cx: &mut Cx, action: FileAction) {
        let app = &mut self.app;
        let mut effect = None;
        match action {
            FileAction::Back => app.back(),
            FileAction::Forward => app.forward(),
            FileAction::AskFolder => effect = Some(app.ask_folder()),
            FileAction::CloseQuickLook => app.quicklook = false,
            FileAction::CloseProps => app.close_props(),
            FileAction::Answer(yes) => app.answer(yes),
            FileAction::Clash(Some(choice)) => app.answer_clash(choice),
            FileAction::Clash(None) => app.toggle_clash_all(),
            FileAction::ActionMenu => app.open_action_menu((self.pointer.0 - 24.0, self.pointer.1 + 24.0)),
            FileAction::SortMenu => app.open_sort_menu((self.pointer.0 - 24.0, self.pointer.1 + 24.0)),
            FileAction::Overflow(tucked) => app.open_overflow_menu((self.pointer.0 - 24.0, self.pointer.1 + 24.0), tucked),
            FileAction::Pick(action) => return self.pick_button(cx, action),
            _ => {}
        }
        self.effect(cx, effect);
    }

    /// Right button: the context menu for the item under the pointer.
    fn menu(&mut self, pos: (f32, f32)) {
        let hit = self.hit(pos);
        // Fields have no menu of their own yet: the typing goes on. A
        // picker changes no files: it has no menu.
        if matches!(hit, Some(FileAction::Field(_))) || self.pick.is_some() {
            return;
        }
        self.app.leave_search();
        self.app.commit_rename();
        let item = match hit {
            Some(FileAction::Item { pane, index, ref path } | FileAction::Blank { pane, index, ref path }) => self.app.panes[pane].locate(index, path).map(|i| (pane, i)),
            _ => None,
        };
        match (item, hit) {
            (Some((pane, index)), _) => self.app.open_menu(pane, index, pos),
            (None, Some(FileAction::Background { pane })) => self.app.open_folder_menu(pane, pos),
            (None, Some(FileAction::GoPath(path))) => match self.app.side_row_of(&path) {
                Some(row) => self.app.open_side_menu(row, pos),
                None => self.app.close_overlays(),
            },
            (None, Some(FileAction::Tag(name))) => self.app.open_tag_menu(&name, pos),
            (None, Some(FileAction::Menu(_) | FileAction::Nothing)) => {}
            _ => self.app.close_overlays(),
        }
    }

    /// Pointer moved while the button may be held: select in a field, or
    /// start or update a drag.
    fn motion(&mut self, cx: &mut Cx, pos: (f32, f32)) {
        let over = self.hit(pos);
        if panels::hover(&mut self.app, over.as_ref()) {
            cx.redraw();
        }
        if let Some(which) = self.app.focus() {
            let view = self.fields.get_mut(which);
            if self.app.edit_field(|f| view.drag_to(f, pos.0)) == Some(true) {
                cx.redraw();
                return;
            }
        }
        // A picker moves no files, nor pins.
        if self.pick.is_none() && self.side_drag(pos) {
            cx.redraw();
            return;
        }
        if self.gesture.drag.is_some() || self.band_moved(pos) {
            cx.redraw();
            return;
        }
        if self.pick.is_some() {
            return;
        }
        let Some((pane, index, path)) = self.gesture.drag_from(pos) else { return };
        let p = &self.app.panes[pane];
        if p.locate(index, &path).is_none() {
            return;
        }
        let paths = p.selected_paths();
        let Some(first) = p.selected().next() else { return };
        let drag = Drag { label: first.name.clone(), icon_dir: first.is_dir(), paths, carried: false, side: false };
        // Out to other apps and back here alike: the desktop carries it.
        cx.start_drag(drag.files());
        self.gesture.drag = Some(drag);
        self.gesture.narrow = None;
        cx.redraw();
    }

    /// Left button released anywhere: the press ends, and a dragged
    /// selection the desktop did not carry is dropped where the pointer is.
    fn release(&mut self, cx: &mut Cx, pos: (f32, f32), mods: Mods) {
        if self.end_band() {
            cx.redraw();
        }
        let narrow = self.gesture.narrow.take();
        // A pinned row clicked, not dragged: it goes there now.
        let side = self.gesture.side_click().filter(|p| self.app.pins().iter().any(|pin| pin.path == *p));
        if let Some(path) = side.filter(|p| matches!(self.hit(pos), Some(FileAction::GoPath(over)) if over == *p)) {
            self.app.go(&path);
            cx.redraw();
        }
        let Some(drag) = self.gesture.release() else {
            if let Some((pane, index, path)) = narrow {
                if let Some(i) = self.app.panes[pane].locate(index, &path) {
                    self.app.click(pane, i, nova_files::Mods::default());
                    cx.redraw();
                }
            }
            return;
        };
        cx.redraw();
        if drag.side {
            return self.drop_side(&drag, pos);
        }
        // Alt or Ctrl held: copy (prototype), otherwise move.
        self.drop_files(&drag.paths, pos, mods.alt || mods.ctrl, true);
    }

    /// A key while field `which` has the keys, as `nova_edit` takes it on
    /// the field's line as last drawn.
    fn field_key(&mut self, cx: &mut Cx, k: &KeyEvent, which: Focus) {
        let Some((key, mods)) = nova_app::edit_key(k) else { return };
        let Some(field) = self.app.field(which) else { return };
        let layout = self.fields.get(which).layout(field);
        let effect = self.app.field_key(key, mods, &layout);
        self.effect(cx, effect);
        cx.redraw();
    }
}

impl App for FilesWindow {
    fn title(&self) -> String {
        // A picker is called what the asking app called it.
        match self.app.picker.as_ref().map(|p| p.title.as_str()).filter(|t| !t.is_empty()) {
            Some(title) => title.to_owned(),
            None => self.app.title(),
        }
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        self.look_sync();
        let drawn = &self.hits;
        self.buttons.frame(look.now, look.motion, |a| drawn.iter().any(|h| h.action == *a));
        let pressed = self.buttons.view();
        let mut plates = self.segments.frame(look.now, look.motion);
        self.scroll_frame(look);
        self.band_frame(look);
        let wanted = self.band_scroll();
        self.app.set_scale(look.scale);
        let Body { prims, mut hits, field, places, scrolled } = ui::files_body(&mut self.app, &mut self.fields, look.size, look.strip, look.theme, look.mode, &self.preedit, &pressed, &mut plates, m);
        self.places = places;
        if let Some(wanted) = wanted {
            self.band_laid(wanted);
        }
        self.segments.drawn(plates);
        self.scroll_laid();
        self.scroll_hint(out.len() as u32, &scrolled);
        hits.reverse();
        self.hits = hits;
        self.field = field;
        out.extend(prims);
        self.draw_band(look, out);
        self.draw_drag(look.theme, out);
        self.count_reads();
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Press { pos, button: Button::Left, clicks, mods } => {
                self.press(cx, pos, clicks, file_mods(mods));
                cx.redraw();
            }
            Event::Press { pos, button: Button::Right, .. } => {
                self.menu(pos);
                cx.redraw();
            }
            Event::Press { .. } => {}
            Event::Release { pos, button: Button::Left, mods } => {
                self.fields.release();
                let over = self.hit(pos);
                if let Some(action) = self.buttons.release(over.as_ref()) {
                    self.button(cx, action);
                }
                if self.buttons.moving() {
                    cx.redraw();
                }
                self.release(cx, pos, mods);
            }
            Event::Release { .. } => {}
            Event::Motion { pos, .. } => {
                self.pointer = pos;
                if self.buttons.follow(under(&self.hits, pos).map(|h| (&h.action, h.rect)), pos) {
                    cx.redraw();
                }
                self.motion(cx, pos);
            }
            Event::Leave => {}
            Event::Scroll { pos, dy, source, time, stop, .. } => {
                self.scroll(pos, dy, source, time, stop);
                cx.redraw();
            }
            Event::Key(k) => {
                if self.pick_key(cx, &k) {
                    cx.redraw();
                } else if let Some(which) = self.app.focus() {
                    self.field_key(cx, &k, which);
                } else if let Some(key) = file_key(&k) {
                    let effect = self.app.key(key, file_mods(k.mods));
                    self.effect(cx, effect);
                    cx.redraw();
                }
            }
            // Dictation and pastes go to the field with the keys.
            Event::Text(text) | Event::Paste(text) => {
                if self.typing() {
                    self.app.insert(&text);
                    cx.redraw();
                }
            }
            Event::Preedit(text) => {
                if text != self.preedit {
                    self.preedit = text;
                    cx.redraw();
                }
            }
            Event::Focus(_) => {}
            Event::LaunchFailed(err) => {
                self.app.toast(format!("Не удалось открыть: {err}"));
                cx.redraw();
            }
        }
        // Hand the window's requests to the workers right away.
        if self.app.pump() {
            cx.redraw();
        }
        self.count_reads();
    }

    fn wake(&mut self, cx: &mut Cx) {
        while let Ok(text) = self.errors.1.try_recv() {
            self.app.toast(text);
            cx.redraw();
        }
        if self.app.pump() {
            cx.redraw();
        }
        self.look_answers(cx);
        self.count_reads();
    }

    fn redraw_at(&self) -> Option<Instant> {
        let now = Instant::now();
        // A slow folder says it is being read; a toast goes away.
        let slow = self.app.panes.iter().filter_map(|p| p.loading).map(|since| since + SLOW_LOADING).filter(|&at| at > now).min();
        [self.app.toast_ends(), slow].into_iter().flatten().min()
    }

    fn text_field(&self) -> Option<RectF> {
        self.field.filter(|_| self.typing())
    }

    fn moves_window(&self, pos: (f32, f32)) -> bool {
        self.strip_moves(pos)
    }

    fn animating(&self) -> bool {
        self.buttons.moving() || self.segments.moving() || self.scrolling() || self.band_rolling()
    }

    fn busy(&self) -> bool {
        self.app.busy()
    }

    fn pasted(&mut self, cx: &mut Cx, pasted: Pasted) {
        self.pasted_any(cx, pasted);
    }

    fn closing(&mut self, _: &mut Cx) {
        // Closed without an answer: the app hears it was cancelled.
        self.pick_closing();
        self.look = None;
        // A copy still running finishes without the window, and without
        // anyone to ask about a taken name.
        self.app.unattended();
    }

    fn drag_out(&mut self, cx: &mut Cx, out: DragOut) {
        self.dragged_out(cx, out);
    }

    fn accepts_drop(&self, kind: PasteKind) -> bool {
        self.takes_drop(kind)
    }

    fn drag_over(&mut self, cx: &mut Cx, over: DragOver) {
        self.drop_over(cx, over);
    }

    fn dropped(&mut self, cx: &mut Cx, pos: (f32, f32), what: Pasted) {
        self.dropped_files(cx, pos, what);
    }

    fn access(&self, drawn: &[Prim]) -> Vec<nova_app::access::Node> {
        self.access_nodes(drawn)
    }

    fn access_act(&mut self, cx: &mut Cx, node: &nova_app::access::Node, act: &nova_app::access::Act) -> bool {
        self.access_do(cx, node, act)
    }

    fn remote(&mut self, cx: &mut Cx, args: Vec<String>) {
        let (view, max) = view_of(&args);
        if let Some(path) = folder_of(&args) {
            self.app.reveal(&path);
        }
        if let Some(view) = view {
            self.app.set_view(view);
        }
        if max {
            cx.maximize();
        }
        cx.redraw();
    }
}

#[cfg(test)]
mod tests {
    mod reveal;

    use super::*;
    use nova_app::{Mode, Request, Theme};
    use nova_paint::TextStyle;
    use std::{fs, path::PathBuf, sync::Arc};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    const SIZE: (f32, f32) = (1018.0, 604.0);

    /// A window over a home folder with a folder, a picture and a text file.
    fn window(name: &str) -> (FilesWindow, PathBuf, Theme) {
        let home = std::env::temp_dir().join(format!("nova-files-win-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("projects")).unwrap();
        fs::write(home.join("photo.png"), "png").unwrap();
        fs::write(home.join("notes.md"), "# notes").unwrap();
        let mut w = FilesWindow::new(&home, Arc::new(|| {}));
        w.app.wait_idle();
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        (w, home, theme)
    }

    fn draw(w: &mut FilesWindow, theme: &Theme) -> Vec<Prim> {
        let look = Look { size: SIZE, theme, mode: Mode::Light, focused: true, scale: 1.0, now: std::time::Instant::now(), motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    /// Centre of the topmost region doing `what`.
    fn spot(w: &FilesWindow, what: impl Fn(&FileAction) -> bool) -> (f32, f32) {
        let h = w.hits.iter().find(|h| what(&h.action)).expect("drawn");
        (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0)
    }

    fn item(name: &'static str) -> impl Fn(&FileAction) -> bool {
        move |a| matches!(a, FileAction::Item { path, .. } if path.file_name().is_some_and(|n| n == name))
    }

    fn press(w: &mut FilesWindow, pos: (f32, f32), button: Button, clicks: u32) -> Cx {
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos, button, clicks, mods: Mods::default() });
        w.event(&mut cx, Event::Release { pos, button, mods: Mods::default() });
        cx
    }

    #[test]
    fn a_double_click_opens_a_folder() {
        let (mut w, home, theme) = window("open");
        draw(&mut w, &theme);
        let at = spot(&w, item("projects"));
        let cx = press(&mut w, at, Button::Left, 1);
        assert!(cx.redraws());
        assert_eq!(w.app.pane().cwd, home, "one click selects");
        press(&mut w, at, Button::Left, 2);
        assert_eq!(w.app.pane().cwd, home.join("projects"), "two open");
        assert_eq!(w.title(), "projects");
        fs::remove_dir_all(home).unwrap();
    }

    /// The plate of the glass button drawn at `at`, if it grew.
    fn grown(prims: &[Prim], tag: &str) -> Option<(f32, (f32, f32))> {
        prims.iter().find_map(|p| match p {
            Prim::Plate { id, style, .. } if id.starts_with(&format!("f-{tag}-")) && style.grow > 1.0 => Some((style.grow, style.spot_at)),
            _ => None,
        })
    }

    #[test]
    fn back_goes_in_where_pressed_and_acts_when_let_go_over_it() {
        let (mut w, home, theme) = window("back");
        draw(&mut w, &theme);
        let at = spot(&w, item("projects"));
        press(&mut w, at, Button::Left, 1);
        press(&mut w, at, Button::Left, 2);
        draw(&mut w, &theme);
        assert_eq!(w.app.pane().cwd, home.join("projects"));
        let back = w.hits.iter().find(|h| h.action == FileAction::Back).map(|h| h.rect).expect("back is live");
        let on = (back.x + back.w * 0.25, back.y + back.h * 0.75);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: on, button: Button::Left, clicks: 1, mods: Mods::default() });
        assert!(cx.redraws() && w.animating(), "the press shows at once");
        assert_eq!(w.app.pane().cwd, home.join("projects"), "nothing happens on press");
        std::thread::sleep(std::time::Duration::from_millis(40));
        let prims = draw(&mut w, &theme);
        assert!(grown(&prims, "nav").is_some_and(|(_, at)| at == (0.25, 0.75)), "lit from where it was touched");
        // Off the button it lets go; let go there, nothing happens.
        w.event(&mut cx, Event::Motion { pos: (back.x - 30.0, back.y + 200.0), mods: Mods::default() });
        w.event(&mut cx, Event::Release { pos: (back.x - 30.0, back.y + 200.0), button: Button::Left, mods: Mods::default() });
        assert_eq!(w.app.pane().cwd, home.join("projects"), "let go elsewhere");
        // Pressed and let go over it, it goes back.
        let cx = press(&mut w, on, Button::Left, 1);
        assert!(cx.redraws());
        assert_eq!(w.app.pane().cwd, home, "let go over it");
        // It springs back with the frames, then nothing moves.
        let t0 = std::time::Instant::now();
        let look = |ms: u64| Look { size: SIZE, theme: &theme, mode: Mode::Light, focused: true, scale: 1.0, now: t0 + std::time::Duration::from_millis(ms), motion: true, strip: None };
        let mut t = 0;
        while { w.draw(&look(t), &mut Mono, &mut Vec::new()); w.animating() } {
            t += 16;
            assert!(t < 3000, "it settles");
        }
        assert!(grown(&draw(&mut w, &theme), "nav").is_none(), "at rest");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_save_dialogs_new_folder_button_makes_one_when_let_go() {
        let (mut w, home, theme) = window("pick-new");
        w.app.start_picking(nova_files::Picker { mode: nova_files::PickMode::Save, ..Default::default() }, Some("report.txt"));
        draw(&mut w, &theme);
        let at = spot(&w, |a| *a == FileAction::Pick(PickAction::NewFolder));
        press(&mut w, at, Button::Left, 1);
        w.app.wait_idle();
        let dirs = fs::read_dir(&home).unwrap().filter_map(Result::ok).filter(|e| e.path().is_dir()).count();
        assert_eq!(dirs, 2, "a new folder beside projects");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_pinned_folder_goes_when_let_go_so_it_can_be_dragged_instead() {
        let (mut w, home, theme) = window("pin-click");
        fs::create_dir_all(home.join("Счета")).unwrap();
        w.app.reload();
        w.app.wait_idle();
        w.app.pin_paths(&[home.join("Счета")], None);
        draw(&mut w, &theme);
        let at = spot(&w, |a| *a == FileAction::GoPath(home.join("Счета")));
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: at, button: Button::Left, clicks: 1, mods: Mods::default() });
        assert_eq!(w.app.pane().cwd, home, "nothing on press");
        w.event(&mut cx, Event::Release { pos: at, button: Button::Left, mods: Mods::default() });
        assert_eq!(w.app.pane().cwd, home.join("Счета"), "let go over it, it goes");
        w.app.wait_idle();
        fs::remove_dir_all(home).unwrap();
    }

    /// Where the views' plate lies.
    fn views_plate(prims: &[Prim]) -> RectF {
        let plate = prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id.starts_with("f-view-on-") && !id.ends_with("-from") => Some(*rect),
            _ => None,
        });
        plate.expect("the views' plate")
    }

    #[test]
    fn the_views_plate_slides_to_a_new_view_then_nothing_ticks() {
        let (mut w, home, theme) = window("views");
        let t0 = std::time::Instant::now();
        let frame = |w: &mut FilesWindow, ms: u64| {
            let look = Look { size: SIZE, theme: &theme, mode: Mode::Light, focused: true, scale: 1.0, now: t0 + std::time::Duration::from_millis(ms), motion: true, strip: None };
            let mut out = Vec::new();
            w.draw(&look, &mut Mono, &mut out);
            views_plate(&out)
        };
        let icons = frame(&mut w, 0);
        assert!(!w.animating(), "at rest nothing ticks");
        let seg = |w: &FilesWindow, v: View| w.hits.iter().find(|h| h.action == FileAction::SetView(v)).map(|h| h.rect).unwrap();
        let (from, to) = (seg(&w, View::Icons), seg(&w, View::Dual));
        assert_eq!(icons, from, "over the icons' segment");
        let cx = press(&mut w, (to.x + to.w / 2.0, to.y + to.h / 2.0), Button::Left, 1);
        assert!(cx.redraws() && w.app.view == View::Dual);
        assert_eq!(frame(&mut w, 100), from, "the frame showing the new view still has it over the old one");
        assert!(w.animating(), "it set off: the next frame comes");
        let mid = frame(&mut w, 160);
        let middle = mid.x + mid.w / 2.0;
        assert!(middle > from.x + from.w && middle < to.x && mid.w > from.w, "on its way and stretched: {mid:?}");
        let mut t = 160;
        while w.animating() {
            t += 16;
            assert!(t < 2000, "it comes to rest");
            frame(&mut w, t);
        }
        assert_eq!(frame(&mut w, t + 16), to, "then it lies over the dual view's segment");
        assert!(!w.animating());
        drop(w);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn files_open_in_their_app_or_the_editor() {
        let (mut w, home, theme) = window("launch");
        draw(&mut w, &theme);
        let at = spot(&w, item("photo.png"));
        press(&mut w, at, Button::Left, 1);
        let cx = press(&mut w, at, Button::Left, 2);
        assert_eq!(cx.requests(), [Request::Launch(nova_launch::open_argv(&home.join("photo.png")))]);
        let at = spot(&w, item("notes.md"));
        press(&mut w, at, Button::Left, 1);
        let cx = press(&mut w, at, Button::Left, 2);
        // A text goes the same way: nova-open picks the editor, or the program chosen for it.
        assert_eq!(cx.requests(), [Request::Launch(nova_launch::open_argv(&home.join("notes.md")))]);
        // A launch that fails says so in the window.
        let mut cx = Cx::default();
        w.event(&mut cx, Event::LaunchFailed("нет xdg-open".into()));
        assert_eq!(w.app.current_toast(), Some("Не удалось открыть: нет xdg-open"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_context_menu_copies_the_path() {
        let (mut w, home, theme) = window("menu");
        draw(&mut w, &theme);
        let at = spot(&w, item("photo.png"));
        press(&mut w, at, Button::Right, 1);
        assert!(w.app.menu.is_some());
        draw(&mut w, &theme);
        let at = spot(&w, |a| *a == FileAction::Menu(nova_files::MenuItem::CopyPath));
        let cx = press(&mut w, at, Button::Left, 1);
        assert_eq!(cx.requests(), [Request::Copy(home.join("photo.png").to_string_lossy().into_owned())]);
        assert!(w.app.menu.is_none());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn dropping_a_file_on_a_folder_moves_it() {
        let (mut w, home, theme) = window("drag");
        draw(&mut w, &theme);
        let from = spot(&w, item("photo.png"));
        let to = spot(&w, item("projects"));
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: from, button: Button::Left, clicks: 1, mods: Mods::default() });
        w.event(&mut cx, Event::Motion { pos: (from.0 + 30.0, from.1), mods: Default::default() });
        assert!(w.gesture.drag.is_some(), "far enough: a drag");
        let ghost = draw(&mut w, &theme);
        assert!(ghost.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "drag-ghost")), "the ghost is in the window");
        w.event(&mut cx, Event::Motion { pos: to, mods: Default::default() });
        w.event(&mut cx, Event::Release { pos: to, button: Button::Left, mods: Mods::default() });
        w.app.wait_idle();
        assert!(home.join("projects/photo.png").exists() && !home.join("photo.png").exists());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn dropping_files_on_the_sidebar_trash_trashes_them_but_never_another_apps() {
        let (mut w, home, theme) = window("droptrash");
        let name = format!("drop-to-trash-{}.txt", std::process::id());
        fs::write(home.join(&name), "x").unwrap();
        w.app.reload();
        w.app.wait_idle();
        draw(&mut w, &theme);
        let trash = spot(&w, |a| *a == FileAction::GoPlace(nova_files::Place::Trash));
        // Another app's file let go over «Корзина»: nothing happens to it.
        let mut cx = Cx::default();
        w.dropped(&mut cx, trash, Pasted::Files { paths: vec![home.join("notes.md")], cut: false });
        w.app.wait_idle();
        assert!(home.join("notes.md").exists(), "another app's drop never trashes");
        let from = spot(&w, |a| matches!(a, FileAction::Item { path, .. } if path.file_name().is_some_and(|n| n == name.as_str())));
        w.event(&mut cx, Event::Press { pos: from, button: Button::Left, clicks: 1, mods: Mods::default() });
        w.event(&mut cx, Event::Motion { pos: (from.0 + 30.0, from.1), mods: Default::default() });
        w.drag_out(&mut cx, DragOut::Started);
        w.drag_over(&mut cx, DragOver::Enter { pos: trash, kind: PasteKind::Files });
        assert!(draw(&mut w, &theme).iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "drop-in")), "«Корзина» lights up under the drag");
        w.drag_out(&mut cx, DragOut::Here { pos: trash, mods: Mods::default() });
        w.app.wait_idle();
        assert!(!home.join(&name).exists(), "the window's own file went to the trash");
        if let Some(t) = nova_files::ops::trash_dir() {
            let _ = fs::remove_file(t.join("files").join(&name));
            let _ = fs::remove_file(t.join("info").join(format!("{name}.trashinfo")));
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_carried_drag_goes_out_to_other_apps_or_lands_here() {
        let (mut w, home, theme) = window("carried");
        draw(&mut w, &theme);
        let from = spot(&w, item("photo.png"));
        let to = spot(&w, item("projects"));
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: from, button: Button::Left, clicks: 1, mods: Mods::default() });
        w.event(&mut cx, Event::Motion { pos: (from.0 + 30.0, from.1), mods: Default::default() });
        let asked = cx.requests().iter().find_map(|r| match r {
            Request::Drag(d) => Some(d.paths.clone()),
            _ => None,
        });
        assert_eq!(asked, Some(vec![home.join("photo.png")]), "the desktop is asked to carry the file");
        w.drag_out(&mut cx, DragOut::Started);
        let prims = draw(&mut w, &theme);
        assert!(!prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "drag-ghost")), "its picture is the desktop's now");
        w.drag_over(&mut cx, DragOver::Enter { pos: to, kind: PasteKind::Files });
        let prims = draw(&mut w, &theme);
        assert!(prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "drop-in")), "the folder under it lights up");
        let alt = Mods { alt: true, ..Mods::default() };
        w.drag_out(&mut cx, DragOut::Here { pos: to, mods: alt });
        w.app.wait_idle();
        assert!(home.join("projects/photo.png").exists() && home.join("photo.png").exists(), "Alt copies");
        assert!(w.gesture.drag.is_none() && !draw(&mut w, &theme).iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "drop-in")), "and the drag is over");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_drag_another_app_took_leaves_the_files_be() {
        let (mut w, home, theme) = window("taken");
        draw(&mut w, &theme);
        let from = spot(&w, item("notes.md"));
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: from, button: Button::Left, clicks: 1, mods: Mods::default() });
        w.event(&mut cx, Event::Motion { pos: (from.0 + 30.0, from.1), mods: Default::default() });
        w.drag_out(&mut cx, DragOut::Started);
        w.drag_out(&mut cx, DragOut::Taken);
        assert!(w.gesture.drag.is_none(), "the drag is over");
        // The next press and release drop nothing anywhere.
        let to = spot(&w, item("projects"));
        press(&mut w, to, Button::Left, 1);
        w.app.wait_idle();
        assert!(home.join("notes.md").exists() && !home.join("projects/notes.md").exists());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn files_other_apps_drop_are_copied_where_they_land() {
        let (mut w, home, theme) = window("dropin");
        draw(&mut w, &theme);
        let outside = home.with_extension("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("from chat.jpg"), "jpg").unwrap();
        assert!(w.accepts_drop(PasteKind::Files) && !w.accepts_drop(PasteKind::Text) && !w.accepts_drop(PasteKind::Image));
        let mut cx = Cx::default();
        w.dropped(&mut cx, spot(&w, item("projects")), Pasted::Files { paths: vec![outside.join("from chat.jpg")], cut: false });
        w.app.wait_idle();
        assert!(home.join("projects/from chat.jpg").exists() && outside.join("from chat.jpg").exists(), "copied into the folder, never moved");
        // Let go on a file: it lands in the folder shown.
        w.dropped(&mut cx, spot(&w, item("notes.md")), Pasted::Files { paths: vec![outside.join("from chat.jpg")], cut: false });
        w.app.wait_idle();
        assert!(home.join("from chat.jpg").exists());
        fs::remove_dir_all(home).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn the_search_fields_cross_ends_the_search() {
        let (mut w, home, theme) = window("cross");
        w.app.focus_search();
        w.app.set_query("setup");
        draw(&mut w, &theme);
        let at = spot(&w, |a| *a == FileAction::ClearSearch);
        assert_eq!(w.hit(at), Some(FileAction::ClearSearch), "the ✕ is over the field");
        press(&mut w, at, Button::Left, 1);
        assert!(w.app.query().is_empty() && w.app.focus().is_none());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn dictation_types_into_the_search_field() {
        let (mut w, home, theme) = window("text");
        draw(&mut w, &theme);
        assert!(w.text_field().is_none(), "no field has focus");
        let at = spot(&w, |a| *a == FileAction::Field(Focus::Search));
        press(&mut w, at, Button::Left, 1);
        draw(&mut w, &theme);
        assert!(w.text_field().is_some(), "text input is on for the search field");
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Preedit("pho".into()));
        let prims = draw(&mut w, &theme);
        assert!(prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "pho")), "the preedit shows");
        w.event(&mut cx, Event::Preedit(String::new()));
        w.event(&mut cx, Event::Text("photo".into()));
        assert_eq!(w.app.query().text(), "photo");
        let space = KeyEvent { key: nova_app::Key::Space, mods: Mods::default(), text: Some(" ".into()), repeat: false };
        w.event(&mut cx, Event::Key(space));
        assert_eq!(w.app.query().text(), "photo ", "Space types in the field");
        let esc = KeyEvent { key: nova_app::Key::Escape, mods: Mods::default(), text: None, repeat: false };
        w.event(&mut cx, Event::Key(esc));
        assert!(w.text_field().is_none());
        fs::remove_dir_all(home).unwrap();
    }

    const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };
    const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false, logo: false };

    fn key(w: &mut FilesWindow, key: nova_app::Key, mods: Mods) -> Cx {
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Key(KeyEvent { key, mods, text: None, repeat: false }));
        cx
    }

    fn type_keys(w: &mut FilesWindow, text: &str) {
        for c in text.chars() {
            key(w, nova_app::Key::Char(c), Mods::default());
        }
    }

    /// Where field `which` was drawn.
    fn field_rect(w: &FilesWindow, which: Focus) -> RectF {
        w.hits.iter().find(|h| h.action == FileAction::Field(which)).expect("the field is drawn").rect
    }

    #[test]
    fn the_search_field_selects_with_the_pointer() {
        let (mut w, home, theme) = window("searchmouse");
        draw(&mut w, &theme);
        let r = field_rect(&w, Focus::Search);
        press(&mut w, (r.x + r.w / 2.0, r.y + r.h / 2.0), Button::Left, 1);
        type_keys(&mut w, "photo");
        assert_eq!((w.app.query().text(), w.app.pane().len()), ("photo", 1), "the list follows the query");
        draw(&mut w, &theme);
        // The text starts 30 px into the field.
        let (x, y) = (r.x + 30.0, r.y + r.h / 2.0);
        press(&mut w, (x + 2.0, y), Button::Left, 1);
        press(&mut w, (x + 2.0, y), Button::Left, 2);
        assert_eq!(w.app.query().selected(), Some("photo"), "a double click picks the word");
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: (x, y), button: Button::Left, clicks: 1, mods: Mods::default() });
        assert_eq!((w.app.query().caret(), w.app.query().selected()), (0, None), "a click puts the caret");
        w.event(&mut cx, Event::Motion { pos: (x + 1000.0, y), mods: Mods::default() });
        w.event(&mut cx, Event::Release { pos: (x + 1000.0, y), button: Button::Left, mods: Mods::default() });
        assert!(cx.redraws() && w.gesture.drag.is_none(), "a drag in the field selects, it drags no files");
        assert_eq!(w.app.query().selected(), Some("photo"));
        key(&mut w, nova_app::Key::Left, Mods::default());
        key(&mut w, nova_app::Key::Right, SHIFT);
        key(&mut w, nova_app::Key::Right, SHIFT);
        assert_eq!(w.app.query().selected(), Some("ph"), "⇧→");
        let cx = key(&mut w, nova_app::Key::Char('c'), CTRL);
        assert_eq!(cx.requests(), [Request::Copy("ph".into())], "⌘C");
        let cx = key(&mut w, nova_app::Key::Char('x'), CTRL);
        assert_eq!((cx.requests(), w.app.query().text()), (&[Request::Copy("ph".into())][..], "oto"), "⌘X");
        let cx = key(&mut w, nova_app::Key::Char('v'), CTRL);
        assert_eq!(cx.requests(), [Request::Paste], "⌘V reads the clipboard");
        w.event(&mut Cx::default(), Event::Paste("ph".into()));
        assert_eq!(w.app.query().text(), "photo");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn cmd_a_is_the_fields_while_it_has_the_keys() {
        let (mut w, home, theme) = window("selectall");
        w.app.set_query("o");
        draw(&mut w, &theme);
        let at = spot(&w, item("photo.png"));
        press(&mut w, at, Button::Left, 1);
        let r = field_rect(&w, Focus::Search);
        press(&mut w, (r.x + r.w / 2.0, r.y + r.h / 2.0), Button::Left, 1);
        key(&mut w, nova_app::Key::Char('a'), CTRL);
        assert_eq!(w.app.query().selected(), Some("o"), "⌘A in the field selects its text");
        assert_eq!(w.app.pane().selected_count(), 1, "not the files");
        key(&mut w, nova_app::Key::Backspace, CTRL);
        key(&mut w, nova_app::Key::Backspace, Mods { shift: true, ..CTRL });
        assert!(!w.app.busy() && home.join("photo.png").exists(), "⌘⌫ in the field trashes nothing");
        key(&mut w, nova_app::Key::Escape, Mods::default());
        key(&mut w, nova_app::Key::Char('ф'), CTRL);
        assert_eq!(w.app.pane().selected_count(), 3, "outside a field ⌘A selects every file");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_new_name_is_typed_and_selected_in_place() {
        let (mut w, home, theme) = window("rename");
        w.app.set_view(View::List);
        draw(&mut w, &theme);
        let at = spot(&w, item("photo.png"));
        press(&mut w, at, Button::Left, 1);
        key(&mut w, nova_app::Key::Enter, Mods::default());
        assert_eq!(w.app.rename().and_then(|f| f.selected()), Some("photo"), "the name without its extension");
        type_keys(&mut w, "pic");
        draw(&mut w, &theme);
        let r = field_rect(&w, Focus::Rename);
        assert_eq!(w.text_field(), Some(r), "the input method knows where the name is typed");
        let at = (r.x + 7.0 + 2.0, r.y + r.h / 2.0);
        press(&mut w, at, Button::Left, 1);
        assert_eq!((w.app.rename().map(|f| f.caret()), w.app.rename().and_then(|f| f.selected())), (Some(0), None), "a click puts the caret");
        press(&mut w, at, Button::Left, 2);
        assert_eq!(w.app.rename().and_then(|f| f.selected()), Some("pic"), "a double click picks a word of the name");
        type_keys(&mut w, "image");
        // A click elsewhere saves the name.
        let at = spot(&w, item("notes.md"));
        press(&mut w, at, Button::Left, 1);
        w.app.wait_idle();
        assert!(home.join("image.png").exists() && !home.join("photo.png").exists());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn panels_stay_inside_the_window() {
        let (mut w, home, theme) = window("panels");
        draw(&mut w, &theme);
        let at = spot(&w, item("notes.md"));
        press(&mut w, at, Button::Left, 1);
        let space = KeyEvent { key: nova_app::Key::Space, mods: Mods::default(), text: Some(" ".into()), repeat: false };
        w.event(&mut Cx::default(), Event::Key(space));
        assert!(w.app.quicklook);
        w.app.toast("Скопировано");
        let inside = |prims: &[Prim], tag: &str| {
            let r = prims.iter().find_map(|p| match p {
                Prim::Plate { id, rect, .. } if id == tag => Some(*rect),
                _ => None,
            });
            let r = r.unwrap_or_else(|| panic!("{tag} is drawn"));
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= SIZE.0 && r.y + r.h <= SIZE.1, "{tag} {r:?}");
        };
        let prims = draw(&mut w, &theme);
        inside(&prims, "f-ql");
        inside(&prims, "f-toast");
        // The menu opens at the pointer, kept inside near the corner.
        w.app.open_menu(0, 0, (SIZE.0 - 5.0, SIZE.1 - 5.0));
        let prims = draw(&mut w, &theme);
        inside(&prims, "f-fctx");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_second_launch_switches_the_view() {
        let (mut w, home, _) = window("remote");
        let mut cx = Cx::default();
        w.remote(&mut cx, vec!["--view".into(), "cols,max".into()]);
        assert_eq!(w.app.view, View::Columns);
        assert_eq!(cx.requests(), [Request::Maximize]);
        fs::remove_dir_all(home).unwrap();
    }


    #[test]
    fn list_keys() {
        let space = KeyEvent { key: nova_app::Key::Space, mods: Mods::default(), text: Some(" ".into()), repeat: false };
        assert_eq!(file_key(&space), Some(Key::Space), "Quick Look; in a field Space types");
        let f5 = KeyEvent { key: nova_app::Key::F(5), ..space.clone() };
        assert_eq!(file_key(&f5), Some(Key::F5));
        let other = KeyEvent { key: nova_app::Key::Other, ..space };
        assert_eq!(file_key(&other), None);
    }

    #[test]
    fn the_empty_space_creates_and_the_clipboard_carries_files() {
        let (mut w, home, theme) = window("create");
        draw(&mut w, &theme);
        let empty = spot(&w, |a| matches!(a, FileAction::Background { .. }));
        press(&mut w, empty, Button::Right, 1);
        draw(&mut w, &theme);
        let create = spot(&w, |a| *a == FileAction::Menu(nova_files::MenuItem::Sub(nova_files::Sub::New)));
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Motion { pos: create, mods: Mods::default() });
        draw(&mut w, &theme);
        let new = spot(&w, |a| *a == FileAction::Menu(nova_files::MenuItem::NewFolder));
        press(&mut w, new, Button::Left, 1);
        w.app.wait_idle();
        assert!(home.join("Новая папка").is_dir());
        assert_eq!(w.app.focus(), Some(Focus::Rename), "the new name is typed right away");
        w.app.cancel_rename();
        draw(&mut w, &theme);
        let notes = spot(&w, item("notes.md"));
        press(&mut w, notes, Button::Left, 1);
        let mut cx = Cx::default();
        let cmd = Mods { ctrl: true, ..Mods::default() };
        w.event(&mut cx, Event::Key(KeyEvent { key: nova_app::Key::Char('c'), mods: cmd, text: None, repeat: false }));
        assert_eq!(cx.requests(), [Request::CopyFiles { paths: vec![home.join("notes.md")], cut: false }]);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Key(KeyEvent { key: nova_app::Key::Char('v'), mods: cmd, text: None, repeat: false }));
        assert_eq!(cx.requests(), [Request::PasteAny]);
        w.pasted(&mut cx, nova_app::Pasted::Files { paths: vec![home.join("notes.md")], cut: false });
        w.app.wait_idle();
        assert!(home.join("notes копия.md").exists(), "pasted where it came from: a copy");
        draw(&mut w, &theme);
        assert!(w.accepts_drop(nova_app::PasteKind::Files));
        let folder = spot(&w, item("projects"));
        w.dropped(&mut cx, folder, nova_app::Pasted::Files { paths: vec![home.join("photo.png")], cut: false });
        w.app.wait_idle();
        assert!(home.join("projects/photo.png").exists() && home.join("photo.png").exists(), "dropped from outside: copied into the folder");
        fs::remove_dir_all(home).unwrap();
    }
}

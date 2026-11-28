// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The editor's window as `nova_app` sees it: its tabs and what is going
//! on around them — files on their way from and to the disk, the
//! highlighter, the file chooser, the question about unsaved changes —
//! turned into frames and back from input.
//!
//! Opening, saving and closing are `files`, the questions before
//! something is lost `ask`, files changed on the disk by others `outside`,
//! the keys `keys`, the pointer `pointer`, the find bar's keys and buttons
//! `bar`, what screen readers and agents see `access`, texts not saved yet
//! kept for a next editor `keep`.

mod access;
mod ask;
mod bar;
mod files;
mod alarm;
mod keep;
mod keys;
mod outside;
mod pointer;

use crate::chooser::Ask;
use nova_pick::{Chooser, Choosing};
use crate::find::Find;
use crate::doc::{Doc, State};
use crate::launch::Open;
use crate::ui::{self, Act, Frame, Hit, Spot};
use crate::view::Tab;
use nova_app::worker::{Order, Worker};
use crate::wrap::Glyphs;
use crate::watch::{FileWatch, Inotify};
use crate::{disk, format, hl, layout};
use ask::{About, Closing, Guard};
use nova_anim::RectF;
use nova_app::{App, Cx, Event, Look, Measure, Prim, Waker};
use nova_paint::hint::Axis;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The text's size at start and the steps ⌘+ and ⌘− go through.
pub const FONT: f32 = 12.5;
const FONTS: [f32; 9] = [10.0, 11.0, 12.5, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0];
/// How long a message stays in the footer.
const TOAST: Duration = Duration::from_secs(6);

/// What a held button drags.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    /// The selection's end, from the anchor where the press put it.
    Text,
    /// Whole words, from the word a double click picked (its start, end).
    Words(usize, usize),
    /// Whole lines, from the line a triple click or the gutter picked
    /// (its start, end).
    Lines(usize, usize),
    /// The scroll bar's thumb: the scroll at the press and the y.
    Thumb(f32, f32),
}

pub struct EditorWindow {
    tabs: Vec<Tab>,
    active: usize,
    glyphs: Glyphs,
    disk: Worker<disk::Job, disk::Done>,
    /// The open files on the disk, for changes made by others.
    watch: Box<dyn FileWatch>,
    hl: Worker<hl::Job, hl::Done>,
    /// Laying out a big text whole.
    layout: Worker<layout::Job, layout::Done>,
    /// The flag of the last highlight job, to cancel it by a newer one.
    hl_cancel: Option<Arc<AtomicUsize>>,
    fmt: Worker<format::Job, format::Done>,
    /// Finding in a big text.
    finder: Worker<crate::find::Job, crate::find::Done>,
    /// The document being formatted.
    formatting: Option<(u64, nova_format::Stop)>,
    chooser: Arc<dyn Chooser>,
    choosing: Choosing<Ask>,
    waker: Waker,
    guard: Option<Guard>,
    /// Documents whose save found the file changed while another question
    /// was up: asked about, in turn, once it is answered.
    waiting: Vec<u64>,
    after: Option<Closing>,
    /// A message in the footer, until when, and whether it is an error.
    toast: Option<(String, Instant, bool)>,
    hits: Vec<Hit>,
    hover: Option<(f32, f32)>,
    drag: Option<Drag>,
    /// The glass buttons held down or springing back.
    buttons: nova_app::press::Buttons<Act>,
    font: f32,
    focused: bool,
    preedit: String,
    next_id: u64,
    field: Option<RectF>,
    /// Where «Открыть…» and «Сохранить как…» start.
    folder: PathBuf,
    find: Find,
    /// The find bar's fields as last drawn.
    spots: Vec<Spot>,
    /// Texts not saved yet, kept on the disk in case the editor ends
    /// without asking (`keep`).
    keeping: keep::Keeping,
}

impl EditorWindow {
    /// The window with `opens` open, or a new document when there are none.
    pub fn new(waker: Waker, opens: Vec<Open>, chooser: Arc<dyn Chooser>, folder: PathBuf) -> Self {
        let mut w = Self {
            tabs: Vec::new(),
            active: 0,
            glyphs: Glyphs::new(7.0),
            disk: Worker::new("nova-editor-disk", Order::InTurn, waker.clone(), disk::run),
            watch: Box::new(Inotify::new(waker.clone())),
            hl: {
                let trees = hl::Trees::default();
                Worker::new("nova-editor-highlight", Order::Latest, waker.clone(), move |job| trees.run(job))
            },
            hl_cancel: None,
            layout: Worker::new("nova-editor-layout", Order::Latest, waker.clone(), layout::run),
            fmt: Worker::new("nova-editor-format", Order::InTurn, waker.clone(), format::run),
            finder: Worker::new("nova-editor-find", Order::Latest, waker.clone(), crate::find::run),
            formatting: None,
            chooser,
            choosing: Choosing::default(),
            waker,
            guard: None,
            waiting: Vec::new(),
            after: None,
            toast: None,
            hits: Vec::new(),
            hover: None,
            drag: None,
            buttons: Default::default(),
            font: FONT,
            focused: false,
            preedit: String::new(),
            next_id: 1,
            field: None,
            folder,
            find: Find::default(),
            spots: Vec::new(),
            keeping: keep::Keeping::default(),
        };
        if opens.is_empty() {
            w.new_doc();
        }
        for o in opens {
            w.open(o.path, o.line);
        }
        w
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.doc.id == id)
    }

    fn tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    /// The tab shown, when its text is there to edit.
    fn ready(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active).filter(|t| t.doc.state == State::Ready)
    }

    /// An error in the footer for a while.
    fn say(&mut self, text: String) {
        self.toast = Some((text, Instant::now() + TOAST, true));
    }

    /// A note in the footer for a while.
    fn note(&mut self, text: String) {
        self.toast = Some((text, Instant::now() + TOAST, false));
    }

    fn zoom(&mut self, step: i32) {
        let i = FONTS.iter().position(|f| *f >= self.font).unwrap_or(2) as i32;
        self.font = match step {
            0 => FONT,
            s => FONTS[(i + s).clamp(0, FONTS.len() as i32 - 1) as usize],
        };
        for t in &mut self.tabs {
            t.view.follow = true;
        }
    }

    /// The highlighter is asked about the document shown: a small text
    /// whole once a revision; a big one for the lines around the screen,
    /// again when it changed or scrolled past them. A job still waiting
    /// or running for an older view is cancelled.
    fn ask_highlight(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let (doc, view) = (&tab.doc, &mut tab.view);
        if doc.buf.len() > hl::MAX {
            view.runs = None;
            return;
        }
        let Some(lang) = doc.lang.filter(|_| doc.state == State::Ready) else { return };
        let rev = doc.buf.revision();
        let mode = if doc.buf.len() <= hl::WHOLE {
            if view.asked.as_ref().is_some_and(|a| a.0 == rev) {
                return;
            }
            view.asked = Some((rev, 0..usize::MAX));
            hl::Mode::Whole
        } else {
            let shown = view.lines_shown();
            if view.asked.as_ref().is_some_and(|(r, l)| *r == rev && l.start <= shown.start && l.end >= shown.end) {
                return;
            }
            let margin = shown.len().max(20) * 2;
            let lines = shown.start.saturating_sub(margin)..shown.end + margin;
            view.asked = Some((rev, lines.clone()));
            let edits = view.tree.and_then(|t| doc.buf.edits_since(t));
            hl::Mode::Lines { base: view.tree.unwrap_or(0), edits, lines }
        };
        let cancel = Arc::new(AtomicUsize::new(0));
        if let Some(old) = self.hl_cancel.replace(cancel.clone()) {
            old.store(1, Ordering::Relaxed);
        }
        self.hl.push(hl::Job { id: doc.id, rev, lang, text: doc.buf.snapshot(), mode, cancel });
    }

    /// The shown tab's whole layout to the worker, when it asked for one;
    /// the job another tab waited for is dropped by it, so that tab asks
    /// again when it is shown.
    fn ask_layout(&mut self) {
        let Some(job) = self.tabs.get_mut(self.active).and_then(|t| t.view.take_job(t.doc.id)) else { return };
        for (i, t) in self.tabs.iter_mut().enumerate() {
            if i != self.active {
                t.view.forget_job();
            }
        }
        self.layout.push(job);
    }

    /// Answers of the workers and the chooser.
    fn take_answers(&mut self, cx: &mut Cx) {
        for done in self.layout.answers() {
            if let Some(t) = self.index(done.id).map(|i| &mut self.tabs[i]) {
                t.view.laid_out(done.wrap, &t.doc.buf, &self.glyphs);
            }
            cx.redraw();
        }
        for done in self.disk.answers() {
            self.on_disk(cx, done);
        }
        for done in self.hl.answers() {
            if let Some(view) = self.index(done.id).map(|i| &mut self.tabs[i].view) {
                // A cancelled job brings nothing: the colours there stay.
                if let Some(runs) = done.runs {
                    view.runs = Some((done.rev, runs));
                }
                if done.tree.is_some() {
                    view.tree = done.tree;
                }
            }
            cx.redraw();
        }
        for done in self.fmt.answers() {
            self.on_format(done);
            cx.redraw();
        }
        for done in self.finder.answers() {
            if self.find.found_by_worker(done) {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    self.find.retarget(t.doc.id, &mut t.doc.buf);
                    t.view.follow = true;
                }
            }
            cx.redraw();
        }
        if let Some((ask, paths)) = self.choosing.answer() {
            self.on_chosen(cx, ask, paths);
        }
        self.on_watched();
        self.rewatch();
    }

    /// ⇧⌘I: the document shown formatted by its language's formatter.
    fn format_doc(&mut self) {
        let Some(doc) = self.tabs.get(self.active).map(|t| &t.doc).filter(|d| d.state == State::Ready) else { return };
        let Some(lang) = doc.lang else { return self.note("Язык файла не известен: форматировать нечем".into()) };
        // Asked again while it runs: it stops, as Esc does.
        if self.formatting.is_some() {
            self.stop_format();
            return;
        }
        let stop = nova_format::Stop::default();
        let job = format::Job { id: doc.id, rev: doc.buf.revision(), lang, text: doc.buf.snapshot(), path: doc.path.clone(), style: format::style(doc.indent), stop: stop.clone() };
        self.formatting = Some((job.id, stop));
        self.fmt.push(job);
        self.toast = None;
    }

    /// Esc while formatting: the formatter is ended; the text stays.
    /// True when there was one.
    fn stop_format(&mut self) -> bool {
        let Some((_, stop)) = self.formatting.as_ref() else { return false };
        stop.stop();
        true
    }

    fn on_format(&mut self, done: format::Done) {
        self.formatting = None;
        let Some(i) = self.index(done.id) else { return };
        match done.result {
            Err(why) => self.say(format!("Не отформатировать: {why}")),
            Ok(None) => self.note("Уже отформатировано".into()),
            Ok(Some(_)) if self.tabs[i].doc.buf.revision() != done.rev => {
                let again = nova_app::keys::caption("Текст изменился, пока шло форматирование: нажмите ⇧⌘I ещё раз");
                self.note(again.into_owned())
            }
            Ok(Some((range, with))) => {
                format::apply(&mut self.tabs[i].doc.buf, range, with);
                self.tabs[i].view.follow = true;
                self.toast = None;
            }
        }
    }

    fn act(&self, pos: (f32, f32)) -> Option<Act> {
        self.hits.iter().rev().find(|h| h.rect.contains(pos)).map(|h| h.act)
    }

    /// What the event does; what is kept after it is `keep_due`'s.
    fn on_event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Key(k) => self.key(cx, &k),
            Event::Press { pos, button, clicks, mods } => self.press(cx, pos, button, clicks, mods.shift),
            Event::Motion { pos, .. } => self.motion(cx, pos),
            Event::Release { pos, button, .. } => {
                self.drag = None;
                if button == nova_app::Button::Left {
                    self.release(cx, pos);
                }
            }
            Event::Scroll { dy, source, time, stop, .. } => {
                if let Some(t) = self.tab() {
                    t.view.follow = false;
                    t.view.scroller.scroll(dy, source, time, stop);
                    cx.redraw();
                }
            }
            Event::Leave => {
                self.hover = None;
                cx.redraw();
            }
            // Dictation types where the caret is; what it composes shows there.
            Event::Text(text) | Event::Paste(text) if self.find.focus.is_some() => self.bar_paste(cx, &text),
            Event::Text(text) | Event::Paste(text) => {
                if self.guard.is_none() {
                    if let Some(t) = self.ready() {
                        t.doc.buf.paste(&text.replace("\r\n", "\n"));
                        t.view.follow = true;
                    }
                }
                self.preedit.clear();
                cx.redraw();
            }
            Event::Preedit(text) => {
                if text != self.preedit {
                    self.preedit = text;
                    cx.redraw();
                }
            }
            Event::Focus(on) => {
                self.focused = on;
                cx.redraw();
            }
            Event::LaunchFailed(why) => {
                self.say(why);
                cx.redraw();
            }
        }
    }
}

impl App for EditorWindow {
    fn title(&self) -> String {
        let Some(doc) = self.tabs.get(self.active).map(|t| &t.doc) else { return String::new() };
        let mark = if doc.dirty() { "● " } else { "" };
        match doc.folder() {
            Some(f) => format!("{mark}{} · {f}", doc.name()),
            None => format!("{mark}{}", doc.name()),
        }
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        // While a formatter runs, the footer says so and how to stop it.
        let toast = if self.formatting.is_some() { Some(("Форматирую… Esc — остановить", false)) } else { self.toast.as_ref().filter(|t| t.1 > look.now).map(|t| (t.0.as_str(), t.2)) };
        let drawn = &self.hits;
        self.buttons.frame(look.now, look.motion, |a| drawn.iter().any(|h| h.act == *a));
        let pressed = self.buttons.view();
        let frame = Frame {
            tabs: &mut self.tabs,
            active: self.active,
            sheet: self.guard.as_ref().map(|g| &g.sheet),
            toast,
            focused: look.focused,
            preedit: &self.preedit,
            font: self.font,
            glyphs: &mut self.glyphs,
            hover: self.hover,
            pressed: &pressed,
            find: Some(&mut self.find),
        };
        if let Some(v) = frame.tabs.get_mut(self.active).map(|t| &mut t.view) {
            v.scroll = v.scroller.frame(look, v.scroll);
            v.over = v.scroller.over();
        }
        let body = ui::body(frame, look.size, look.theme, look.mode, m);
        let base = out.len() as u32;
        if let Some(v) = self.tabs.get_mut(self.active).map(|t| &mut t.view) {
            v.scroller.laid(v.scroll);
            if let Some((a, z)) = v.rows.take() {
                v.scroller.hint(Axis::Vertical, (base + a, base + z), v.area, v.max_scroll());
            }
        }
        out.extend(body.prims);
        self.hits = body.hits;
        self.field = body.field;
        self.spots = body.spots;
        self.ask_highlight();
        self.ask_layout();
        if let Some(job) = self.find.ask.take() {
            self.finder.push(job);
        }
        self.rewatch();
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        self.on_event(cx, event);
        self.keep_due(Instant::now());
    }

    fn wake(&mut self, cx: &mut Cx) {
        self.take_answers(cx);
        // The alarm's wake too: a text due is kept here, drawn or not.
        self.keep_due(Instant::now());
        cx.redraw();
    }

    fn redraw_at(&self) -> Option<Instant> {
        let now = Instant::now();
        self.toast.as_ref().map(|t| t.1).filter(|t| *t > now)
    }

    fn animating(&self) -> bool {
        self.buttons.moving() || self.tabs.get(self.active).is_some_and(|t| t.view.scroller.moving())
    }

    fn text_field(&self) -> Option<RectF> {
        self.field
    }

    fn busy(&self) -> bool {
        self.disk.busy() || self.tabs.iter().any(|t| t.doc.saving.is_some())
    }

    fn access(&self, drawn: &[Prim]) -> Vec<nova_app::access::Node> {
        self.access_nodes(drawn)
    }

    fn access_act(&mut self, cx: &mut Cx, node: &nova_app::access::Node, act: &nova_app::access::Act) -> bool {
        self.access_do(cx, node, act)
    }

    fn remote(&mut self, cx: &mut Cx, args: Vec<String>) {
        for o in crate::launch::parse(&args, |p| p.exists()) {
            self.open(o.path, o.line);
        }
        cx.redraw();
    }

    fn may_close(&mut self, cx: &mut Cx) -> bool {
        if self.guard.is_some() {
            return false;
        }
        let dirty: Vec<&Doc> = self.tabs.iter().map(|t| &t.doc).filter(|d| d.dirty()).collect();
        let Some(sheet) = ask::closing(&dirty) else {
            self.keep_nothing();
            return true;
        };
        self.guard = Some(Guard { sheet, what: About::Close(Closing::Window) });
        cx.redraw();
        false
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nova_pick::Chooser;
    use crate::ui::Answer;
    use nova_pick::{Answer as Picked, Pick};
    use std::sync::Mutex;

    /// A chooser that answers what it was given, and remembers what it was asked.
    pub struct Fake {
        pub answer: Vec<PathBuf>,
        pub asked: Mutex<Vec<Pick>>,
    }

    impl Chooser for Fake {
        fn choose(&self, pick: &Pick) -> Result<Picked, String> {
            self.asked.lock().unwrap().push(pick.clone());
            Ok(Picked::Picked { paths: self.answer.clone(), filter: None })
        }
    }

    pub fn window(opens: Vec<Open>, answer: Vec<PathBuf>) -> EditorWindow {
        EditorWindow::new(Arc::new(|| {}), opens, Arc::new(Fake { answer, asked: Mutex::new(Vec::new()) }), std::env::temp_dir())
    }

    /// Until the workers and the chooser have nothing more to say.
    pub fn settle(w: &mut EditorWindow) {
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            w.take_answers(&mut Cx::default());
            if !w.disk.busy() && !w.choosing.open() && !w.hl.busy() && !w.fmt.busy() && !w.finder.busy() {
                w.take_answers(&mut Cx::default());
                return;
            }
            assert!(Instant::now() < until, "the workers never finished");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    impl EditorWindow {
        /// The disk worker has an answer waiting.
        pub fn ready_for_bench(&self) -> bool {
            !self.disk.busy()
        }
    }

    pub fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-editor-w-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_title_names_the_file_its_folder_and_a_change() {
        let d = dir("title");
        let file = d.join("notes.md");
        std::fs::write(&file, "# hi\n").unwrap();
        let mut w = window(vec![Open { path: file, line: None }], vec![]);
        settle(&mut w);
        let folder = d.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(w.title(), format!("notes.md · {folder}"));
        w.tabs[0].doc.buf.type_text("x");
        assert_eq!(w.title(), format!("● notes.md · {folder}"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn closing_with_changes_asks_first() {
        let mut w = window(vec![], vec![]);
        assert!(w.may_close(&mut Cx::default()), "nothing typed: it just closes");
        w.tabs[0].doc.buf.type_text("draft");
        assert!(!w.may_close(&mut Cx::default()));
        assert_eq!(w.guard.as_ref().unwrap().sheet.title, "Сохранить изменения в «Без названия»?");
        assert!(!w.may_close(&mut Cx::default()), "still asking");
        w.answer(&mut Cx::default(), Answer::Cancel);
        assert!(w.guard.is_none() && w.tabs.len() == 1);
        assert!(!w.may_close(&mut Cx::default()));
        let mut cx = Cx::default();
        w.answer(&mut cx, Answer::Discard);
        assert_eq!(cx.requests(), [nova_app::Request::Close], "«Не сохранять» closes");
    }

    #[test]
    fn cmd_shift_i_formats_the_document_as_one_step() {
        let d = dir("format");
        let file = d.join("data.json");
        std::fs::write(&file, "{\n\"a\":1,\"b\":[1,2]}").unwrap();
        let mut w = window(vec![Open { path: file, line: None }], vec![]);
        settle(&mut w);
        let cmd_shift_i = nova_app::KeyEvent { key: nova_app::Key::Char('I'), mods: nova_app::Mods { ctrl: true, shift: true, ..Default::default() }, text: None, repeat: false };
        let alt_shift_f = nova_app::KeyEvent { key: nova_app::Key::Char('F'), mods: nova_app::Mods { alt: true, shift: true, ..Default::default() }, text: None, repeat: false };
        w.event(&mut Cx::default(), Event::Key(cmd_shift_i));
        settle(&mut w);
        assert_eq!(w.tabs[0].doc.buf.text(), "{\n  \"a\": 1,\n  \"b\": [1, 2]\n}\n", "two spaces: the file's own indent");
        assert!(w.tabs[0].doc.dirty());
        w.event(&mut Cx::default(), Event::Key(alt_shift_f));
        settle(&mut w);
        assert_eq!(w.toast.as_ref().map(|t| t.0.as_str()), Some("Уже отформатировано"));
        w.tabs[0].doc.buf.undo();
        assert_eq!(w.tabs[0].doc.buf.text(), "{\n\"a\":1,\"b\":[1,2]}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn esc_or_closing_the_tab_stops_a_formatter_and_nothing_else_does() {
        let mut w = window(vec![], vec![]);
        let stop = nova_format::Stop::default();
        w.formatting = Some((w.tabs[0].doc.id, stop.clone()));
        let esc = nova_app::KeyEvent { key: nova_app::Key::Escape, mods: Default::default(), text: None, repeat: false };
        w.event(&mut Cx::default(), Event::Key(esc.clone()));
        assert!(stop.stopped(), "Esc");
        let again = nova_format::Stop::default();
        w.formatting = Some((w.tabs[0].doc.id, again.clone()));
        w.remove(0);
        assert!(again.stopped(), "the tab closed");
    }

    #[test]
    fn the_font_steps_and_comes_back() {
        let mut w = window(vec![], vec![]);
        w.zoom(1);
        assert_eq!(w.font, 14.0);
        w.zoom(-1);
        w.zoom(-1);
        assert_eq!(w.font, 11.0);
        w.zoom(0);
        assert_eq!(w.font, FONT);
        for _ in 0..20 {
            w.zoom(1);
        }
        assert_eq!(w.font, 28.0);
    }
}

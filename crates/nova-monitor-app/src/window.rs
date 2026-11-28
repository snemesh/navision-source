// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Мониторинг» window: what it shows (the tab, the filter, the order,
//! the chosen program), the readings coming in, and the toolkit's events
//! turned into acts. It draws when a reading comes (once a second, while
//! shown), when the pointer moves over something else, and while a press
//! or a sliding plate moves; nothing else wakes it.

use crate::acts::{Acts, NOTE_FOR};
use crate::feed::Feed;
use crate::sampling::Sampling;
use crate::ui::{self, chart::Pixels, Act, Body, Hit, Marks, Question, Sort, Tab, View};
use nova_app::press::Buttons;
use nova_app::slide::Segments;
use nova_app::{App, Button, Cx, Event, Key, Look, Measure, Prim, Scroller, Waker};
use nova_monitor::procs::{Group, Kind};
use std::time::Instant;

pub struct MonitorWindow {
    feed: Feed,
    sampling: Sampling,
    acts: Acts,
    tab: Tab,
    filter: Option<Kind>,
    sort: Sort,
    selected: Option<String>,
    expanded: Vec<String>,
    show_all: bool,
    /// A line at the bottom, and when it came.
    note: Option<(String, Instant)>,
    buttons: Buttons<Act>,
    segments: Segments<&'static str>,
    pixels: Pixels,
    /// Hits of the last drawn body, topmost first.
    hits: Vec<Hit>,
    hover: Option<(f32, f32)>,
    scroll: f32,
    scroller: Scroller,
    /// How far the body (or the program list) scrolls, as the last frame laid it out.
    scroll_max: f32,
}

/// The topmost of `hits` (topmost first) at `pos`.
fn under(hits: &[Hit], pos: (f32, f32)) -> Option<&Hit> {
    hits.iter().find(|h| h.rect.contains(pos))
}

impl MonitorWindow {
    pub fn new(wake: Waker) -> Self {
        Self {
            feed: Feed::default(),
            sampling: Sampling::new(wake.clone()),
            acts: Acts::new(wake),
            tab: Tab::Overview,
            filter: None,
            sort: Sort::Cpu,
            selected: None,
            expanded: Vec::new(),
            show_all: false,
            note: None,
            buttons: Buttons::default(),
            segments: Segments::default(),
            pixels: Pixels::default(),
            hits: Vec::new(),
            hover: None,
            scroll: 0.0,
            scroller: Scroller::default().keyed("body"),
            scroll_max: 0.0,
        }
    }

    /// The window over readings of its own ([`crate::fake`]), taken once:
    /// it reads nothing of the machine and wakes for no reading.
    pub fn fake(wake: Waker) -> Self {
        Self { feed: crate::fake::feed(), sampling: Sampling::still(wake.clone()), ..Self::new(wake) }
    }

    /// The command line's wishes: `--processes` opens on «Процессы».
    pub fn open_with(&mut self, args: &[String]) {
        if args.iter().any(|a| a == "--processes") {
            self.show_tab(Tab::Processes);
        } else if args.iter().any(|a| a == "--overview") {
            self.show_tab(Tab::Overview);
        }
    }

    fn show_tab(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.scroll = 0.0;
            self.scroller.halt();
        }
    }

    fn group(&self, key: &str) -> Option<&Group> {
        self.feed.snap.as_ref()?.procs.groups.iter().find(|g| g.key == key)
    }

    fn say(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
    }

    /// Readings and finished acts that came in; programs to start again go to `cx`.
    fn pump(&mut self, cx: &mut Cx) -> bool {
        let mut changed = false;
        for s in self.sampling.snapshots() {
            self.feed.take(s);
            changed = true;
        }
        for j in self.sampling.journals() {
            self.feed.journal(j, Instant::now());
            changed = true;
        }
        let before = self.acts.status.clone();
        for argv in self.acts.pump(Instant::now()) {
            cx.launch(argv.into_iter().map(Into::into).collect());
        }
        changed |= before != self.acts.status;
        if self.note.as_ref().is_some_and(|(_, at)| at.elapsed() >= NOTE_FOR) {
            self.note = None;
            changed = true;
        }
        // A chosen program that went away is no longer chosen.
        if let Some(key) = self.selected.clone() {
            if self.feed.snap.is_some() && self.group(&key).is_none() && !self.acts.status.contains_key(&key) {
                self.selected = None;
            }
        }
        changed
    }

    fn act(&mut self, cx: &mut Cx, act: Act) {
        let now = Instant::now();
        match act {
            Act::Tab(t) => self.show_tab(t),
            Act::Filter(k) => self.filter = k,
            Act::Sort(s) => self.sort = s,
            Act::Select(key) => {
                if self.tab == Tab::Processes && self.selected.as_deref() == Some(key.as_str()) {
                    self.selected = None;
                } else {
                    self.selected = Some(key);
                    self.show_tab(Tab::Processes);
                }
            }
            Act::Expand(key) => match self.expanded.iter().position(|k| *k == key) {
                Some(i) => {
                    self.expanded.remove(i);
                }
                None => self.expanded.push(key),
            },
            Act::Verb(key, verb) => {
                if let Some(g) = self.group(&key).cloned() {
                    self.acts.click(&g, verb, now);
                }
            }
            Act::Ask(key, q) => {
                if let Some(g) = self.group(&key).cloned() {
                    let question = ui::question(&g, q);
                    self.acts.ask(&key, question, g.cwd.clone());
                    self.say(if q == Question::Own { "Открываю Помощника — допиши свой вопрос" } else { "Открываю Помощника с вопросом…" });
                }
            }
            Act::ShowAll => self.show_all = !self.show_all,
            Act::Why(why) => self.say(why),
            Act::Widgets => {
                let argv = [nova_launch::sibling("nova-monitor").into_os_string(), "--widgets".into(), "--gallery".into()];
                cx.launch(argv.into());
                self.say("Виджеты — на рабочем столе: добавь нужные в галерее справа");
            }
            Act::Nothing => {}
        }
        cx.redraw();
    }

    /// Whether the region under `a` and under `b` differ (hover).
    fn same_hit(&self, a: Option<(f32, f32)>, b: Option<(f32, f32)>) -> bool {
        let at = |p: Option<(f32, f32)>| p.and_then(|p| under(&self.hits, p)).map(|h| (h.act.clone(), h.rect.x, h.rect.y));
        at(a) == at(b)
    }

    fn lay_out(&mut self, look: &Look<'_>, m: &mut dyn Measure) -> Body {
        self.scroll = self.scroller.frame(look, self.scroll).clamp(0.0, self.scroll_max);
        self.scroller.laid(self.scroll);
        let pressed = self.buttons.view();
        let mut plates = self.segments.frame(look.now, look.motion);
        let view = View {
            feed: &self.feed,
            tab: self.tab,
            filter: self.filter,
            sort: self.sort,
            selected: self.selected.as_deref(),
            expanded: &self.expanded,
            show_all: self.show_all,
            acts: &self.acts,
            note: self.note.as_ref().map(|(t, _)| t.as_str()),
            scroll: self.scroll + self.scroller.over(),
            now: look.now,
        };
        let marks = Marks { hover: self.hover, pressed: &pressed, plates: &mut plates, pixels: &mut self.pixels, scale: look.scale };
        let body = ui::body(&view, marks, look.size, look.theme, look.mode, m);
        self.segments.drawn(plates);
        body
    }
}

impl App for MonitorWindow {
    /// On its desktop of its own it covers the screen without a frame.
    fn frameless(&self) -> bool {
        true
    }

    fn title(&self) -> String {
        match self.tab {
            Tab::Overview => "Обзор".into(),
            Tab::Processes => "Процессы".into(),
        }
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        // Drawn means seen: what is due is read now, and nothing while it is not drawn.
        self.sampling.frame(look.now);
        let drawn = &self.hits;
        self.buttons.frame(look.now, look.motion, |a| drawn.iter().any(|h| h.glass && h.act == *a));
        let Body { prims, mut hits, scroll_max, part } = self.lay_out(look, m);
        hits.reverse();
        self.hits = hits;
        self.scroll_max = scroll_max;
        if let Some(((a, z), view)) = part {
            let base = out.len() as u32;
            self.scroller.hint(nova_paint::hint::Axis::Vertical, (base + a, base + z), view, scroll_max);
        }
        out.extend(prims);
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Press { pos, button: Button::Left, .. } => {
                let Some(hit) = under(&self.hits, pos).cloned() else { return };
                if hit.glass {
                    self.buttons.press(hit.act, hit.rect, pos);
                    cx.redraw();
                } else {
                    self.act(cx, hit.act);
                }
            }
            Event::Release { pos, button: Button::Left, .. } => {
                let over = under(&self.hits, pos).map(|h| h.act.clone());
                if let Some(act) = self.buttons.release(over.as_ref()) {
                    self.act(cx, act);
                }
                cx.redraw();
            }
            Event::Motion { pos, .. } => {
                let before = self.hover.replace(pos);
                let over = under(&self.hits, pos).and_then(|h| match &h.act {
                    Act::Verb(key, verb) => Some((key.as_str(), *verb)),
                    _ => None,
                });
                self.acts.hover(over, Instant::now());
                let moved = self.buttons.follow(under(&self.hits, pos).map(|h| (&h.act, h.rect)), pos);
                if moved || !self.same_hit(before, Some(pos)) {
                    cx.redraw();
                }
            }
            Event::Leave => {
                self.acts.hover(None, Instant::now());
                if self.hover.take().is_some() {
                    cx.redraw();
                }
            }
            Event::Scroll { dy, source, time, stop, .. } => {
                self.scroller.scroll(dy, source, time, stop);
                if self.scroller.moving() {
                    cx.redraw();
                }
            }
            Event::Key(k) => match k.key {
                Key::Escape if self.selected.is_some() => {
                    self.selected = None;
                    cx.redraw();
                }
                Key::Char('1') if k.mods.cmd() => {
                    self.show_tab(Tab::Overview);
                    cx.redraw();
                }
                Key::Char('2') if k.mods.cmd() => {
                    self.show_tab(Tab::Processes);
                    cx.redraw();
                }
                _ => {}
            },
            // Back in front: read now rather than at the end of the second.
            Event::Focus(true) => {
                self.sampling.refresh();
                cx.redraw();
            }
            Event::LaunchFailed(why) => {
                self.say(format!("Не запускается: {why}"));
                cx.redraw();
            }
            _ => {}
        }
        if self.pump(cx) {
            cx.redraw();
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        if self.pump(cx) {
            cx.redraw();
        }
    }

    fn animating(&self) -> bool {
        self.buttons.moving() || self.segments.moving() || self.scroller.moving()
    }

    fn redraw_at(&self) -> Option<Instant> {
        let now = Instant::now();
        let note = self.note.as_ref().map(|(_, at)| *at + NOTE_FOR).filter(|at| *at > now);
        [self.sampling.next(now), self.acts.next(now), note].into_iter().flatten().min()
    }

    fn remote(&mut self, cx: &mut Cx, args: Vec<String>) {
        self.open_with(&args);
        self.sampling.refresh();
        cx.redraw();
    }
}

/// T47: while the window's viewer scrolls it (Remote Navision's Mac), its
/// scroller has a key, and «Процессы» lays out its rows over
/// `nova_app::reach(view)`, clipped to the view: the viewer moves the
/// list's prims by up to a window's height before the next frame and
/// shows what that frame will. The readings are the test's own (as in
/// the prints), never the machine's.
#[cfg(test)]
mod scroll_reach {
    use super::MonitorWindow;
    use crate::feed::Feed;
    use crate::ui::Tab;
    use nova_app::prints::{assert_seen_alike, beyond, seen, Frames};
    use nova_app::{Prim, RectF};
    use nova_monitor::procs::{Group, Kind, Proc, Restart, Table};
    use nova_monitor::Snapshot;
    use nova_paint::hint::Hint;
    use std::sync::Arc;

    const SIZE: (f32, f32) = (1440.0, 900.0);

    /// A `Scroll` hint: key, range, view, laid, max.
    type Scroll = (String, (u32, u32), RectF, f32, f32);

    fn scrolls(hints: &[Hint]) -> Vec<Scroll> {
        hints
            .iter()
            .filter_map(|h| match h {
                Hint::Scroll { key, range, view, laid, max, .. } => Some((key.clone(), *range, *view, *laid, *max)),
                _ => None,
            })
            .collect()
    }

    fn group(i: u32) -> Group {
        let key = format!("prog-{i:03}");
        let (cpu, rss) = (0.5 - i as f32 * 0.002, 1_000_000 + u64::from(i) * 4096);
        let head = Proc { pid: 3000 + i, ppid: 1, comm: key.clone(), cmdline: vec![format!("/usr/bin/{key}")], uid: 1000, cpu, rss, read: 1200.0, write: 300.0, threads: 4, age: 3600 };
        Group {
            key: key.clone(),
            name: format!("Программа {i}"),
            kind: Kind::App,
            unit: String::new(),
            starter: "Вы".into(),
            cwd: None,
            procs: vec![head],
            head: 0,
            restart: Restart::No,
            own: true,
            cpu,
            rss,
            read: 1200.0,
            write: 300.0,
            threads: 4,
        }
    }

    /// «Процессы» over 200 programs of the test's own, at rest.
    fn shown() -> (MonitorWindow, Frames) {
        let mut w = MonitorWindow::new(Arc::new(|| {}));
        let mut feed = Feed::default();
        for _ in 0..3 {
            feed.take(Snapshot { procs: Table { groups: (0..200).map(group).collect(), count: 200, threads: 800 }, ..Default::default() });
        }
        w.feed = feed;
        w.tab = Tab::Processes;
        let mut f = Frames::new(SIZE, None);
        // No wake: what the window's sampling reads of the machine never lands.
        for _ in 0..3 {
            f.frame(&mut w, 16);
        }
        (w, f)
    }

    #[test]
    fn its_scroller_has_a_key() {
        let (mut w, mut f) = shown();
        let key = w.scroller.key().map(str::to_owned);
        assert!(key.is_some(), "the scroller is keyed");
        let drawn = f.viewed(&mut w, 16, &[]);
        assert!(drawn.worked.contains(&key.unwrap_or_default()), "it is laid out under its key: {:?}", drawn.worked);
    }

    /// The list moved by `d` within the reach is what the window lays out
    /// at its offset plus `d`, to 1/256 px; its clip is the view.
    #[test]
    fn a_shift_within_the_reach_is_the_layout_at_the_offset_moved_on() {
        let (mut w, mut f) = shown();
        let far = SIZE.1;
        let first = f.viewed(&mut w, 16, &[]);
        let list = scrolls(&first.hints).into_iter().max_by(|a, b| a.4.total_cmp(&b.4));
        assert!(list.is_some(), "«Процессы» says the viewer may scroll it (Hint::Scroll), it put: {:?}", first.hints.iter().map(Hint::kind).collect::<Vec<_>>());
        let (key, _, _, _, max) = list.unwrap_or_default();
        let at = 2.0 * far;
        assert!(max >= at + far, "200 programs scroll farther than two windows and the reach: max {max}");

        let laid = |f: &mut Frames, w: &mut MonitorWindow, to: f32| {
            let drawn = f.viewed(w, 0, &[(key.as_str(), to)]);
            let hint = scrolls(&drawn.hints).into_iter().find(|s| s.0 == key);
            assert!(hint.is_some(), "the list's hint keyed «{key}» at {to}");
            let hint = hint.unwrap_or_default();
            assert!(drawn.taken.contains(&key) && drawn.moved.is_empty(), "the list took the viewer's offset {to}");
            assert!((hint.3 - to).abs() < 1.0, "laid out where the viewer put it, {to}: {}", hint.3);
            (drawn.prims, hint)
        };
        let (prims, (_, range, view, from, _)) = laid(&mut f, &mut w, at);
        assert!(view.h <= SIZE.1, "the view is what is seen, not the reach: {view:?}");
        assert!(prims.contains(&Prim::Clip(Some(view))), "the rows are clipped to the view {view:?}, not to the reach");
        assert!(beyond(&prims, range, view) > 0, "rows past the view are laid out: the reach");
        for dy in [0.37 * far, 0.99 * far, -0.71 * far] {
            let (moved, (_, moved_range, moved_view, to, _)) = laid(&mut f, &mut w, at + dy);
            // What the viewer moves the prims by: from one laid offset to the other.
            let dy = to - from;
            assert_eq!(moved_view, view, "the view stays");
            let shifted = seen(&prims, range, view, -dy);
            let wanted = seen(&moved, moved_range, view, 0.0);
            assert!(!wanted.is_empty(), "rows show at {}", at + dy);
            assert_seen_alike(&shifted, &wanted, &format!("«Процессы» at {at} moved by {dy}"));
        }
    }
}

/// T47b: the rows' ids by their program while the viewer scrolls.
#[cfg(test)]
mod t47b;

/// T63d: with readings of its own (`NOVA_MONITOR_FAKE=1`) the window
/// shows the same at rest, frame after frame, and asks for no frame.
#[cfg(test)]
mod fake {
    use super::MonitorWindow;
    use nova_app::prints::{print, Frames};
    use nova_app::App;

    #[test]
    fn at_rest_it_draws_the_same_and_wakes_for_nothing() {
        let mut f = Frames::new((1440.0, 900.0), None);
        let mut w = MonitorWindow::fake(f.waker());
        let first = f.quiet(&mut w);
        assert!(!first.is_empty(), "it shows its readings");
        assert_eq!(w.redraw_at(), None, "no timer: no reading is due");
        let second = f.frame(&mut w, 1500);
        assert_eq!(print(&first), print(&second), "a second and a half on, the same picture");
        assert_eq!(w.redraw_at(), None, "still no timer");
        assert!(!w.animating());
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Программы» window: the programs the compositor lists, as icons
//! with their names (`nova-shell-ui`'s own drawing), and what a press on
//! them means. Starting, hiding, listing hidden ones and removing go to
//! the compositor; the menu of an icon and the question before a removal
//! are the window's own. More programs than the window holds scroll, as
//! macOS scrolls ([`nova_app::Scroller`]).

use crate::icons::Icons;
use crate::TITLE_STRIP;
use nova_anim::RectF;
use nova_app::comp_line::{CompLine, Line};
use nova_app::{App, Button, Cx, Event, Key, Look, Measure, Prim, Scroller};
use nova_ipc::{AppInfo, Event as CompEvent, Message, RemovalInfo, Request};
use nova_paint::hint::HintKind;
use std::time::Instant;
use nova_shell_ui::{Action, AppsAction, AppsWave, Hit, LauncherApp, LauncherView, Scene, ScrollAsk, ScrollPart, ShellInput};

/// Where requests go: the compositor's socket, or a fake in tests.
pub trait Comp {
    fn send(&mut self, req: &Request) -> bool;
    fn lines(&mut self) -> Vec<Line>;
}

impl Comp for CompLine {
    fn send(&mut self, req: &Request) -> bool {
        CompLine::send(self, req)
    }
    fn lines(&mut self) -> Vec<Line> {
        CompLine::lines(self)
    }
}

/// No line: the socket could not be reached.
struct Down;

impl Comp for Down {
    fn send(&mut self, _: &Request) -> bool {
        false
    }
    fn lines(&mut self) -> Vec<Line> {
        Vec::new()
    }
}

pub struct ProgramsWindow {
    comp: Box<dyn Comp>,
    icons: Icons,
    apps: Vec<AppInfo>,
    /// What the window draws of each, its icon once decoded.
    shown: Vec<LauncherApp>,
    show_hidden: bool,
    removing: Option<RemovalInfo>,
    /// The program whose menu is open, and the one whose removal waits for
    /// a yes, by `.desktop` file: a new list may come in between.
    menu: Option<String>,
    confirm: Option<String>,
    scene: Scene,
    pointer: (f32, f32),
    /// The program under the pointer, lit (`nova_shell_ui::highlights`).
    hover: Option<Hit>,
    told_hits: Vec<nova_ipc::ShellHit>,
    /// The grid's scroller and its offset as last laid out.
    scroller: Scroller,
    scroll: f32,
    /// When the window first drew its icons: they come in a wave from then
    /// ([`AppsWave`]), and frames come while they do.
    opened: Option<Instant>,
    waving: bool,
    /// The wave runs on the viewer: one frame comes at its end, without
    /// the hint, so the daemon drops the last `Wave` put.
    hinting: bool,
    /// Which kinds of hints the viewer of this frame takes
    /// ([`nova_paint::hint::accepted`]); tests say it themselves. With
    /// `Wave`, the grid is drawn at rest and the wave goes to the viewer as
    /// a hint ([`crate::wave`]).
    accepted: fn(HintKind) -> bool,
}

impl ProgramsWindow {
    pub fn new(waker: nova_app::Waker) -> Self {
        let comp: Box<dyn Comp> = match CompLine::connect("programs-link", waker.clone()) {
            Ok(line) => Box::new(line),
            Err(err) => {
                tracing::warn!(%err, "programs: no control socket");
                Box::new(Down)
            }
        };
        Self::with(comp, Icons::new(waker))
    }

    fn with(mut comp: Box<dyn Comp>, icons: Icons) -> Self {
        // Pushed events say when the list changed; then it is asked again.
        comp.send(&Request::Subscribe);
        comp.send(&Request::AppList);
        ProgramsWindow { comp, icons, apps: Vec::new(), shown: Vec::new(), show_hidden: false, removing: None, menu: None, confirm: None, scene: Scene::default(), pointer: (0.0, 0.0), hover: None, told_hits: Vec::new(), scroller: Scroller::default().keyed(ScrollPart::Page.key()), scroll: 0.0, opened: None, waving: false, hinting: false, accepted: nova_paint::hint::accepted }
    }

    fn listed(&mut self, apps: Vec<AppInfo>, removing: Option<RemovalInfo>, show_hidden: bool) {
        self.icons.want(apps.iter().filter_map(|a| a.icon.as_deref()));
        self.apps = apps;
        self.removing = removing;
        self.show_hidden = show_hidden;
        let known = |f: &Option<String>| f.as_ref().is_some_and(|f| self.apps.iter().any(|a| &a.file == f));
        if !known(&self.menu) {
            self.menu = None;
        }
        if !known(&self.confirm) {
            self.confirm = None;
        }
        self.lay();
    }

    /// What the window draws of each program.
    fn lay(&mut self) {
        self.shown = self
            .apps
            .iter()
            .map(|a| LauncherApp {
                name: a.name.clone(),
                icon: a.icon.as_deref().and_then(|p| self.icons.get(p)),
                hidden: a.hidden,
                package: a.package.as_ref().map(|p| format!("{} ({})", p.name, p.origin.name())),
                app_id: a.app_id.clone(),
            })
            .collect();
    }

    fn file(&self, i: usize) -> Option<String> {
        self.apps.get(i).map(|a| a.file.clone())
    }

    /// Where the program of `file` is in the list drawn.
    fn at(&self, file: &Option<String>) -> Option<usize> {
        file.as_ref().and_then(|f| self.apps.iter().position(|a| &a.file == f))
    }

    /// What a press on `action` does; `right`: the right button.
    fn press(&mut self, cx: &mut Cx, action: Action, right: bool) {
        match action {
            Action::LaunchApp(i) if right && self.confirm.is_none() => self.menu = self.file(i),
            Action::LaunchApp(i) if self.menu.is_none() && self.confirm.is_none() => {
                if let Some(file) = self.file(i) {
                    self.comp.send(&Request::Launch { name: file });
                    cx.close();
                }
            }
            Action::Apps(a) => {
                self.menu = None;
                match a {
                    AppsAction::CloseMenu => {}
                    AppsAction::Hide(i) | AppsAction::Unhide(i) => {
                        if let Some(file) = self.file(i) {
                            self.comp.send(&Request::HideApp { name: file, hidden: a == AppsAction::Hide(i) });
                        }
                    }
                    AppsAction::ShowHidden(on) => {
                        self.comp.send(&Request::ShowHiddenApps { on });
                    }
                    AppsAction::AskRemove(i) => self.confirm = self.file(i),
                    AppsAction::CancelRemove => self.confirm = None,
                    AppsAction::ConfirmRemove => {
                        if let Some(file) = self.confirm.take() {
                            self.comp.send(&Request::RemoveApp { name: file });
                        }
                    }
                }
            }
            _ => self.menu = None,
        }
        cx.redraw();
    }

    /// The compositor hears where the icons are when that changed: its
    /// `shell_hits` lists them for agents and scripts, as it did the panel's.
    fn tell_hits(&mut self) {
        let hits = nova_shell_ui::access::app_hits(&self.scene);
        if hits != self.told_hits {
            self.comp.send(&Request::AppHits { app_id: "nova-programs".into(), hits: hits.clone() });
            self.told_hits = hits;
        }
    }
}

impl App for ProgramsWindow {
    fn title(&self) -> String {
        "Программы".into()
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        let removing = self.removing.as_ref().map(|r| (r.name.as_str(), r.percent));
        if !self.shown.is_empty() && self.opened.is_none() {
            self.opened = Some(look.now);
        }
        let t = self.opened.map_or(0.0, |at| nova_anim::clock::between(at, look.now));
        self.waving = look.motion && self.opened.is_some() && t < AppsWave::SECS;
        // A viewer that runs the wave itself gets the grid at rest and the
        // hint, and the window asks for no frames of its own for it.
        let hinted = self.waving && (self.accepted)(HintKind::Wave);
        self.hinting = hinted;
        let wave = (self.waving && !hinted).then_some(AppsWave { t });
        let (menu, confirm) = (self.at(&self.menu), self.at(&self.confirm));
        let view = LauncherView { apps: &self.shown, show_hidden: self.show_hidden, menu, confirm, removing, wave };
        let zone = RectF::new(0.0, 0.0, look.size.0, look.size.1);
        let mut input = ShellInput::bare(look.size, zone, look.theme, look.mode, false);
        input.pointer = self.pointer;
        input.hover = self.hover.as_ref();
        let offset = self.scroller.frame(look, self.scroll);
        let ask = ScrollAsk { offset, over: self.scroller.over() };
        self.scene = nova_shell_ui::build_launcher(&input, &view, look.size, ask, m);
        self.scroll = self.scene.scroll(ScrollPart::Page).map_or(0.0, |s| s.offset);
        self.scroller.laid(self.scroll);
        let at = out.len();
        out.extend(self.scene.prims.iter().cloned());
        if hinted {
            self.waving = false;
            crate::wave::put(&input, &self.shown, self.show_hidden, &self.scene.prims, at, t, m);
        }
        self.tell_hits();
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Motion { pos, .. } => {
                self.pointer = pos;
                // Only a change of what is lit draws a frame.
                let hover = self.scene.top_hit(pos.0, pos.1).filter(|h| nova_shell_ui::highlights(&h.action)).cloned();
                if hover != self.hover {
                    self.hover = hover;
                    cx.redraw();
                }
            }
            Event::Leave if self.hover.is_some() => {
                self.hover = None;
                cx.redraw();
            }
            Event::Press { pos, button, .. } => {
                if let Some(action) = self.scene.hit_test(pos.0, pos.1).cloned() {
                    self.press(cx, action, button == Button::Right);
                }
            }
            // The menu and the question stand over the icons: the grid stays.
            Event::Scroll { dy, source, time, stop, .. } if self.menu.is_none() && self.confirm.is_none() => {
                self.scroller.scroll(dy, source, time, stop);
                if self.scroller.moving() || self.scroller.stretched() {
                    cx.redraw();
                }
            }
            Event::Key(k) if k.key == Key::Escape => {
                if self.menu.is_some() || self.confirm.is_some() {
                    (self.menu, self.confirm) = (None, None);
                    cx.redraw();
                } else {
                    cx.close();
                }
            }
            _ => {}
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        if self.icons.take() {
            self.lay();
        }
        for line in self.comp.lines() {
            match line {
                Line::Message(Message::AppList { apps, removing, show_hidden }) => self.listed(apps, removing, show_hidden),
                Line::Message(Message::Event { event: CompEvent::AppsChanged }) => {
                    self.comp.send(&Request::AppList);
                }
                Line::Message(Message::Error { message }) => tracing::warn!(%message, "programs: the compositor refused"),
                Line::Message(_) => {}
                Line::Gone => cx.close(),
            }
        }
        cx.redraw();
    }

    /// Frames come while the icons come in or the grid scrolls on, and
    /// none at rest.
    fn animating(&self) -> bool {
        self.waving || self.scroller.moving()
    }

    /// The end of a wave the viewer runs. Rounded up to the millisecond:
    /// the frame then must find the wave over (`t < SECS` in f32).
    fn redraw_at(&self) -> Option<Instant> {
        let opened = self.opened.filter(|_| self.hinting)?;
        let secs = std::time::Duration::from_millis((f64::from(AppsWave::SECS) * 1000.0).ceil() as u64);
        Some(opened + nova_anim::clock::stretch(secs))
    }

    fn moves_window(&self, pos: (f32, f32)) -> bool {
        pos.1 < TITLE_STRIP as f32 && self.scene.hit_test(pos.0, pos.1).is_none_or(|a| matches!(a, Action::Noop))
    }

    /// The window lists what this compositor read: it goes with the desktop.
    fn reconnects(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[derive(Default)]
    struct Fake(Rc<RefCell<Vec<Request>>>);

    impl Comp for Fake {
        fn send(&mut self, req: &Request) -> bool {
            self.0.borrow_mut().push(req.clone());
            true
        }
        fn lines(&mut self) -> Vec<Line> {
            Vec::new()
        }
    }

    fn window() -> (ProgramsWindow, Rc<RefCell<Vec<Request>>>) {
        let fake = Fake::default();
        let sent = fake.0.clone();
        let mut w = ProgramsWindow::with(Box::new(fake), Icons::new(std::sync::Arc::new(|| {})));
        let app = |name: &str, file: &str| AppInfo { name: name.into(), file: file.into(), hidden: false, package: None, icon: None, app_id: String::new() };
        w.listed(vec![app("Paint", "paint.desktop"), app("Steam", "steam.desktop")], None, false);
        (w, sent)
    }

    /// T47: the grid's scroller is keyed as its `Hint::Scroll`
    /// (`ScrollPart::Page`, «page»): the viewer's offset lays it out there.
    #[test]
    fn scroll_keys_are_the_grids_hint_key() {
        let (mut w, _) = window();
        assert_eq!(w.scroller.key(), Some(nova_shell_ui::ScrollPart::Page.key()), "the grid's scroller");
        let mut f = nova_app::prints::Frames::new((900.0, 600.0), None);
        f.settled(&mut w);
        let drawn = f.viewed(&mut w, 16, &[("page", 0.0)]);
        assert!(drawn.worked.contains("page") && drawn.taken.contains("page"), "laid out under «page» where the viewer put it: {:?}", drawn.worked);
    }

    #[test]
    fn it_subscribes_and_lists_then_starts_a_program_by_its_file() {
        let (mut w, sent) = window();
        assert_eq!(sent.borrow()[..2], [Request::Subscribe, Request::AppList]);
        let mut cx = Cx::default();
        w.press(&mut cx, Action::LaunchApp(1), false);
        assert_eq!(sent.borrow()[2], Request::Launch { name: "steam.desktop".into() });
        assert!(cx.requests().contains(&nova_app::Request::Close), "the window goes once a program starts");
    }

    #[test]
    fn the_menu_and_the_question_are_the_windows_own() {
        let (mut w, sent) = window();
        let mut cx = Cx::default();
        w.press(&mut cx, Action::LaunchApp(0), true);
        assert_eq!(w.menu.as_deref(), Some("paint.desktop"), "a right click opens the menu");
        w.press(&mut cx, Action::Apps(AppsAction::Hide(0)), false);
        assert_eq!(sent.borrow()[2], Request::HideApp { name: "paint.desktop".into(), hidden: true });
        w.press(&mut cx, Action::Apps(AppsAction::AskRemove(1)), false);
        assert_eq!(w.confirm.as_deref(), Some("steam.desktop"));
        // A new list in another order: the question stays with Steam.
        let app = |name: &str, file: &str| AppInfo { name: name.into(), file: file.into(), hidden: false, package: None, icon: None, app_id: String::new() };
        w.listed(vec![app("Steam", "steam.desktop"), app("Paint", "paint.desktop")], None, false);
        w.press(&mut cx, Action::LaunchApp(0), false);
        assert_eq!(sent.borrow().len(), 3, "no start while the question waits");
        w.press(&mut cx, Action::Apps(AppsAction::ConfirmRemove), false);
        assert_eq!(sent.borrow()[3], Request::RemoveApp { name: "steam.desktop".into() });
        w.press(&mut cx, Action::Apps(AppsAction::ShowHidden(true)), false);
        assert_eq!(sent.borrow()[4], Request::ShowHiddenApps { on: true });
    }

    // T40: remotely, with a client that takes `Hint::Wave`, the grid is
    // drawn at rest and the wave goes to the Mac as a hint, which draws it
    // with the launcher's own `Wave::of` and `launcher::cell`.
    mod wave {
        use super::*;
        use nova_app::prints::{theme, Mono};
        use nova_app::{Mode, Theme};
        use nova_paint::hint::{self, Face, Hint};
        use std::time::Duration;

        /// Eight columns: two rows for eleven programs.
        const SIZE: (f32, f32) = (1016.0, 480.0);
        const COLS: usize = 8;

        /// Eleven programs: «Диски» (one of NovaOS's own) fifth, the
        /// others a letter each.
        fn programs() -> Vec<AppInfo> {
            (0..11)
                .map(|i| AppInfo {
                    name: format!("Прога {i}"),
                    file: format!("p{i}.desktop"),
                    hidden: false,
                    package: None,
                    icon: None,
                    app_id: if i == 4 { "nova-disks".into() } else { String::new() },
                })
                .collect()
        }

        fn window(accepted: fn(HintKind) -> bool) -> ProgramsWindow {
            let mut w = ProgramsWindow::with(Box::new(Fake::default()), Icons::new(std::sync::Arc::new(|| {})));
            w.listed(programs(), None, false);
            w.accepted = accepted;
            w
        }

        fn wave_taken(kind: HintKind) -> bool {
            kind == HintKind::Wave
        }

        fn none_taken(_: HintKind) -> bool {
            false
        }

        /// The window drawn at `now` after what `out` already holds.
        fn draw(w: &mut ProgramsWindow, theme: &Theme, now: Instant, motion: bool, mut out: Vec<Prim>) -> Vec<Prim> {
            let look = Look { size: SIZE, theme, mode: Mode::Light, focused: true, scale: 1.0, now, motion, strip: None };
            w.draw(&look, &mut Mono, &mut out);
            out
        }

        /// [`draw`] while the frame's hints are recorded, as the scene of
        /// a window drawn remotely does: what it drew and the hints put.
        fn remote(w: &mut ProgramsWindow, theme: &Theme, now: Instant, motion: bool, out: Vec<Prim>) -> (Vec<Prim>, Vec<Hint>) {
            hint::record(|| draw(w, theme, now, motion, out))
        }

        /// The grid at rest: the window drawn locally once its wave is over.
        fn rest(theme: &Theme, t0: Instant) -> Vec<Prim> {
            let mut w = window(none_taken);
            draw(&mut w, theme, t0, true, Vec::new());
            draw(&mut w, theme, t0 + Duration::from_secs(2), true, Vec::new())
        }

        /// The cells the hint gives: each program's row and column, its
        /// icon at rest (its tile's plate `apps-{i}`) and the range of the
        /// frame from the first prim of the icon (as `launcher::cell` draws
        /// it at rest) to its name's text.
        fn cells(theme: &Theme, rest: &[Prim]) -> Vec<((u32, u32), u16, u16, RectF)> {
            let zone = RectF::new(0.0, 0.0, SIZE.0, SIZE.1);
            let input = ShellInput::bare(SIZE, zone, theme, Mode::Light, false);
            let a = &theme.apps;
            let tiles = [a.files.fill, a.editor.fill, a.monitor.fill, a.claude.fill, theme.accent.focus_on];
            let mut from = 0;
            programs()
                .iter()
                .enumerate()
                .map(|(i, app)| {
                    let id = format!("apps-{i}");
                    // The launcher's own faces (launcher.rs `letter_fill`, own_apps.rs).
                    let face = if i == 4 {
                        nova_shell_ui::launcher::Face::Own { icon: nova_paint::Icon::Hdd, fill: a.disks.fill, fg: a.disks.fg }
                    } else {
                        let letter = app.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                        nova_shell_ui::launcher::Face::Letter { letter, fill: tiles[app.name.bytes().map(usize::from).sum::<usize>() % tiles.len()] }
                    };
                    let rect = rest.iter().find_map(|p| match p {
                        Prim::Plate { id: plate, rect, .. } if *plate == id => Some(*rect),
                        _ => None,
                    });
                    let rect = rect.unwrap_or_else(|| panic!("the tile {id} is in the grid at rest"));
                    let icon = nova_shell_ui::launcher::cell(&input, &id, &face, rect, &mut Mono);
                    let at = (from..rest.len()).find(|&p| rest[p..].starts_with(&icon)).unwrap_or_else(|| panic!("the icon {id} at rest is in the grid"));
                    assert!(matches!(&rest[at + icon.len()], Prim::Text { .. }), "the name of {id} right after its icon");
                    from = at + icon.len() + 1;
                    ((at as u32, from as u32), (i / COLS) as u16, (i % COLS) as u16, rect)
                })
                .collect()
        }

        type Wave = (u32, u32, Vec<((u32, u32), u16, u16, RectF)>, bool);

        /// The one `Hint::Wave` put: its event, how long ago it began, its
        /// cells (range, row, column, icon) and whether each face is the
        /// program's: «Диски» its own, the others a letter.
        fn the_wave(hints: &[Hint]) -> Wave {
            let waves: Vec<&Hint> = hints.iter().filter(|h| matches!(h, Hint::Wave { .. })).collect();
            let [Hint::Wave { event, ago_ms, cells }] = waves[..] else { panic!("one Hint::Wave is put: {hints:?}") };
            let faces = cells.iter().enumerate().all(|(i, c)| if i == 4 { matches!(c.face, Face::Own { .. }) } else { matches!(c.face, Face::Letter { .. }) });
            (*event, *ago_ms, cells.iter().map(|c| (c.range, c.row, c.col, c.rect)).collect(), faces)
        }

        fn shifted(cells: &[((u32, u32), u16, u16, RectF)], by: u32) -> Vec<((u32, u32), u16, u16, RectF)> {
            cells.iter().map(|&((from, to), row, col, rect)| ((from + by, to + by), row, col, rect)).collect()
        }

        /// T40: remotely the grid is drawn at rest from its first frame on,
        /// and `Wave{event, ago_ms, cells}` is put with each frame while
        /// the wave runs: a cell per program in the order drawn, its row
        /// and column, its icon at rest, its face and its range in the
        /// frame's final list (after what the list held before the
        /// window's draw). The program asks for no frames of its own for
        /// it; once over, no hint. With less motion there is no wave.
        #[test]
        fn remote_draws_rest_and_hint() {
            let theme = theme();
            let t0 = Instant::now() + Duration::from_secs(3600);
            let rest = rest(&theme, t0);
            let expected = cells(&theme, &rest);
            assert_eq!((expected[7].1, expected[8].1, expected[8].2), (0, 1, 0), "two rows of eight");

            let mut w = window(wave_taken);
            let (drawn, hints) = remote(&mut w, &theme, t0, true, Vec::new());
            assert_eq!(drawn, rest, "the first frame: the grid at rest, not the wave's start");
            assert!(!w.animating(), "the Mac runs the wave: the program asks for no frames of its own");
            let (event, ago_ms, cells, faces) = the_wave(&hints);
            assert_eq!(ago_ms, 0, "the wave begins with the first frame");
            assert_eq!(cells, expected, "a cell per program: range, row, column, icon at rest");
            assert!(faces, "«Диски» wears its own face, the others a letter");

            let before = vec![Prim::Opacity(0.5), Prim::Opacity(0.25), Prim::Opacity(1.0)];
            let (drawn, hints) = remote(&mut w, &theme, t0 + Duration::from_millis(200), true, before.clone());
            assert_eq!((&drawn[..3], &drawn[3..]), (&before[..], &rest[..]), "in its middle at rest too, after what the list held");
            assert!(!w.animating());
            let (again, ago_ms, cells, _) = the_wave(&hints);
            assert_eq!((again, ago_ms), (event, 200), "the same event, 200 ms on");
            assert_eq!(cells, shifted(&expected, 3), "the ranges in the frame's final list");

            let over = t0 + Duration::from_secs_f32(AppsWave::SECS) + Duration::from_millis(20);
            let (drawn, hints) = remote(&mut w, &theme, over, true, Vec::new());
            assert_eq!(drawn, rest);
            assert!(!hints.iter().any(|h| matches!(h, Hint::Wave { .. })), "over: no hint: {hints:?}");

            let mut still = window(wave_taken);
            let (drawn, hints) = remote(&mut still, &theme, t0, false, Vec::new());
            assert_eq!(drawn, rest, "less motion: at rest");
            assert!(!hints.iter().any(|h| matches!(h, Hint::Wave { .. })), "less motion: no wave to hint: {hints:?}");
        }

        /// T40b: remotely the window asks for one frame at the wave's end
        /// (opened + [`AppsWave::SECS`]), from its first frame on, and that
        /// frame puts no `Wave` and asks for none more: else the daemon
        /// keeps the last `Wave` put and a Mac connecting later runs the
        /// icons in again. Locally and with less motion: no time to wake at.
        #[test]
        fn remote_asks_for_a_frame_at_the_end() {
            let theme = theme();
            let t0 = Instant::now() + Duration::from_secs(3600);
            let end = t0 + Duration::from_secs_f32(AppsWave::SECS);
            let mut w = window(wave_taken);
            assert_eq!(w.redraw_at(), None, "nothing drawn yet");
            remote(&mut w, &theme, t0, true, Vec::new());
            let at = w.redraw_at().expect("the first frame asks for one at the wave's end");
            assert!(at >= end && at <= end + Duration::from_millis(20), "at the wave's end: {:?} after it", at.saturating_duration_since(end));
            remote(&mut w, &theme, t0 + Duration::from_millis(200), true, Vec::new());
            assert_eq!(w.redraw_at(), Some(at), "the same end in its middle");
            assert!(!w.animating(), "no frames before it");
            let (_, hints) = remote(&mut w, &theme, at, true, Vec::new());
            assert!(!hints.iter().any(|h| matches!(h, Hint::Wave { .. })), "the frame at the end puts no Wave: {hints:?}");
            assert_eq!(w.redraw_at(), None, "and asks for no more");

            let mut local = window(none_taken);
            remote(&mut local, &theme, t0, true, Vec::new());
            assert!(local.animating() && local.redraw_at().is_none(), "the wave drawn here asks for frames, not a time");
            let mut still = window(wave_taken);
            remote(&mut still, &theme, t0, false, Vec::new());
            assert_eq!(still.redraw_at(), None, "less motion: no wave to end");
        }

        /// T40: remotely, with a client that does not take `Hint::Wave` (an
        /// older one, or one that took other kinds), the program runs the
        /// wave itself, frame by frame as locally, and puts no hint of it.
        #[test]
        fn no_wave_kind_waves_itself() {
            let theme = theme();
            let t0 = Instant::now() + Duration::from_secs(3600);
            let (mut local, mut w) = (window(none_taken), window(none_taken));
            for ms in [0, 100, 250] {
                let now = t0 + Duration::from_millis(ms);
                let (drawn, hints) = remote(&mut w, &theme, now, true, Vec::new());
                assert_eq!(drawn, draw(&mut local, &theme, now, true, Vec::new()), "{ms} ms: the wave's own frame");
                assert!(!hints.iter().any(|h| matches!(h, Hint::Wave { .. })), "{ms} ms: no Hint::Wave: {hints:?}");
                assert!(w.animating(), "{ms} ms: frames come while it runs");
            }
        }
    }
}

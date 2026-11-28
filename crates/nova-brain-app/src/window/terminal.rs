// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's side of «Терминал»: a press on the screen gives it the
//! keys, and selects as a terminal does (a drag, a double click a word, a
//! triple a line) — unless the programs asked for the mouse (htop, vim with
//! `mouse=a`; Shift still selects). With the keys, every key goes to the
//! programs as xterm sends it ([`nova_term_view::keys`]): Ctrl+C
//! interrupts, Esc and arrows reach vim. Copy and paste are foot's
//! Ctrl+Shift+C and Ctrl+Shift+V; in macOS mode the compositor sends ⌘C
//! and ⌘V as those, because the window says its field is a terminal
//! (`text_purpose`). Dictation types into the shell. The wheel scrolls the
//! history, or on the alternate screen sends arrows (xterm's alternate
//! scroll) or the programs' mouse wheel.
//!
//! The cursor blinks only while the pane has the keys and the window is
//! focused, and stops after a while without keys, as GNOME's
//! `cursor-blink-timeout`: an idle window wakes for nothing.

use super::{clip::Place, BrainWindow, Focus};
use crate::ui::{BrainAction, TERMINAL};
use nova_anim::RectF;
use nova_app::{Cx, KeyEvent, ScrollSource};
use nova_brain::terminal::Mark;
use nova_term_view::keys::{self, Button, Key, Mods, MouseAct};
use std::time::{Duration, Instant};

/// Half a blink: on this long, off this long (foot's and GNOME's 1.2 s
/// cycle is close; 0.5 s is xterm's and macOS Terminal's).
const BLINK: Duration = Duration::from_millis(500);
/// The cursor stops blinking (and the window stops waking for it) this
/// long after the last key: GNOME's `cursor-blink-timeout` default. A
/// cursor that stopped is drawn, so nothing is lost.
const BLINK_FOR: Duration = Duration::from_secs(10);

/// What the window keeps for the terminal between events.
#[derive(Debug)]
pub(super) struct Input {
    /// A press on the screen is selecting (the left button is down).
    selecting: bool,
    /// A press went to the programs' mouse: its release and drag go too.
    reporting: bool,
    /// The last key, paste or press: the cursor blinks from it.
    since: Instant,
    /// The window has the keyboard.
    pub(super) window: bool,
    /// What the touchpad scrolled on the alternate screen short of a line.
    rest: f32,
}

impl Default for Input {
    fn default() -> Self {
        Self { selecting: false, reporting: false, since: Instant::now(), window: false, rest: 0.0 }
    }
}

impl BrainWindow {
    /// The terminal has the keys: it was clicked last and is drawn (a
    /// window too narrow for the panes hides it, and the draft takes them).
    pub(super) fn terminal_has_keys(&self) -> bool {
        self.focus == Focus::Terminal && self.app.layout.is_open(TERMINAL) && self.hits.iter().any(|h| h.action == BrainAction::Pane(TERMINAL, crate::ui::TERMINAL_SCREEN.into()))
    }

    /// Before a frame: whether the pane has the keys and the cursor shows.
    /// Programs that asked to hear focus (1004: vim's autoread, tmux) are
    /// told when it comes and goes.
    pub(super) fn terminal_frame(&mut self, now: Instant) {
        let keys = self.terminal_has_keys() && self.term.window;
        if keys != self.app.terminals.focused {
            if let Some(tab) = self.app.terminals.tab() {
                let modes = tab.session.screen().modes();
                if let Some(bytes) = keys::focus(keys, &modes) {
                    tab.session.send(bytes.to_vec());
                }
            }
        }
        let since = now.saturating_duration_since(self.term.since);
        let on = !self.app.terminals.blinking || since >= BLINK_FOR || (since.as_millis() / BLINK.as_millis()).is_multiple_of(2);
        self.app.terminals.focused = keys;
        self.app.terminals.cursor_on = on;
    }

    /// When the cursor blinks next, while it blinks.
    pub(super) fn terminal_blink_at(&self) -> Option<Instant> {
        let t = &self.app.terminals;
        let since = Instant::now().saturating_duration_since(self.term.since);
        if !(t.focused && t.blinking && since < BLINK_FOR && t.tab().is_some_and(|t| t.ended().is_none())) {
            return None;
        }
        let half = BLINK.as_millis();
        Some(self.term.since + Duration::from_millis(((since.as_millis() / half + 1) * half) as u64))
    }

    /// Where the input method should look: the cursor's cell.
    pub(super) fn terminal_field(&self) -> Option<RectF> {
        if !self.terminal_has_keys() {
            return None;
        }
        let g = self.app.terminals.geometry?;
        Some(g.cursor.map_or(RectF::new(g.x, g.y, g.w, g.line), |(col, row)| RectF::new(g.x + col as f32 * g.cell, g.y + row as f32 * g.line - g.shift, g.cell, g.line)))
    }

    /// `pane` was just opened or closed from the title row. An opened
    /// terminal takes the keys at once, as Claude Code's does: a person who
    /// opens it types into it next (seen live 2026-10-27: the keys went to
    /// the draft and on to the agent). A closed one gives them back to the
    /// draft. Other panes leave the keys where they are.
    pub(super) fn pane_toggled(&mut self, pane: nova_brain::layout::PaneId) {
        if pane != TERMINAL {
            return;
        }
        if self.app.layout.is_open(TERMINAL) {
            self.focus = Focus::Terminal;
            self.selection.clear();
            self.app.composer.draft.deselect();
            self.term.since = Instant::now();
        } else if self.focus == Focus::Terminal {
            self.focus = Focus::Draft;
        }
    }

    /// A left press on the screen, `clicks` in a row; `shift`: select even
    /// when the programs take the mouse.
    pub(super) fn terminal_press(&mut self, pos: (f32, f32), clicks: u32, shift: bool) {
        self.focus = Focus::Terminal;
        self.selection.clear();
        self.app.composer.draft.deselect();
        self.term.since = Instant::now();
        let Some(g) = self.app.terminals.geometry else { return };
        let Some(tab) = self.app.terminals.tab_mut() else { return };
        let screen = tab.session.screen();
        let (modes, (cols, rows)) = (screen.modes(), screen.size());
        if !shift {
            if let Some(bytes) = g.cell_at(pos).and_then(|(c, r)| keys::mouse(MouseAct::Press, Button::Left, c, r, Mods::default(), &modes)) {
                drop(screen);
                tab.session.send(bytes);
                self.term.reporting = true;
                return;
            }
        }
        let at = g.mark(pos, cols, rows);
        tab.selection = match clicks {
            1 => {
                self.term.selecting = true;
                match tab.selection {
                    Some((from, _)) if shift => Some((from, at)),
                    _ => Some((at, at)),
                }
            }
            2 => {
                let (a, b) = screen.word(at.spot(g.history));
                Some((Mark::at(a, g.history), Mark::at(b, g.history)))
            }
            _ => Some((Mark { line: at.line, col: 0 }, Mark { line: at.line, col: cols.saturating_sub(1) })),
        };
    }

    /// The pointer moved with the left button down: true when it changed
    /// something to draw.
    pub(super) fn terminal_drag(&mut self, pos: (f32, f32)) -> bool {
        let Some(g) = self.app.terminals.geometry else { return false };
        let Some(tab) = self.app.terminals.tab_mut() else { return false };
        if self.term.reporting {
            let modes = tab.session.screen().modes();
            if let Some(bytes) = g.cell_at(pos).and_then(|(c, r)| keys::mouse(MouseAct::Motion(Some(Button::Left)), Button::Left, c, r, Mods::default(), &modes)) {
                tab.session.send(bytes);
            }
            return false;
        }
        if !self.term.selecting {
            return false;
        }
        let (cols, rows) = tab.session.screen().size();
        let at = g.mark(pos, cols, rows);
        match &mut tab.selection {
            Some((_, head)) if *head != at => {
                *head = at;
                true
            }
            _ => false,
        }
    }

    pub(super) fn terminal_release(&mut self, pos: (f32, f32)) {
        let g = self.app.terminals.geometry;
        let Some(tab) = self.app.terminals.tab_mut() else { return };
        if std::mem::take(&mut self.term.reporting) {
            let modes = tab.session.screen().modes();
            if let Some(bytes) = g.and_then(|g| g.cell_at(pos)).and_then(|(c, r)| keys::mouse(MouseAct::Release, Button::Left, c, r, Mods::default(), &modes)) {
                tab.session.send(bytes);
            }
        }
        // A click without a drag selects nothing.
        if std::mem::take(&mut self.term.selecting) && tab.selection.is_some_and(|(a, b)| a == b) {
            tab.selection = None;
        }
    }

    /// The wheel over the screen: true when the programs took it (the
    /// alternate screen, their mouse); otherwise the pane's scroll moves
    /// through the history.
    pub(super) fn terminal_wheel(&mut self, pos: (f32, f32), dy: f32, source: ScrollSource) -> bool {
        let Some(g) = self.app.terminals.geometry else { return false };
        let Some(tab) = self.app.terminals.tab_mut() else { return false };
        let modes = tab.session.screen().modes();
        let wanted = modes.mouse != nova_term_view::Mouse::None || (modes.alt_screen && modes.alternate_scroll);
        if !wanted {
            return false;
        }
        // A notch is three lines, as in foot and xterm; a touchpad moves
        // a line per line's height.
        let lines = match source {
            // A sideways notch (dy 0) turns nothing: `0.0.signum()` is 1.0 (#2513).
            ScrollSource::Wheel if dy == 0.0 => 0.0,
            ScrollSource::Wheel => dy.signum() * 3.0,
            _ => {
                self.term.rest += dy / g.line;
                let whole = self.term.rest.trunc();
                self.term.rest -= whole;
                whole
            }
        };
        let (col, row) = g.cell_at(pos).unwrap_or((0, 0));
        for _ in 0..lines.abs() as usize {
            let bytes = if modes.mouse != nova_term_view::Mouse::None {
                let button = if lines < 0.0 { Button::WheelUp } else { Button::WheelDown };
                keys::mouse(MouseAct::Press, button, col, row, Mods::default(), &modes).unwrap_or_default()
            } else {
                keys::key(if lines < 0.0 { Key::Up } else { Key::Down }, Mods::default(), None, &modes)
            };
            tab.session.send(bytes);
        }
        true
    }

    /// A key while the pane has the keys: true when the terminal took it.
    pub(super) fn terminal_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if !self.terminal_has_keys() {
            return false;
        }
        let Some(tab) = self.app.terminals.tab_mut() else { return false };
        let m = k.mods;
        if m.ctrl && m.shift {
            if let nova_app::Key::Char(c) = k.key {
                match nova_edit::latin(c) {
                    'c' => {
                        if let Some(text) = tab.selected() {
                            cx.copy(text);
                        }
                        return true;
                    }
                    'v' => {
                        self.clip(cx, Place::Terminal, Some(nova_brain::Effect::Paste));
                        return true;
                    }
                    _ => {}
                }
            }
        }
        let rows = tab.session.screen().size().1;
        if m.shift && matches!(k.key, nova_app::Key::PageUp | nova_app::Key::PageDown) && !tab.session.screen().modes().alt_screen {
            let page = (rows.saturating_sub(1)).max(1) as f32 * crate::ui::TERMINAL_LINE;
            tab.scroll += if k.key == nova_app::Key::PageUp { -page } else { page };
            tab.bottom = false;
            cx.redraw();
            return true;
        }
        let Some(key) = term_key(&k.key, m.ctrl) else { return true };
        let modes = tab.session.screen().modes();
        let mods = Mods { ctrl: m.ctrl, alt: m.alt, shift: m.shift };
        let text = nova_app::input::typed(k.text.clone());
        tab.session.send(keys::key(key, mods, text.as_deref(), &modes));
        self.typed(cx);
        true
    }

    /// Text for the programs: a paste (bracketed when they asked), or
    /// dictation; true when the terminal took it.
    pub(super) fn terminal_text(&mut self, cx: &mut Cx, text: &str, paste: bool) -> bool {
        if !self.terminal_has_keys() {
            return false;
        }
        let Some(tab) = self.app.terminals.tab_mut() else { return false };
        let modes = tab.session.screen().modes();
        tab.session.send(if paste { keys::paste(text, &modes) } else { text.as_bytes().to_vec() });
        self.typed(cx);
        true
    }

    /// After a key: the view goes to the bottom, the selection goes, the
    /// cursor stays lit.
    fn typed(&mut self, cx: &mut Cx) {
        self.term.since = Instant::now();
        if let Some(tab) = self.app.terminals.tab_mut() {
            tab.bottom = true;
            tab.scroll = tab.last_max;
            tab.selection = None;
        }
        cx.redraw();
    }

    /// A press over the screen, as `act` hands it.
    pub(super) fn terminal_act(&mut self, action: &BrainAction, pos: (f32, f32), clicks: u32, extend: bool) -> bool {
        match action {
            BrainAction::Pane(id, what) if *id == TERMINAL && what == crate::ui::TERMINAL_SCREEN => {
                self.terminal_press(pos, clicks, extend);
                true
            }
            _ => false,
        }
    }
}

/// The terminal's key for a key of the window; Ctrl letters as a Latin
/// layout has them (Ctrl+С on a Russian layout is Ctrl+C).
fn term_key(key: &nova_app::Key, ctrl: bool) -> Option<Key> {
    use nova_app::Key as K;
    Some(match *key {
        K::Char(c) if ctrl => Key::Char(nova_edit::latin(c)),
        K::Char(c) => Key::Char(c),
        K::Space => Key::Char(' '),
        K::Enter => Key::Enter,
        K::Tab => Key::Tab,
        K::Backspace => Key::Backspace,
        K::Escape => Key::Escape,
        K::Up => Key::Up,
        K::Down => Key::Down,
        K::Left => Key::Left,
        K::Right => Key::Right,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::Delete => Key::Delete,
        K::F(n) => Key::F(n),
        K::Other => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::tests::window;
    use crate::window::Launch;
    use nova_app::{App, Event, Prim, Request};
    use nova_brain::terminal::Keeper;
    use std::path::PathBuf;

    /// This build's keeper (the workspace's tests are built with its
    /// binaries); a test without one says so and passes.
    fn keeper() -> Option<PathBuf> {
        let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
        let exe = target.join("debug/nova-keeper");
        if exe.exists() {
            Some(exe)
        } else {
            eprintln!("no {} (cargo build -p nova-keeper): skipped", exe.display());
            None
        }
    }

    /// Sessions of a test of their own: never the user's terminals.
    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            for s in nova_keep::sessions_in(&self.0) {
                let _ = nova_keep::request(&self.0, s.id, &nova_keep::Request::Kill);
            }
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A frame wide enough for the panes beside the transcript.
    fn draw(w: &mut BrainWindow, f: &nova_app::prints::Frames) -> Vec<Prim> {
        let look = nova_app::Look { size: (1400.0, 800.0), theme: f.theme(), mode: nova_app::Mode::Light, focused: true, scale: 1.0, now: Instant::now(), motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    struct Mono;
    impl nova_app::Measure for Mono {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.6
        }
    }

    fn with_keeper(w: &mut BrainWindow, exe: &std::path::Path, dir: &Dir) {
        w.app.terminals.keeper = Keeper { exe: exe.into(), dir: dir.0.clone(), shell: vec!["sh".into()] };
        w.app.new_chat.cwd = "/".into();
    }

    /// Draw until the screen shows `what` (the reader wakes nobody here:
    /// the test pumps as the window's wake would).
    fn shows(w: &mut BrainWindow, f: &nova_app::prints::Frames, what: &str) -> Vec<Prim> {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            w.wake(&mut Cx::default());
            let prims = draw(w, f);
            if prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains(what))) {
                return prims;
            }
            if Instant::now() >= until {
                let rows: Vec<String> = w.app.terminals.tab().map(|t| t.session.screen().view().rows.iter().map(|r| r.text()).collect()).unwrap_or_default();
                panic!("{what:?} never showed; the screen:\n{}", rows.join("\n"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn press_key(w: &mut BrainWindow, key: nova_app::Key, text: Option<&str>, mods: nova_app::Mods) -> Cx {
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Key(KeyEvent { key, mods, text: text.map(String::from), repeat: false }));
        cx
    }

    fn type_line(w: &mut BrainWindow, line: &str) {
        for c in line.chars() {
            let key = if c == ' ' { nova_app::Key::Space } else { nova_app::Key::Char(c) };
            press_key(w, key, Some(&c.to_string()), Default::default());
        }
        press_key(w, nova_app::Key::Enter, None, Default::default());
    }

    fn screen_spot(w: &BrainWindow) -> (f32, f32) {
        let h = w.hits.iter().find(|h| h.action == BrainAction::Pane(TERMINAL, crate::ui::TERMINAL_SCREEN.into())).expect("the screen is drawn");
        (h.rect.x + 40.0, h.rect.y + 20.0)
    }

    #[test]
    fn opening_the_terminal_gives_it_the_keys_and_closing_gives_them_back() {
        let (mut w, _) = window("terminal-focus", &Launch::default());
        assert_eq!(w.focus, Focus::Draft);
        w.app.layout.toggle(TERMINAL);
        w.pane_toggled(TERMINAL);
        assert_eq!(w.focus, Focus::Terminal, "opened: typing goes to the shell");
        w.app.layout.toggle(nova_brain::layout::PaneId("changes"));
        w.pane_toggled(nova_brain::layout::PaneId("changes"));
        assert_eq!(w.focus, Focus::Terminal, "another pane leaves the keys where they are");
        w.app.layout.toggle(TERMINAL);
        w.pane_toggled(TERMINAL);
        assert_eq!(w.focus, Focus::Draft, "closed: the draft has them again");
    }

    #[test]
    fn the_pane_runs_a_shell_that_takes_keys_copies_and_outlives_the_window() {
        let Some(exe) = keeper() else { return };
        let dir = Dir(std::env::temp_dir().join(format!("nova-brain-term-{}", std::process::id())));
        let (mut w, f) = window("terminal", &Launch::default());
        with_keeper(&mut w, &exe, &dir);
        w.app.layout.toggle(TERMINAL);
        draw(&mut w, &f);
        // A folder with no terminals gets a shell; a click gives it the keys.
        shows(&mut w, &f, "$");
        let at = screen_spot(&w);
        w.event(&mut Cx::default(), Event::Press { pos: at, button: nova_app::Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut Cx::default(), Event::Release { pos: at, button: nova_app::Button::Left, mods: Default::default() });
        assert_eq!(w.focus, Focus::Terminal);
        draw(&mut w, &f);
        assert_eq!(w.text_purpose(), nova_app::TextPurpose::Terminal, "the compositor learns it is a terminal");
        assert!(w.text_field().is_some());
        type_line(&mut w, "printf 'x%sy\\n' 42");
        shows(&mut w, &f, "x42y");
        assert_eq!(w.app.composer.draft.text(), "", "the keys went to the shell, not the draft");

        // Ctrl+C interrupts what runs; Ctrl+Shift+C copies a double-clicked word.
        // The interrupt goes once sleep runs: the line on screen (echoed by
        // the tty) and the shell gone quiet a moment later.
        type_line(&mut w, "sleep 100");
        shows(&mut w, &f, "$ sleep 100");
        std::thread::sleep(Duration::from_millis(300));
        let ctrl = nova_app::Mods { ctrl: true, ..Default::default() };
        press_key(&mut w, nova_app::Key::Char('c'), None, ctrl);
        // Keys typed ahead of the interrupt go with it (the tty flushes its
        // input on ^C): the next line waits for the prompt.
        let until = Instant::now() + Duration::from_secs(10);
        while !w.app.terminals.tab().is_some_and(|t| t.session.screen().view().rows.iter().map(|r| r.text()).rfind(|r| !r.is_empty()).is_some_and(|r| r == "$")) {
            assert!(Instant::now() < until, "the prompt came back");
            std::thread::sleep(Duration::from_millis(20));
        }
        type_line(&mut w, "echo after-$((6*7))");
        let prims = shows(&mut w, &f, "after-42");
        let g = w.app.terminals.geometry.expect("drawn");
        let (pos, _) = prims.iter().rev().find_map(|p| match p { Prim::Text { pos, text, .. } if text.contains("after-42") && !text.contains("echo") => Some((*pos, text.clone())), _ => None }).expect("the output line");
        let word = (pos.0 + 2.0 * g.cell, pos.1 + 4.0);
        w.event(&mut Cx::default(), Event::Press { pos: word, button: nova_app::Button::Left, clicks: 2, mods: Default::default() });
        w.event(&mut Cx::default(), Event::Release { pos: word, button: nova_app::Button::Left, mods: Default::default() });
        let cx = press_key(&mut w, nova_app::Key::Char('C'), None, nova_app::Mods { ctrl: true, shift: true, ..Default::default() });
        assert_eq!(cx.requests(), [Request::Copy("after-42".into())]);
        let cx = press_key(&mut w, nova_app::Key::Char('V'), None, nova_app::Mods { ctrl: true, shift: true, ..Default::default() });
        assert_eq!(cx.requests(), [Request::Paste], "Ctrl+Shift+V reads the clipboard");
        w.event(&mut Cx::default(), Event::Paste("echo pasted\n".into()));
        shows(&mut w, &f, "pasted");

        // The window closes; the next one finds the shell as it was.
        let id = w.app.terminals.tab().and_then(|t| t.session.id()).expect("a session");
        drop(w);
        let (mut w, f) = window("terminal-again", &Launch::default());
        with_keeper(&mut w, &exe, &dir);
        w.app.layout.toggle(TERMINAL);
        draw(&mut w, &f);
        shows(&mut w, &f, "after-42");
        assert_eq!(w.app.terminals.tabs.len(), 1, "the same tab, no new shell");
        assert_eq!(w.app.terminals.tab().and_then(|t| t.session.id()), Some(id));

        // «+» opens another tab; its × ends it.
        crate::ui::pane_act(&mut w.app, TERMINAL, "new");
        assert_eq!((w.app.terminals.tabs.len(), w.app.terminals.active), (2, 1));
        crate::ui::pane_act(&mut w.app, TERMINAL, "close:1");
        assert_eq!(w.app.terminals.tabs.len(), 1);
    }

    #[test]
    fn an_idle_terminal_wakes_nobody() {
        let Some(exe) = keeper() else { return };
        let dir = Dir(std::env::temp_dir().join(format!("nova-brain-term-idle-{}", std::process::id())));
        let (mut w, f) = window("terminal-idle", &Launch::default());
        with_keeper(&mut w, &exe, &dir);
        w.app.layout.toggle(TERMINAL);
        draw(&mut w, &f);
        shows(&mut w, &f, "$");
        // The pane is open but has no keys: nothing to blink, nothing due.
        std::thread::sleep(Duration::from_millis(200));
        w.wake(&mut Cx::default());
        draw(&mut w, &f);
        assert!(!w.app.pump_terminals(), "no output, nothing new");
        assert_eq!(w.redraw_at(), None);
        assert!(!w.animating());
        // With the keys the cursor blinks, and stops a while after the last key.
        w.focus = Focus::Terminal;
        draw(&mut w, &f);
        let next = w.redraw_at().expect("blinking");
        assert!(next <= Instant::now() + BLINK);
        w.term.since = Instant::now() - BLINK_FOR;
        draw(&mut w, &f);
        assert_eq!(w.redraw_at(), None, "a cursor left alone stops blinking");
        assert!(w.app.terminals.cursor_on, "and stays lit");
    }

    /// A sideways wheel (a tilted wheel, Shift+wheel) over a program on the
    /// alternate screen is no vertical turn: it sends the program nothing
    /// (#2513; `0.0f32.signum()` is 1.0, so it used to send three ↓).
    #[test]
    fn a_sideways_wheel_sends_no_arrows() {
        let Some(exe) = keeper() else { return };
        let dir = Dir(std::env::temp_dir().join(format!("nova-brain-term-sideways-{}", std::process::id())));
        let (mut w, f) = window("terminal-sideways", &Launch::default());
        with_keeper(&mut w, &exe, &dir);
        w.app.layout.toggle(TERMINAL);
        draw(&mut w, &f);
        shows(&mut w, &f, "$");
        let at = screen_spot(&w);
        w.event(&mut Cx::default(), Event::Press { pos: at, button: nova_app::Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut Cx::default(), Event::Release { pos: at, button: nova_app::Button::Left, mods: Default::default() });
        draw(&mut w, &f);
        assert!(w.terminal_text(&mut Cx::default(), "printf '\\033[?1049hALT\\n'; cat -v | sed 's/^/got:/'\n", false));
        shows(&mut w, &f, "ALT");
        let modes = w.app.terminals.tab().expect("a tab").session.screen().modes();
        assert!(modes.alt_screen && modes.alternate_scroll, "the alternate screen with xterm's alternate scroll");
        // dx only, as the seat sends a sideways notch.
        let scroll = Event::Scroll { pos: at, dx: 15.0, dy: 0.0, mods: Default::default(), source: nova_app::ScrollSource::Wheel, time: 1000, stop: false };
        w.event(&mut Cx::default(), scroll);
        assert!(w.terminal_text(&mut Cx::default(), "END\n", false));
        // The line as cat read it (sed marks it apart from the tty's echo): arrows would be `^[[B`.
        shows(&mut w, &f, "got:");
        let seen: Vec<String> = w.app.terminals.tab().expect("a tab").session.screen().view().rows.iter().map(|r| r.text()).collect();
        let got = seen.iter().find(|r| r.starts_with("got:")).expect("cat's line");
        assert_eq!(got, "got:END", "the sideways wheel reached cat as keys:\n{}", seen.join("\n"));
    }

    #[test]
    fn ctrl_letters_are_latin_on_any_layout() {
        assert_eq!(term_key(&nova_app::Key::Char('с'), true), Some(Key::Char('c')), "Ctrl+С on a Russian layout");
        assert_eq!(term_key(&nova_app::Key::Char('с'), false), Some(Key::Char('с')), "typed as it is");
        assert_eq!(term_key(&nova_app::Key::Other, false), None, "a modifier alone sends nothing");
        let bytes = keys::key(term_key(&nova_app::Key::Char('с'), true).unwrap(), Mods { ctrl: true, ..Default::default() }, None, &Default::default());
        assert_eq!(bytes, [0x03]);
    }
}

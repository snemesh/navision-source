// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Терминал», as Claude Code's terminal pane: the session's folder in a
//! shell, tabs in the pane's head (an agent's command gets one: `cargo
//! test`), «+» for a new one, «Развернуть» for the whole column. The
//! screen is a dark card, as in the mockup (`design/brain/index.html`,
//! `.term`). What runs is the model's ([`nova_brain::terminal`]); drawing
//! sizes the screen to the card and takes its view; the keys, the mouse
//! and the clipboard are the window's (`window/terminal.rs`).

mod screen;

use crate::words::ui as w;
use super::{BrainAction, Pane, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::layout::PaneId;
use nova_brain::terminal::{Geometry, TERMINAL};
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

pub(super) struct Terminal;

pub(crate) const ID: PaneId = TERMINAL;

/// What a click on the screen says: the window takes it (focus,
/// selection, the programs' mouse).
pub(crate) const SCREEN: &str = "screen";

/// A line of the screen, px: Shift+Page Up scrolls by them.
pub(crate) const LINE: f32 = screen::LINE;

/// The card's margins (the mockup's `.term`: `margin: 0 16px 14px`,
/// `padding: 10px 12px`).
const MARGIN: f32 = 16.0;
const BOTTOM: f32 = 14.0;
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 10.0;
/// A tab in the head (the mockup's `.tab`), its widest, and an icon button.
const TAB: f32 = 26.0;
const TAB_MAX: f32 = 150.0;
const ICON: f32 = 28.0;

impl Pane for Terminal {
    fn id(&self) -> PaneId {
        ID
    }
    fn title(&self) -> &'static str {
        nova_brain::words::chat::terminal()
    }
    fn icon(&self) -> Icon {
        Icon::Terminal
    }
    fn name(&self, app: &BrainApp, what: &str) -> String {
        let labels = app.terminals.labels();
        let label = |i: &str| i.parse::<usize>().ok().and_then(|i| labels.get(i).cloned()).unwrap_or_else(|| self.title().to_string());
        match what.split_once(':') {
            Some(("tab", i)) => label(i),
            Some(("close", i)) => w::close_named(&label(i)),
            _ if what == "new" => w::new_terminal().into(),
            _ if what == "wide" && app.terminals.wide => w::narrow_terminal().into(),
            _ if what == "wide" => w::widen_terminal().into(),
            _ => self.title().into(),
        }
    }
    fn wide(&self, app: &BrainApp) -> bool {
        app.terminals.wide
    }
    fn offset<'a>(&self, app: &'a mut BrainApp) -> Option<&'a mut f32> {
        app.terminals.tab_mut().map(|t| &mut t.scroll)
    }
    fn act(&self, app: &mut BrainApp, what: &str) {
        let t = &mut app.terminals;
        match what.split_once(':') {
            Some(("tab", i)) => t.active = i.parse().unwrap_or(t.active).min(t.tabs.len().saturating_sub(1)),
            Some(("close", i)) => t.close(i.parse().unwrap_or(usize::MAX)),
            _ if what == "new" => app.open_terminal(Vec::new()),
            _ if what == "wide" => t.wide = !t.wide,
            _ => {}
        }
    }

    /// The tabs, then «+» and «Развернуть» left of the pane's ×.
    fn head(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) -> bool {
        let y = r.y + (r.h - ICON) / 2.0;
        let wide = RectF::new(r.x + r.w - ICON, y, ICON, ICON);
        let new = RectF::new(wide.x - ICON - 2.0, y, ICON, ICON);
        icon(b, new, Icon::Plus, BrainAction::Pane(ID, "new".into()));
        icon(b, wide, Icon::Max, BrainAction::Pane(ID, "wide".into()));
        let mut x = r.x + 10.0;
        let room = new.x - 6.0;
        let ty = r.y + (r.h - TAB) / 2.0;
        let labels = app.terminals.labels();
        let labels = if labels.is_empty() { vec![self.title().to_string()] } else { labels };
        for (i, label) in labels.iter().enumerate() {
            let on = i == app.terminals.active;
            let st = b.ts(13.0, 400, if on { b.text1() } else { b.text2() });
            // The active tab's × closes it.
            let close = if on && !app.terminals.tabs.is_empty() { 18.0 } else { 0.0 };
            let text = m.ellipsize(label, TAB_MAX - 20.0 - close, &st);
            let w = (m.text_width(&text, &st) + 20.0 + close).min(room - x);
            if w < 40.0 {
                break;
            }
            let tab = RectF::new(x, ty, w, TAB);
            if on {
                b.selfrost("term-tab", tab, 7.0);
            }
            b.line(x + 10.0, ty, TAB, text, st);
            b.hit(tab, BrainAction::Pane(ID, format!("tab:{i}")));
            if close > 0.0 {
                let c = RectF::new(tab.x + tab.w - 22.0, ty + 5.0, 16.0, 16.0);
                b.icon(RectF::new(c.x + 4.0, c.y + 4.0, 8.0, 8.0), Icon::Close, b.text2());
                b.hit(c, BrainAction::Pane(ID, format!("close:{i}")));
            }
            x += w + 2.0;
        }
        true
    }

    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
        app.want_terminals();
        let card = RectF::new(r.x + MARGIN, r.y, r.w - 2.0 * MARGIN, r.h - BOTTOM);
        if card.w < 60.0 || card.h < 40.0 {
            return;
        }
        let theme = b.theme;
        let t = &theme.terminal;
        let bg = t.screen[b.dark as usize];
        let ring = b.p.line;
        b.plate("term-card", card, PlateStyle { ring, ..PlateStyle::fill(12.0, bg, bg) });
        b.hit(card, BrainAction::Pane(ID, SCREEN.into()));
        let inner = RectF::new(card.x + PAD_X, card.y + PAD_Y, card.w - 2.0 * PAD_X, card.h - 2.0 * PAD_Y);
        let st = b.mono(screen::SIZE, t.text);
        let cell = m.text_width("0", &st).max(1.0);
        let (cols, rows) = ((inner.w / cell).floor().max(2.0) as u16, (inner.h / screen::LINE).floor().max(1.0) as u16);
        let terms = &mut app.terminals;
        terms.grid = (cols, rows);
        let (focused, cursor_on) = (terms.focused, terms.cursor_on);
        let Some(tab) = terms.tabs.get_mut(terms.active) else {
            terms.geometry = None;
            let word = if terms.listing() { w::opening_terminal() } else { w::no_terminals() };
            let st = b.ts(13.0, 400, t.title_secondary);
            b.line(inner.x, inner.y, screen::LINE, word, st);
            return;
        };
        tab.session.resize(cols, rows);
        let ended = tab.ended();
        let mut s = tab.session.screen();
        // The view's scroll: from the top of the history, px. One that
        // was at the bottom stays there as output comes.
        let history = s.history();
        let max = history as f32 * screen::LINE;
        if tab.bottom && tab.scroll >= tab.last_max - 0.5 {
            tab.scroll = max;
        }
        tab.scroll = tab.scroll.clamp(0.0, max);
        tab.last_max = max;
        tab.bottom = tab.scroll >= max - 0.5;
        let up = (max - tab.scroll) / screen::LINE;
        let lines_up = (up - 0.001).ceil().max(0.0) as usize;
        s.scroll_to(lines_up);
        let view = s.view();
        drop(s);
        let shift = (lines_up as f32 - up).max(0.0) * screen::LINE;
        let g = Geometry { x: inner.x, y: inner.y, w: inner.w, h: inner.h, cell, line: screen::LINE, shift, history: view.history, offset: view.offset, cursor: view.cursor.map(|c| (c.col, c.row)) };
        let pal = screen::Palette { ansi: &t.ansi, fg: t.text, bg, cursor: t.prompt, selection: t.prompt.with_alpha(0.35) };
        let selection = tab.selection;
        terms.geometry = Some(g);
        terms.blinking = view.cursor.is_some_and(|c| c.blinking);
        screen::draw(b, &view, &g, &pal, selection, focused && cursor_on && ended.is_none());
        if let Some(why) = ended {
            let st = b.ts(12.0, 500, t.title_secondary);
            let w = m.text_width(&why, &st) + 20.0;
            let at = RectF::new(card.x + card.w - w - 10.0, card.y + card.h - 32.0, w, 24.0);
            let fill = t.control.with_alpha(0.12);
            b.plate("term-ended", at, PlateStyle::fill(12.0, fill, fill));
            b.line(at.x + 10.0, at.y, at.h, why, st);
        }
    }
}

fn icon(b: &mut B, r: RectF, icon: Icon, action: BrainAction) {
    let c = b.text2();
    b.icon(RectF::new(r.x + 8.0, r.y + 8.0, 12.0, 12.0), icon, c);
    b.hit(r, action);
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Настроить» page in place of the chat, as Claude Code's Customize,
//! `/plugin` and `/mcp`: what Claude Code gets in the shown chat's folder
//! ([`nova_brain::kit`]) under three tabs, each drawn by its own module —
//! [`skills`], [`plugins`], [`servers`] — and the card of an install being
//! checked ([`vet`]) over them. This module draws the frame (title, the
//! folder, the tabs) and what the tabs share: a scrolled list, a row's two
//! lines, a field. Nothing here moves: it draws when the reading comes.

pub(crate) mod connect;
pub(crate) mod plugins;
pub(crate) mod servers;
pub(crate) mod skills;
pub(crate) mod needs;
pub(crate) mod vet;

use crate::words::kit as w;
use super::field::{field_of, FieldKey, FieldSpots, Shown};
use super::{g, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::kit::form::Field;
use nova_brain::kit::read::{Found, From};
use nova_brain::kit::Tab;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint};

/// What a press on the page does.
#[derive(Debug, Clone, PartialEq)]
pub enum KitAction {
    /// The sidebar's «Настроить»: the page opens.
    Show,
    /// The page opens on a tab (`/mcp`, `/plugins`, `/skills` in the draft).
    Open(Tab),
    /// «Готово»: back to the chat.
    Close,
    Tab(Tab),
    /// A field of the page takes the keyboard.
    Field(Field),
    Skills(skills::SkillAction),
    Plugins(plugins::PluginAction),
    /// «Подключения»: Telegram.
    Connect(connect::ConnectAction),
    Servers(servers::ServerAction),
    /// The card of an install being checked.
    Vet(vet::VetAction),
    /// A program a plugin needs: install it, or call that off.
    Need(needs::NeedAction),
}

const WIDTH: f32 = 720.0;
pub(crate) const ROW: f32 = 58.0;
pub(crate) const GAP: f32 = 6.0;

/// Where a tab draws under the tabs: `x` and `w` of its column, from `y`
/// down to `bottom`, and the whole of `main` for its scrolled list.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Area {
    pub main: RectF,
    pub x: f32,
    pub w: f32,
    pub y: f32,
    pub bottom: f32,
}

/// The page in `main`; the tab shown draws below its tabs.
pub(super) fn page(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, main: RectF, m: &mut dyn Measure) {
    b.hit(main, BrainAction::Transcript);
    let w = (main.w - 2.0 * g::PAD).min(WIDTH);
    let x = main.x + (main.w - w) / 2.0;
    let mut y = main.y + 14.0;
    let ts = b.ts(18.0, 600, b.text1());
    b.line(x, y, 30.0, w::kit(), ts);
    let done = Button::new(crate::words::pages::done(), Size::M);
    b.button("kp-done", x + w - done.width(m), y - 1.0, done, BrainAction::Kit(KitAction::Close), m);
    y += 38.0;
    let about = w::about(&nova_paths::xdg::tilde(app.kit_folder()));
    let ss = b.ts(12.5, 400, b.text2());
    for r in nova_paint::wrap::ranges(&about, w, &ss, m) {
        b.line(x, y, 18.0, about[r].trim(), ss);
        y += 18.0;
    }
    y += 14.0;
    let tab = app.projects.kit.tab;
    let Some(found) = app.kit() else {
        tabs(b, tab, None, x, y, m);
        let st = b.ts(13.5, 400, b.text2());
        b.line(x, y + Size::S.height() + 14.0, 22.0, w::reading(), st);
        return;
    };
    let servers = servers::count(app, found);
    y = tabs(b, tab, Some((found, servers)), x, y, m) + 14.0;
    let area = Area { main, x, w, y, bottom: main.y + main.h - 16.0 };
    match tab {
        Tab::Skills => skills::body(b, app, spots, area, m),
        Tab::Plugins => plugins::body(b, app, spots, area, m),
        Tab::Servers => servers::body(b, app, spots, area, m),
    }
    vet::card(b, app, spots, main, m);
}

/// The tabs with their counts (none while read); returns the y below.
/// `found` comes with how many servers its tab lists.
fn tabs(b: &mut B, chosen: Tab, found: Option<(&Found, usize)>, x: f32, y: f32, m: &mut dyn Measure) -> f32 {
    let mut cx = x;
    for tab in Tab::ALL {
        let n = found.map(|(f, servers)| match tab {
            Tab::Skills => f.skills.len(),
            Tab::Plugins => f.plugins.len(),
            Tab::Servers => servers,
        });
        let label = match (tab, n) {
            (Tab::Skills, Some(n)) => w::skills(n),
            (Tab::Plugins, Some(n)) => w::plugins(n),
            (Tab::Servers, Some(n)) => w::servers(n),
            (_, None) => name(tab).into(),
        };
        let chip = Button::new(&label, Size::S);
        let chip = if tab == chosen { chip.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { chip };
        cx += b.button("kp-tab", cx, y, chip, BrainAction::Kit(KitAction::Tab(tab)), m) + 6.0;
    }
    y + Size::S.height()
}

/// A tab's name without its count.
pub(crate) fn name(tab: Tab) -> &'static str {
    match tab {
        Tab::Skills => w::skills_tab(),
        Tab::Plugins => w::plugins_tab(),
        Tab::Servers => w::servers_tab(),
    }
}

/// A grey note line at `y` of the area; returns the y below it.
fn note(b: &mut B, a: Area, y: f32, text: &str, m: &mut dyn Measure) -> f32 {
    let ns = b.ts(12.0, 400, b.p.text_tertiary);
    let mut y = y;
    for r in nova_paint::wrap::ranges(text, a.w - 4.0, &ns, m) {
        b.line(a.x + 2.0, y, 18.0, text[r].trim(), ns);
        y += 18.0;
    }
    y + 8.0
}

/// `count` rows of `ROW` from `y` to the area's bottom, scrolled by
/// `scroll` (the page's `Kit::scroll`, kept within the list here); rows
/// above or below the view are not drawn. `row(b, i, at)` draws row `i`.
/// Returns the y under the last row as drawn.
fn list(b: &mut B, scroll: &mut f32, a: Area, y: f32, count: usize, row: &mut dyn FnMut(&mut B, usize, RectF)) -> f32 {
    let view = RectF::new(a.main.x, y, a.main.w, (a.bottom - y).max(0.0));
    let full = count as f32 * (ROW + GAP);
    *scroll = scroll.clamp(0.0, (full - view.h).max(0.0));
    b.clip(Some(view));
    let mut at_y = y - *scroll;
    for i in 0..count {
        if at_y + ROW >= view.y && at_y <= view.y + view.h {
            row(b, i, RectF::new(a.x, at_y, a.w, ROW));
        }
        at_y += ROW + GAP;
    }
    b.clip(None);
    at_y
}

/// A wrapped grey text from `y` (an empty list's hint); returns the y below.
fn empty(b: &mut B, a: Area, y: f32, text: &str, m: &mut dyn Measure) -> f32 {
    let st = b.ts(13.0, 400, b.text2());
    let mut y = y;
    for r in nova_paint::wrap::ranges(text, a.w, &st, m) {
        b.line(a.x + 2.0, y + 4.0, 20.0, text[r].trim(), st);
        y += 20.0;
    }
    y
}

/// The page's field `f` in `r`, with `hint` while empty.
fn field(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, f: Field, r: RectF, hint: &str, m: &mut dyn Measure) {
    let form = &app.projects.kit.form;
    let blank = nova_brain::Draft::default();
    let draft = form.shown(f).unwrap_or(&blank);
    // A secret is a dot a letter.
    let text = if f.secret() { "•".repeat(nova_edit::grapheme::boundaries(draft.text()).count().saturating_sub(1)) } else { draft.text().to_string() };
    let shown = Shown { key: FieldKey::Kit(f), action: BrainAction::Kit(KitAction::Field(f)), draft, shown: text, hint };
    field_of(b, spots, shown, r, form.focus() == Some(f), m);
}

/// Where a thing comes from, as its tag says it.
fn from(f: &From) -> String {
    match f {
        From::Project => w::from_project().into(),
        From::Mine => w::from_mine().into(),
        From::Plugin(name) => name.clone(),
        From::Nova => w::from_nova().into(),
        From::Account => w::from_account().into(),
    }
}

/// The two lines of a row: its name with a tag after it, and a line under;
/// `room` is how wide they may be.
#[allow(clippy::too_many_arguments)] // a drawing step: where, the three texts, how the name looks and the measure
fn lines(b: &mut B, at: RectF, room: f32, name: &str, tag: &str, under: &str, dim: bool, m: &mut dyn Measure) {
    let tx = at.x + 42.0;
    let ns = b.ts(14.0, 500, if dim { b.text2() } else { b.text1() });
    let name = m.ellipsize(name, room, &ns);
    let nw = m.text_width(&name, &ns);
    b.line(tx, at.y + 9.0, 20.0, name, ns);
    let gs = b.ts(11.5, 400, b.p.text_tertiary);
    if room - nw > 40.0 && !tag.is_empty() {
        b.line(tx + nw + 8.0, at.y + 10.0, 20.0, m.ellipsize(tag, room - nw - 8.0, &gs), gs);
    }
    let ls = b.ts(12.5, 400, b.text2());
    b.line(tx, at.y + 29.0, 18.0, m.ellipsize(under, room, &ls), ls);
}

/// A row's icon at its left.
fn mark(b: &mut B, at: RectF, icon: Icon, dim: bool) {
    let c = if dim { b.p.text_tertiary } else { b.theme.accent.nova };
    b.icon(RectF::new(at.x + 14.0, at.y + (at.h - 16.0) / 2.0, 16.0, 16.0), icon, c);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::tests::{marks, theme, Mono};
    use super::super::{brain_body, BrainAction, Body, DraftView, FieldSpots, Mode, Selection, TranscriptRows};
    use super::*;
    use nova_brain::kit::read::{Item, Plugin, Server};

    /// The page's texts and presses as drawn now.
    pub(crate) fn texts(a: &mut BrainApp) -> (Vec<String>, Vec<BrainAction>) {
        let t = theme();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let Body { prims, hits, .. } = brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 800.0), &t, Mode::Light, true, &mut Mono);
        let texts = prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
        (texts, hits.into_iter().map(|h| h.action).collect())
    }

    /// The page read (as [`found`]) and open on `tab`.
    pub(crate) fn app_on(tab: Tab) -> BrainApp {
        let mut a = super::super::tests::app();
        a.current = None;
        a.new_chat.cwd = "/srv/none".into();
        a.open_kit();
        let folder = a.kit_folder();
        a.projects.kit.read_in(folder, found());
        a.projects.kit.tab = tab;
        a
    }

    /// A folder with two skills, two plugins (one off) and two servers.
    pub(crate) fn found() -> Found {
        let item = |name: &str, from| Item { name: name.into(), about: format!("{name} it"), from, path: Some(format!("/p/{name}/SKILL.md").into()) };
        let plugin = |name: &str, on| Plugin {
            id: format!("{name}@market"),
            name: name.into(),
            market: "market".into(),
            version: "1.0.0".into(),
            about: String::new(),
            on,
            skills: 1,
            agents: 0,
            servers: 1,
            root: "/p".into(),
        };
        let server = |name: &str, from| Server { name: name.into(), from, how: "npx -y it".into() };
        Found {
            skills: vec![item("release", From::Project), item("lint", From::Mine)],
            plugins: vec![plugin("old", false), plugin("review", true)],
            servers: vec![server("nova", From::Nova), server("linear", From::Mine)],
        }
    }

    #[test]
    fn the_page_reads_then_shows_its_tabs() {
        let mut a = super::super::tests::app();
        a.current = None;
        a.new_chat.cwd = "/srv/none".into();
        a.open_kit();
        let (said, _) = texts(&mut a);
        assert!(said.iter().any(|t| t == w::reading()) && said.iter().any(|t| t == w::plugins_tab()), "{said:?}");
        let folder = a.kit_folder();
        a.projects.kit.read_in(folder, found());
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == "Навыки · 2") && said.iter().any(|t| t == "Плагины · 2"), "{said:?}");
        assert!(hits.contains(&BrainAction::Kit(KitAction::Tab(Tab::Servers))), "{hits:?}");
    }
}

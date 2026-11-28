// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Плагины» of «Настроить», as Claude Code's `/plugin`: three views —
//! the plugins installed (each with its switch, what it brings, «Удалить»;
//! claude.ai's own say where they are managed), the catalog of every
//! marketplace with a search and «Установить», and the marketplaces with
//! «Обновить», «Удалить» and a field to add one. What the CLI answered
//! last is a line above them.

use super::{lines, list, mark, Area, KitAction};
use crate::ui::field::{FieldSpots, FIELD_H};
use crate::ui::{BrainAction, B};
use crate::words::kit::plugins as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::kit::form::Field;
use nova_brain::kit::plugins::{Doing, Market, Offer, Said, View};
use nova_brain::kit::read::Plugin;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint, Toggle};

/// A press on the tab.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginAction {
    /// Plugin `.0` on (`true`) or off.
    Turn(String, bool),
    View(View),
    /// «Установить» an offer of the catalog (after the checks).
    Install(String),
    /// «Удалить»: the first press asks, the second removes.
    Uninstall(String),
    /// claude.ai's settings, where its plugins are managed.
    Account,
    AddMarket,
    UpdateMarket(String),
    /// «Удалить» a marketplace: the first press asks, the second removes.
    RemoveMarket(String),
}

fn act(a: PluginAction) -> BrainAction {
    BrainAction::Kit(KitAction::Plugins(a))
}

/// The tab under the tabs.
pub(super) fn body(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, a: Area, m: &mut dyn Measure) {
    // Connecting Telegram: its steps in place of the tab.
    if app.projects.kit.connect.sheet.is_some() {
        return super::connect::sheet(b, app, spots, a, m);
    }
    let Some(found) = app.kit() else { return };
    let plugins = found.plugins.clone();
    let p = &app.projects.kit.plugins;
    let view = p.view;
    let markets = p.markets().map(<[Market]>::len);
    let mut x = a.x;
    for (v, label) in [(View::Installed, w::installed(plugins.len())), (View::Catalog, w::catalog().into()), (View::Markets, w::markets(markets))] {
        let chip = Button::new(&label, Size::S);
        let chip = if v == view { chip.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { chip };
        x += b.button("kp-pview", x, a.y, chip, act(PluginAction::View(v)), m) + 6.0;
    }
    let mut y = a.y + Size::S.height() + 12.0;
    y = said(b, a, y, p.doing().map(doing).as_deref(), p.said.as_ref(), m);
    let a = Area { y, ..a };
    match view {
        View::Installed => installed(b, app, a, &plugins, m),
        View::Catalog => catalog(b, app, spots, a, &plugins, m),
        View::Markets => markets_view(b, app, spots, a, m),
    }
}

/// What runs now, or what the CLI said last, as a line from `y`; returns the y below.
pub(super) fn said(b: &mut B, a: Area, y: f32, running: Option<&str>, said: Option<&Said>, m: &mut dyn Measure) -> f32 {
    let (text, color) = match (running, said) {
        (Some(t), _) => (t.to_string(), b.text2()),
        (None, Some(s)) => (s.text.clone(), if s.ok { b.theme.accent.success } else { b.theme.accent.danger }),
        (None, None) => return y,
    };
    let st = b.ts(12.5, 500, color);
    let mut y = y;
    for r in nova_paint::wrap::ranges(&text, a.w - 4.0, &st, m).into_iter().take(3) {
        b.line(a.x + 2.0, y, 18.0, text[r].trim(), st);
        y += 18.0;
    }
    y + 8.0
}

/// A change running, in words.
fn doing(d: &Doing) -> String {
    match d {
        Doing::Install(id) => w::installing(short(id)),
        Doing::Uninstall(id) => w::uninstalling(short(id)),
        Doing::AddMarket(s) => w::adding_market(s),
        Doing::RemoveMarket(s) => w::removing_market(s),
        Doing::UpdateMarket(s) => w::updating_market(s),
    }
}

/// `name@marketplace` without its marketplace.
fn short(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

fn installed(b: &mut B, app: &mut BrainApp, a: Area, plugins: &[Plugin], m: &mut dyn Measure) {
    let mut y = super::connect::group(b, app, a, a.y, m);
    if !plugins.is_empty() {
        y = super::note(b, a, y, w::plugins_note(), m);
    }
    // What the plugins need and Claude Code does not find, above them all.
    let needs = &app.projects.kit.plugins.needs;
    let missing = super::needs::missing(needs.iter().flat_map(|(id, n)| n.iter().map(move |n| (short(id), n))));
    if !missing.is_empty() {
        y = super::needs::rows(b, app, &missing, (a.x + 2.0, y, a.w - 4.0), m) + 8.0;
    }
    let mut scroll = app.projects.kit.scroll;
    let app_ref: &BrainApp = app;
    let end = list(b, &mut scroll, a, y, plugins.len(), &mut |b, i, at| plugin(b, app_ref, &plugins[i], at, m));
    app.projects.kit.scroll = scroll;
    if plugins.is_empty() {
        super::empty(b, a, end, w::no_plugins(), m);
    }
}

/// A plugin: its name, version and marketplace, what it says it is, what
/// it brings, «Удалить» (claude.ai's: «claude.ai») and its switch.
fn plugin(b: &mut B, app: &BrainApp, p: &Plugin, at: RectF, m: &mut dyn Measure) {
    let kit = &app.projects.kit;
    b.frost("kp-row", at, 14.0);
    let on = kit.on(p);
    mark(b, at, Icon::Plug, !on);
    let (tw, th) = nova_paint::toggle::SIZE;
    let tx = at.x + at.w - 14.0 - tw;
    let ty = at.y + (at.h - th) / 2.0;
    crate::ui::sudo::toggle(b, tx, ty, on);
    if !kit.writing() {
        b.hit(Toggle::rect(tx, ty), act(PluginAction::Turn(p.id.clone(), !on)));
    }
    let synced = kit.plugins.synced(p);
    let (label, action) = if synced {
        (w::on_account(), PluginAction::Account)
    } else if kit.plugins.armed.as_deref() == Some(p.id.as_str()) {
        (w::really_remove(), PluginAction::Uninstall(p.id.clone()))
    } else {
        (w::remove(), PluginAction::Uninstall(p.id.clone()))
    };
    let button = Button::new(label, Size::S).disabled(kit.plugins.doing().is_some() && !synced);
    let mut right = tx - 12.0 - button.width(m);
    b.button("kp-premove", right, at.y + (at.h - Size::S.height()) / 2.0, button, act(action), m);
    right -= 12.0;
    // What it brings, at the right before the buttons.
    use crate::words::kit::{AGENTS, SERVERS, SKILLS};
    let brings: Vec<String> = [(p.skills, &SKILLS), (p.agents, &AGENTS), (p.servers, &SERVERS)]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, forms)| forms.count(n))
        .collect();
    if !brings.is_empty() {
        let text = brings.join(" · ");
        let bs = b.ts(12.0, 400, b.p.text_tertiary);
        let bw = m.text_width(&text, &bs).min(at.w * 0.3);
        b.line(right - bw, at.y, at.h, m.ellipsize(&text, bw, &bs), bs);
        right -= bw + 16.0;
    }
    let market = if synced { w::from_account() } else { p.market.as_str() };
    let mut tag = [p.version.as_str(), market].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
    if !on {
        tag = if tag.is_empty() { w::plugin_off().into() } else { format!("{tag} · {}", w::plugin_off()) };
    }
    let room = (right - at.x - 42.0).max(40.0);
    lines(b, at, room, &p.name, &tag, &p.about, !on, m);
}

fn catalog(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, a: Area, plugins: &[Plugin], m: &mut dyn Measure) {
    super::field(b, app, spots, Field::Search, RectF::new(a.x, a.y, a.w, FIELD_H), w::search_hint(), m);
    let y = a.y + FIELD_H + 12.0;
    let p = &app.projects.kit.plugins;
    let offers: Vec<Offer> = match p.catalog() {
        None => {
            super::empty(b, a, y, w::reading_catalog(), m);
            return;
        }
        Some(Err(why)) => {
            super::empty(b, a, y, &w::catalog_failed(why), m);
            return;
        }
        Some(Ok(_)) => p.offers(app.projects.kit.form.text(Field::Search)).into_iter().cloned().collect(),
    };
    let y = super::note(b, a, y, &w::found(offers.len()), m);
    let busy = p.doing().is_some();
    let mut scroll = app.projects.kit.scroll;
    let end = list(b, &mut scroll, a, y, offers.len(), &mut |b, i, at| offer(b, &offers[i], plugins.iter().any(|p| p.id == offers[i].id), busy, at, m));
    app.projects.kit.scroll = scroll;
    if offers.is_empty() {
        super::empty(b, a, end, w::nothing_found(), m);
    }
}

/// An offer: its name, marketplace and how many installed it, what it is, «Установить».
fn offer(b: &mut B, o: &Offer, have: bool, busy: bool, at: RectF, m: &mut dyn Measure) {
    b.frost("kp-row", at, 14.0);
    mark(b, at, Icon::Download, have);
    let label = if have { w::have() } else { w::install() };
    let button = Button::new(label, Size::S).disabled(have || busy);
    let right = at.x + at.w - 12.0 - button.width(m);
    b.button("kp-install", right, at.y + (at.h - Size::S.height()) / 2.0, button, act(PluginAction::Install(o.id.clone())), m);
    let tag = match o.installs {
        Some(n) => format!("{} · {}", o.market, w::installs(n)),
        None => o.market.clone(),
    };
    lines(b, at, (right - 12.0 - at.x - 42.0).max(40.0), &o.name, &tag, &o.about, false, m);
}

fn markets_view(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, a: Area, m: &mut dyn Measure) {
    let add = Button::new(w::add_market(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1]));
    let aw = add.width(m);
    super::field(b, app, spots, Field::Market, RectF::new(a.x, a.y, a.w - aw - 10.0, FIELD_H), w::market_hint(), m);
    let busy = app.projects.kit.plugins.doing().is_some();
    let empty_field = app.projects.kit.form.text(Field::Market).trim().is_empty();
    b.button("kp-addmarket", a.x + a.w - aw, a.y + (FIELD_H - Size::M.height()) / 2.0, add.disabled(busy || empty_field), act(PluginAction::AddMarket), m);
    let y = a.y + FIELD_H + 12.0;
    let p = &app.projects.kit.plugins;
    let Some(markets) = p.markets().map(<[Market]>::to_vec) else {
        super::empty(b, a, y, crate::words::kit::reading(), m);
        return;
    };
    let armed = p.armed.clone();
    let mut scroll = app.projects.kit.scroll;
    let end = list(b, &mut scroll, a, y, markets.len(), &mut |b, i, at| market(b, &markets[i], armed.as_deref(), busy, at, m));
    app.projects.kit.scroll = scroll;
    if markets.is_empty() {
        super::empty(b, a, end, w::no_markets(), m);
    }
}

/// A marketplace: its name and where it comes from, «Обновить» and «Удалить».
fn market(b: &mut B, mk: &Market, armed: Option<&str>, busy: bool, at: RectF, m: &mut dyn Measure) {
    b.frost("kp-row", at, 14.0);
    mark(b, at, Icon::Globe, false);
    let by = at.y + (at.h - Size::S.height()) / 2.0;
    let key = format!("market:{}", mk.name);
    let remove = Button::new(if armed == Some(key.as_str()) { w::really_remove() } else { w::remove() }, Size::S).disabled(busy);
    let mut right = at.x + at.w - 12.0 - remove.width(m);
    b.button("kp-mremove", right, by, remove, act(PluginAction::RemoveMarket(mk.name.clone())), m);
    let update = Button::new(w::update(), Size::S).disabled(busy);
    right -= 8.0 + update.width(m);
    b.button("kp-mupdate", right, by, update, act(PluginAction::UpdateMarket(mk.name.clone())), m);
    lines(b, at, (right - 12.0 - at.x - 42.0).max(40.0), &mk.name, "", &mk.from, false, m);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{found, texts};
    use super::*;
    use nova_brain::kit::Tab;

    fn app() -> BrainApp {
        let mut a = crate::ui::tests::app();
        super::super::servers::tests::quiet(&mut a);
        a.current = None;
        a.new_chat.cwd = "/srv/none".into();
        a.open_kit_at(Tab::Plugins);
        let folder = a.kit_folder();
        a.projects.kit.read_in(folder, found());
        a
    }

    #[test]
    fn each_plugin_has_its_switch_and_its_removal() {
        let mut a = app();
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == "review") && said.iter().any(|t| t.contains("выключен")), "{said:?}");
        assert!(said.iter().any(|t| t == "Установлены · 2") && said.iter().any(|t| t == w::catalog()), "{said:?}");
        let turn = |id: &str, on| act(PluginAction::Turn(id.into(), on));
        assert!(hits.contains(&turn("review@market", false)) && hits.contains(&turn("old@market", true)), "{hits:?}");
        assert!(hits.contains(&act(PluginAction::Uninstall("review@market".into()))), "{hits:?}");
        // claude.ai's own are managed there.
        let mut f = found();
        f.plugins[1].market = nova_brain::kit::read::SYNCED.into();
        let folder = a.kit_folder();
        a.projects.kit.read_in(folder, f);
        let (_, hits) = texts(&mut a);
        assert!(hits.contains(&act(PluginAction::Account)) && !hits.contains(&act(PluginAction::Uninstall("review@synced".into()))), "{hits:?}");
    }

    #[test]
    fn the_catalog_and_the_marketplaces_have_their_views() {
        let mut a = app();
        a.projects.kit.plugins.view = View::Catalog;
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == w::reading_catalog()), "{said:?}");
        assert!(hits.contains(&BrainAction::Kit(KitAction::Field(Field::Search))), "{hits:?}");
        a.projects.kit.plugins.view = View::Markets;
        let (_, hits) = texts(&mut a);
        assert!(hits.contains(&BrainAction::Kit(KitAction::Field(Field::Market))), "{hits:?}");
        assert!(!hits.contains(&act(PluginAction::AddMarket)), "nothing typed: «Добавить» waits");
        a.projects.kit.plugins.said = Some(Said { ok: false, text: "✘ no such marketplace".into() });
        let (said, _) = texts(&mut a);
        assert!(said.iter().any(|t| t == "✘ no such marketplace"), "the CLI's words: {said:?}");
    }
}

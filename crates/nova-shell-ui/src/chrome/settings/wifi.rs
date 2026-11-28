// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Wi‑Fi: the radio and the network it is on, then one of two
//! lists the whole height of the window (Settings has no scrolling): every
//! network nearby — while the section shows, NovaOS searches — to join on a
//! click, ending with a hidden network to join by its name; or «Мои сети»,
//! the networks the computer knows, those NovaOS saved with «Забыть».

use super::super::network::{bars, network_action, network_sub, signal};
use super::*;
use nova_system::{JoinStep, KnownNetwork, Network, Part, Wifi};

/// Room at a row's right for the signal bars and the lock, before its button.
const MARKS_W: f32 = 44.0;

/// The two lists, in the order of the switch between them.
pub const WIFI_LISTS: [&str; 2] = ["Поблизости", "Мои сети"];

/// Wi‑Fi in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Wi‑Fi"
    }
    fn words(&self) -> &'static str {
        "сеть интернет wifi network wireless"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Wi‑Fi", "Сети поблизости, сохранённые сети и скрытая сеть")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Wifi, a.chosen)
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        WifiView { wifi: &Part::Unknown, list: 0 }.into()
    }
}

/// What Wi‑Fi shows: what nova-sysd says, with changes on their way, and
/// the list shown, an index into [`WIFI_LISTS`].
#[derive(Debug, Clone, Copy)]
pub struct WifiView<'a> {
    pub wifi: &'a Part<Wifi>,
    pub list: usize,
}

impl PageAction for WifiAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        drawn(Role::Radio, "Вариант")
    }
    fn highlights(&self) -> bool {
        false
    }
}

impl<'a> From<WifiView<'a>> for SettingsView<'a> {
    fn from(v: WifiView<'a>) -> Self {
        SettingsView::new(section::WIFI, v)
    }
}

impl Body for WifiView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

/// The section's content inside `area`; `list` is the one shown.
fn section(c: &mut Ctx, v: &WifiView, area: RectF, m: &mut dyn Measure) {
    let (wifi, list) = (v.wifi, v.list);
    let (mx, mw, bottom) = (area.x, area.w, area.y + area.h);
    let w = match wifi {
        Part::Ready(w) => w,
        Part::Missing => {
            c.footnotes(mx, area.y - row::NOTE.0, mw, bottom, &["На этом компьютере нет Wi‑Fi"], m);
            return;
        }
        Part::Unknown => {
            c.footnotes(mx, area.y - row::NOTE.0, mw, bottom, &["Читаем Wi‑Fi…"], m);
            return;
        }
    };
    let sub = match (&w.network, w.on, w.blocked) {
        (_, false, true) => "Выключен переключателем на компьютере".to_owned(),
        (_, false, false) => "Выключен".to_owned(),
        (Some(n), true, _) => format!("Подключено · {n}"),
        (None, true, _) => "Не подключено".to_owned(),
    };
    let accent = c.accent();
    let mut g = Group::new(c, "set-wifi-group", mx, area.y, mw);
    g.row(c, Row::new("set-wifi", "Wi‑Fi", &sub, Trail::Switch(w.on, Action::System(SystemChange::Wifi(!w.on)))).icon(Icon::Wifi, accent), m);
    let mut y = g.end(c);
    if !w.on {
        c.footnotes(mx, y, mw, bottom, &["Включите Wi‑Fi, чтобы увидеть сети поблизости"], m);
        return;
    }
    let note = if !w.can_join { Some("Navision подключается через Помощника: служба nova-wifid не установлена (sudo scripts/install-wifi)".to_owned()) } else { hidden_failure(w) };
    if let Some(note) = &note {
        y = c.footnotes(mx, y, mw, bottom, &[note.as_str()], m);
    }
    y = switcher(c, w, list, mx, y + row::GROUP_GAP, mw, m);
    if list == 1 {
        known(c, &w.known, mx, y, mw, bottom, m);
    } else {
        nearby(c, w, mx, y, mw, bottom, m);
    }
}

/// The switch between the lists, with the number in each, and «Обновить»
/// beside it while no search runs. Returns where the list starts.
fn switcher(c: &mut Ctx, w: &Wifi, list: usize, x: f32, y: f32, width: f32, m: &mut dyn Measure) -> f32 {
    let size = Size::M;
    let labels = [format!("{} · {}", WIFI_LISTS[0], w.networks.len()), format!("{} · {}", WIFI_LISTS[1], w.known.len())];
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let (button, label) = if w.scanning { (None, "Поиск…") } else { (w.can_join.then_some(Action::System(SystemChange::WifiScan(true))), "Обновить") };
    let bw = c.button_width(size, label, m);
    let seg_w = width - bw - nova_paint::button::ROW_GAP;
    c.segmented("set-wifi-lists", RectF::new(x, y, seg_w, size.height()), &labels, list.min(1), Tint::Clear, |i| WifiAction::List(i).into(), m);
    match button {
        Some(action) => {
            c.button_row("set-wifi-rescan", x + width, y, size, &[(Tint::Clear, label, action)], m);
        }
        None if w.scanning => {
            let st = c.ts(13.0, 500, c.text2());
            let lw = m.text_width(label, &st);
            c.text((x + width - (bw + lw) / 2.0, y + (size.height() - 13.0 * 1.3) / 2.0), label.to_owned(), st);
        }
        None => {}
    }
    y + size.height() + row::HEAD.1 + 4.0
}

/// A join of a network that is not in the list (a hidden one) under way or failed.
fn hidden_failure(w: &Wifi) -> Option<String> {
    let j = w.joining.as_ref().filter(|j| w.network(&j.ssid).is_none())?;
    Some(match &j.step {
        JoinStep::Connecting => format!("Подключение к «{}»…", j.ssid),
        JoinStep::WrongPassword => format!("«{}»: неверный пароль", j.ssid),
        JoinStep::Failed { reason } => format!("«{}»: {reason}", j.ssid),
    })
}

/// «Мои сети»: what the computer knows; NovaOS forgets what it saved.
fn known(c: &mut Ctx, list: &[KnownNetwork], mx: f32, y: f32, mw: f32, bottom: f32, m: &mut dyn Measure) {
    let mut g = Group::new(c, "set-wifi-known", mx, y, mw);
    let room = bottom - row::NOTE.0 - 2.0 * row::NOTE.1 - y;
    let fit = ((room / row::H_SUB).floor().max(1.0)) as usize;
    if list.is_empty() {
        g.row(c, Row::new("set-wifi-known-none", "Сохранённых сетей пока нет", "Сеть, к которой подключит Navision, появится здесь", Trail::None).icon(Icon::Wifi, c.input.theme.accent.sky), m);
    }
    for (i, k) in list.iter().take(fit).enumerate() {
        let near = if k.nearby { "Рядом" } else { "Не в зоне" };
        let (sub, buttons) = if k.saved {
            (near.to_owned(), vec![(Tint::Clear, "Забыть", Action::System(SystemChange::ForgetNetwork { ssid: k.ssid.clone() }))])
        } else {
            (format!("{near} · задана при установке Ubuntu"), Vec::new())
        };
        let colors = c.input.theme.accent.sky;
        button_row(c, &mut g, &format!("set-wifi-known-{i}"), &k.ssid, &sub, Icon::Wifi, colors, None, buttons, m);
    }
    let y = g.end(c);
    c.footnotes(mx, y, mw, bottom, &["Сети, заданные при установке Ubuntu, Navision не забывает: они в /etc/netplan"], m);
}

/// «Поблизости»: everything the search found, as many as fit above the
/// window's bottom, then a hidden network; each joins on a click.
fn nearby(c: &mut Ctx, w: &Wifi, mx: f32, y: f32, mw: f32, bottom: f32, m: &mut dyn Measure) {
    let mut g = Group::new(c, "set-wifi-near", mx, y, mw);
    // A row of its own for the hidden network; a line under the group for what does not fit.
    let room = bottom - y - row::H_SUB - row::NOTE.0 - row::NOTE.1;
    let mut used = 0.0;
    let mut shown = 0;
    for n in &w.networks {
        let h = if quiet(w, n) { row::H } else { row::H_SUB };
        if used + h > room && shown > 0 {
            break;
        }
        used += h;
        shown += 1;
    }
    for (i, n) in w.networks.iter().take(shown).enumerate() {
        network_row(c, &mut g, w, n, &format!("set-wifi-near-{i}"), m);
    }
    if w.networks.is_empty() {
        let row = Row::new("set-wifi-near-none", if w.scanning { "Ищем сети…" } else { "Сетей не видно" }, "", Trail::None);
        g.row(c, row.icon(Icon::Search, c.input.theme.accent.sky), m);
    }
    let buttons = if w.can_join { vec![(Tint::Clear, "Подключить…", Action::JoinHidden)] } else { Vec::new() };
    let peach = c.input.theme.accent.peach;
    button_row(c, &mut g, "set-wifi-hidden-row", "Скрытая сеть", "Сеть, которая не показывает своё имя", Icon::Search, peach, None, buttons, m);
    let y = g.end(c);
    let more = w.networks.len() - shown;
    if more > 0 {
        c.footnotes(mx, y, mw, bottom, &[format!("И ещё {more}: разверните окно Настроек, чтобы увидеть все").as_str()], m);
    }
}

/// A network whose row needs no line under its name: one nearby, nothing
/// special about it (the lock and the bars say the rest).
fn quiet(w: &Wifi, n: &Network) -> bool {
    !n.connected && !n.known && w.joining.as_ref().is_none_or(|j| j.ssid != n.ssid) && n.security.joinable()
}

/// A network nearby: its signal and lock at the right, «Подключить» unless
/// the computer is on it or joining it.
fn network_row(c: &mut Ctx, g: &mut Group, w: &Wifi, n: &Network, id: &str, m: &mut dyn Measure) {
    let sub = if quiet(w, n) { String::new() } else { network_sub(w, n) };
    let action = network_action(w, n);
    let buttons = if action == Action::Noop { Vec::new() } else { vec![(Tint::Clear, "Подключить", action)] };
    let colors = if n.connected { c.accent() } else { c.input.theme.accent.sky };
    button_row(c, g, id, &n.ssid, &sub, Icon::Wifi, colors, Some((bars(n.signal), n.secure)), buttons, m);
}

/// A row with an icon, its marks (signal bars, lock) and buttons at the right.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn button_row(c: &mut Ctx, g: &mut Group, id: &str, title: &str, sub: &str, icon: Icon, colors: [Color; 2], marks: Option<(u8, bool)>, buttons: Vec<(Tint, &str, Action)>, m: &mut dyn Measure) {
    let size = Size::S;
    let gap = nova_paint::button::ROW_GAP;
    let widths = buttons.iter().map(|(_, l, _)| c.button_width(size, l, m)).sum::<f32>() + gap * buttons.len().saturating_sub(1) as f32;
    let room = widths + if marks.is_some() { MARKS_W + if buttons.is_empty() { 0.0 } else { gap } } else { 0.0 };
    let trail = if room > 0.0 { Trail::Space(room, size.height()) } else { Trail::None };
    let placed = g.row(c, Row::new(id, title, sub, trail).icon(icon, colors), m);
    let right = placed.control.x + placed.control.w;
    if !buttons.is_empty() {
        c.row_buttons(&format!("{id}-btn"), title, right, placed.control.y, size, &buttons, m);
    }
    if let Some((lit, lock)) = marks {
        let edge = right - widths - if buttons.is_empty() { 0.0 } else { gap };
        let cy = placed.control.y + size.height() / 2.0;
        let x = signal(c, id, edge, cy, lit);
        if lock {
            let ink = c.text2();
            c.icon(RectF::new(x - 6.0 - 13.0, cy - 6.5, 13.0, 13.0), Icon::Lock, ink);
        }
    }
}

impl Body for WifiModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        WifiView { wifi: &self.wifi, list: self.list }.draw(c, area, m)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::{floor, scene};
    use super::*;
    use nova_system::{Joining, Security};

    fn net(ssid: &str, signal: u8, security: Security, known: bool, connected: bool) -> Network {
        Network { ssid: ssid.into(), signal, secure: security.secure(), security, known, connected, ..Default::default() }
    }

    fn radio(more: usize) -> Wifi {
        let mut networks = vec![net("DemoNet", 90, Security::Sae, true, true), net("DemoNet_IoT", 70, Security::Psk, false, false), net("Кафе", 40, Security::Open, false, false)];
        networks.extend((0..more).map(|i| net(&format!("Сеть {i}"), 20, Security::Psk, false, false)));
        let k = |ssid: &str, saved, nearby| KnownNetwork { ssid: ssid.into(), saved, nearby };
        Wifi { on: true, can_join: true, network: Some("DemoNet".into()), networks, known: vec![k("DemoNet", false, true), k("Дача", true, false)], ..Default::default() }
    }

    fn at(w: Wifi) -> Scene {
        at_list(w, 0)
    }

    fn at_list(w: Wifi, list: usize) -> Scene {
        let wifi: &'static Part<Wifi> = Box::leak(Box::new(Part::Ready(w)));
        scene(&theme(), WifiView { wifi, list }.into())
    }

    fn actions(s: &Scene) -> Vec<Action> {
        s.hits.iter().map(|h| h.action.clone()).collect()
    }

    #[test]
    fn networks_join_saved_ones_forget_and_a_hidden_one_asks_its_name() {
        let s = at(radio(0));
        let a = actions(&s);
        for want in [
            Action::System(SystemChange::Wifi(false)),
            Action::JoinNetwork("DemoNet_IoT".into()),
            Action::JoinNetwork("Кафе".into()),
            Action::JoinHidden,
            Action::System(SystemChange::WifiScan(true)),
            WifiAction::List(1).into(),
        ] {
            assert!(a.contains(&want), "{want:?} in {a:?}");
        }
        assert!(!a.contains(&Action::JoinNetwork("DemoNet".into())), "the network it is on");
        let t = texts(&s);
        for want in ["Подключено · DemoNet", "Поблизости · 3", "Мои сети · 2", "Скрытая сеть", "Подключено", "DemoNet_IoT"] {
            assert!(t.iter().any(|x| x.contains(want)), "{want} in {t:?}");
        }
        assert!(!t.contains(&"Защищённая сеть"), "a plain network nearby needs no line: the lock says it");
        assert!(plate(&s, "set-wifi-near-1-sig-3").is_some(), "signal bars");
        let mine = at_list(radio(0), 1);
        let a = actions(&mine);
        assert!(a.contains(&Action::System(SystemChange::ForgetNetwork { ssid: "Дача".into() })));
        assert!(!a.contains(&Action::System(SystemChange::ForgetNetwork { ssid: "DemoNet".into() })), "the installer's network is not Navision's to forget");
        assert!(texts(&mine).iter().any(|x| x.contains("Не в зоне")));
        assert!(!a.contains(&Action::JoinNetwork("Кафе".into())), "one list at a time");
    }

    /// What a screen reader says for each place doing `action`.
    fn said(s: &Scene, action: &Action) -> Vec<(nova_paint::access::Role, String)> {
        s.hits.iter().filter(|h| h.action == *action).filter_map(|h| crate::chrome::access::describe(s, h.rect, &h.action)).collect()
    }

    #[test]
    fn a_screen_reader_hears_each_network_by_name_and_each_switch_by_its_row() {
        use nova_paint::access::Role;
        let mut w = radio(6);
        w.known.push(KnownNetwork { ssid: "Офис".into(), saved: true, nearby: true });
        let s = at(w.clone());
        assert_eq!(said(&s, &Action::JoinNetwork("DemoNet_IoT".into())), [(Role::ListItem, "DemoNet_IoT: Подключить".into())]);
        assert_eq!(said(&s, &Action::JoinNetwork("Сеть 3".into())), [(Role::ListItem, "Сеть 3: Подключить".into())]);
        assert_eq!(said(&s, &Action::JoinHidden), [(Role::Button, "Скрытая сеть: Подключить…".into())]);
        assert_eq!(said(&s, &Action::System(SystemChange::Wifi(false))), [(Role::Switch, "Wi‑Fi".into())]);
        assert_eq!(said(&s, &Action::System(SystemChange::WifiScan(true))), [(Role::Button, "Обновить".into())], "a button, not a switch");
        let labels: Vec<String> = s.hits.iter().filter_map(|h| crate::chrome::access::describe(&s, h.rect, &h.action)).map(|(_, l)| l).collect();
        let joins = labels.iter().filter(|l| l.ends_with("Подключить")).count();
        let unique: std::collections::HashSet<&String> = labels.iter().filter(|l| l.ends_with("Подключить")).collect();
        assert!(joins >= 7 && unique.len() == joins, "every «Подключить» names its own network: {labels:?}");
        let mine = at_list(w, 1);
        assert_eq!(said(&mine, &Action::System(SystemChange::ForgetNetwork { ssid: "Дача".into() })), [(Role::Button, "Дача: Забыть".into())]);
        assert_eq!(said(&mine, &Action::System(SystemChange::ForgetNetwork { ssid: "Офис".into() })), [(Role::Button, "Офис: Забыть".into())]);
    }

    #[test]
    fn many_networks_stay_in_the_window_and_are_counted() {
        let s = at(radio(40));
        let rows = (0..43).filter(|i| plate(&s, &format!("set-wifi-near-{i}-sig-0")).is_some()).count();
        assert!(rows >= 7, "plain networks take short rows: {rows} shown");
        let near = plate(&s, "set-wifi-near").unwrap();
        assert!(near.y + near.h <= floor(&s), "the list stays in the window");
        assert!(texts(&s).iter().any(|t| t.starts_with("И ещё")));
    }

    #[test]
    fn a_search_a_join_and_the_radio_off_say_so() {
        let mut w = radio(0);
        w.scanning = true;
        w.joining = Some(Joining { ssid: "DemoNet_IoT".into(), step: JoinStep::Connecting });
        let s = at(w);
        assert!(texts(&s).contains(&"Поиск…"));
        assert!(!actions(&s).contains(&Action::JoinNetwork("DemoNet_IoT".into())), "one join at a time for a network");
        assert!(!actions(&s).contains(&Action::System(SystemChange::WifiScan(true))), "no new search while one runs");
        let mut hid = radio(0);
        hid.joining = Some(Joining { ssid: "Скрытая".into(), step: JoinStep::Failed { reason: "Сеть не найдена поблизости".into() } });
        assert!(texts(&at(hid)).iter().any(|t| t.contains("«Скрытая»: Сеть не найдена")));
        let off = at(Wifi { on: false, ..radio(0) });
        assert!(texts(&off).iter().any(|t| t.contains("Включите Wi‑Fi")));
        assert!(!actions(&off).contains(&Action::JoinHidden));
        let no_service = at(Wifi { can_join: false, ..radio(0) });
        assert!(texts(&no_service).iter().any(|t| t.contains("nova-wifid")));
        assert!(!actions(&no_service).contains(&Action::JoinHidden));
    }
}

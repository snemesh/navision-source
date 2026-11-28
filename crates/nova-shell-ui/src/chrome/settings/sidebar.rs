// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar of Settings, as macOS's System Settings lays it out: a
//! glass panel inside the window's left edge, the search field under the
//! title band (without the app's navigation: «Настройки» in the band), the
//! account card ([`CARD`]: the user's name, «Аккаунты и ключи»), then the
//! sections in groups ([`SIDEBAR`]) with a hairline between them, a group's
//! caption under it when it has one («Программы»). While the search holds
//! text its results take the groups' place: a found setting under the name
//! of its section.

use super::*;

/// The account card at the top of the sidebar: the user's name over this,
/// or [`CARD_NAMELESS`] when the window does not know it.
const CARD_LINE: &str = "Аккаунты и ключи";
const CARD_NAMELESS: &str = "Аккаунты";

/// The sidebar's height from the window's top (the tests' window): its title band, the card,
/// every row and the gaps between groups.
#[cfg(test)]
pub(super) fn height() -> f32 {
    let rows: usize = SIDEBAR.iter().map(|g| g.rows.len()).sum();
    let labels = SIDEBAR.iter().filter(|g| g.label.is_some()).count() as f32 * set::GROUP_LABEL_H;
    set::TITLEBAR + set::CARD_H + labels + set::GROUP_SEP * SIDEBAR.len() as f32 + rows as f32 * (set::NAV_H + set::NAV_GAP) - set::NAV_GAP + set::INSET + set::SIDE_PAD
}

/// The sidebar; its rows (or the search's results) under the search field
/// scroll as `ask` says when the window is too short for them.
pub(super) fn sidebar(c: &mut Ctx, v: &SettingsView, win: RectF, side: f32, ask: ScrollAsk, m: &mut dyn Measure) -> Scrolled {
    let hair = c.pal().hair_soft;
    let panel = RectF::new(win.x + set::INSET, win.y + set::INSET, side - set::INSET, win.h - 2.0 * set::INSET);
    let radius = c.input.theme.radius.outer - set::INSET;
    c.plate("settings-side", panel, PlateStyle { ring: hair, ..c.tile(radius) });
    let row_x = panel.x + set::SIDE_PAD;
    let row_w = panel.w - 2.0 * set::SIDE_PAD;
    let nav = c.input.settings_nav;
    let mut top = win.y + set::TITLEBAR;
    match nav {
        // The app's own window: the band has no controls at its left (they
        // are at the right), so the search goes up into it, as far in from the
        // panel's top as from its sides.
        Some(nav) => {
            top = panel.y + set::SEARCH_X;
            let field = RectF::new(panel.x + set::SEARCH_X, top, panel.w - 2.0 * set::SEARCH_X, set::SEARCH_H);
            let view = FieldView { placeholder: "Поиск", ..nav.search };
            c.field("settings-search", field, &view, 1, &|i| Action::SettingsNav(NavAction::Search(i)), m);
            top += set::SEARCH_H + set::SEARCH_GAP;
        }
        None => {
            let title = c.ts(13.0, 600, c.text2());
            c.text((row_x + set::NAV_PAD, win.y + (set::TITLEBAR - 13.0 * 1.3) / 2.0), "Настройки", title);
        }
    }
    let bottom = panel.y + panel.h - set::SIDE_PAD;
    let view = RectF::new(panel.x, top, panel.w, panel.y + panel.h - top);
    let mark = c.mark();
    if let Some(nav) = nav.filter(|n| !n.search.text.trim().is_empty()) {
        results(c, nav, RectF::new(row_x, top, row_w, bottom - top), m);
        return c.scrolled(mark, ScrollPart::Sidebar, view, set::SIDE_PAD, ask);
    }
    let shown = nav.and_then(|n| n.open).unwrap_or(SectionId::at(v.section()));
    let open = nav.map_or_else(|| sidebar_row(shown), |n| n.row_of(shown));
    let (groups, with_card) = nav.map_or((SIDEBAR, true), |n| n.groups());
    // The card, then every row, top to bottom: the lit plate glides over them.
    let card_rect = RectF::new(row_x, top, row_w, set::CARD_H);
    let mut rows = if with_card { vec![(CARD, card_rect)] } else { Vec::new() };
    let mut seps = Vec::new();
    let mut labels = Vec::new();
    let mut y = if with_card { top + set::CARD_H } else { top - set::GROUP_SEP };
    // Spend up to two pixels between rows. When the last label just misses
    // the viewport, reduce those gaps before asking the user to scroll.
    let count = groups.iter().map(|group| group.rows.len()).sum::<usize>() as f32;
    let sections = groups.len() as f32 * set::GROUP_SEP;
    let captions = groups.iter().filter(|group| group.label.is_some()).count() as f32 * set::GROUP_LABEL_H;
    let gap = ((bottom - y - sections - captions - count * set::NAV_H) / (count - 1.0).max(1.0)).clamp(0.0, set::NAV_GAP);
    for group in groups.iter() {
        seps.push(RectF::new(row_x + set::NAV_PAD, y + set::GROUP_SEP / 2.0 - 0.5, row_w - 2.0 * set::NAV_PAD, 1.0));
        y += set::GROUP_SEP;
        if let Some(label) = group.label {
            labels.push((label, y));
            y += set::GROUP_LABEL_H;
        }
        for &id in group.rows.iter() {
            rows.push((id, RectF::new(row_x, y, row_w, set::NAV_H)));
            y += set::NAV_H + gap;
        }
    }
    // The row pressed is shaded at once while the accent plate is on its
    // way to it: it never stands bare between the two.
    let coming = rows.iter().position(|&(id, _)| id == open).and_then(|chosen| (!open_plate(c, &rows, chosen, with_card)).then_some(open));
    // Without the card the first group is at the top: no line over it.
    for (g, sep) in seps.into_iter().enumerate().skip(usize::from(!with_card)) {
        let line = c.pal().line;
        c.plate(format!("settings-sep-{g}"), sep, PlateStyle::fill(0.0, line, line));
    }
    for (label, y) in labels {
        group_label(c, label, row_x, y);
    }
    if with_card {
        let user = nav.map_or("", |n| n.user);
        card(c, card_rect, user, open == CARD, coming == Some(CARD), m);
    }
    for &(id, row) in &rows[usize::from(with_card)..] {
        nav_row(c, id, row, id == open, coming == Some(id), m);
    }
    let mut scrolled = c.scrolled(mark, ScrollPart::Sidebar, view, set::SIDE_PAD, ask);
    // The open row stays in sight: on a short screen the app scrolls the
    // sidebar to a section opened by its name, a search or the command bar.
    scrolled.keep = rows.iter().find(|(id, _)| *id == open).map(|(_, r)| RectF::new(r.x, r.y - view.y, r.w, r.h));
    scrolled
}

/// Key of the open row's plate among [`ShellInput::slides`].
const OPEN_SLIDE: &str = "settings-nav";

/// The accent plate under the open row `chosen` of `rows` (the card first):
/// over it, or on its way there from the row open before (the segments'
/// slide, [`nova_paint::Slides`]); with less motion it dissolves from that one.
/// `with_card`: the card is the first of `rows`. Returns whether it lies over its row.
fn open_plate(c: &mut Ctx, rows: &[(SectionId, RectF)], chosen: usize, with_card: bool) -> bool {
    c.slides.push((OPEN_SLIDE.to_owned(), chosen));
    let accent = c.accent()[1].with_alpha(if c.dark() { 0.34 } else { 0.16 });
    let style = |alpha: f32| {
        let color = accent.with_alpha(accent.a * alpha);
        PlateStyle::fill(set::NAV_R, color, color)
    };
    let id = |i: usize| if with_card && i == 0 { "settings-card".to_owned() } else { format!("settings-nav-{}", rows[i].0.index()) };
    let rects: Vec<RectF> = rows.iter().map(|&(_, r)| r).collect();
    let Some(at) = c.input.slides.iter().find(|(k, _)| k == OPEN_SLIDE).map(|&(_, at)| at) else {
        c.plate(id(chosen), rects[chosen], style(1.0));
        return true;
    };
    if let Some((from, alpha)) = at.from_plate(&rects) {
        c.plate("settings-nav-from", from, style(alpha));
    }
    let (rect, alpha) = at.plate(&rects);
    c.plate(id(chosen), rect, style(alpha));
    rect == rects[chosen] && alpha >= 1.0
}

/// A section's row: its icon and name; the open one lit with the accent,
/// the one under the pointer shaded.
/// `coming`: it is open and the accent plate is on its way to it.
fn nav_row(c: &mut Ctx, id: SectionId, row: RectF, on: bool, coming: bool, m: &mut dyn Measure) {
    let section = section_of(id);
    let i = id.index();
    let action = Action::Settings(SettingsAction::Section(i));
    if coming {
        shaded(c, &format!("settings-nav-{i}-shade"), row);
    } else if !on {
        shade(c, &format!("settings-nav-{i}"), row, &action);
    }
    let (icon, colors) = section.icon(&c.input.theme.accent);
    let ic = RectF::new(row.x + set::NAV_PAD, row.y + (set::NAV_H - set::SIC) / 2.0, set::SIC, set::SIC);
    c.squircle(&format!("settings-nav-ic-{i}"), ic, icon, colors);
    let tx = ic.x + set::SIC + set::SIC_GAP;
    let st = c.nav_label(on);
    c.text((tx, row.y + (set::NAV_H - set::NAV_TEXT * 1.3) / 2.0), m.ellipsize(section.name(), row.x + row.w - set::NAV_PAD - tx, &st), st);
    c.names.push((row, section.name().to_owned()));
    c.hits.push(Hit { rect: row, action });
}

/// The shade under a row that is not open, while the pointer is over it
/// (the open one's plate is [`open_plate`]).
fn shade(c: &mut Ctx, id: &str, row: RectF, action: &Action) {
    if c.hovered(row, action) {
        shaded(c, id, row);
    }
}

/// The shade of a row under the pointer, under `row`.
fn shaded(c: &mut Ctx, id: &str, row: RectF) {
    let hover = c.pal().line;
    c.plate(id.to_string(), row, PlateStyle::fill(set::NAV_R, hover, hover));
}

/// A group's caption under its hairline, in small capitals as the
/// mock-up's `.glab`: what the group is («Программы»), not a row.
fn group_label(c: &mut Ctx, label: &str, x: f32, y: f32) {
    let st = TextStyle { tracking: 0.04, ..c.ts(set::GROUP_LABEL, 600, c.text2()) };
    let caps = label.to_uppercase();
    let line = set::GROUP_LABEL * 1.3;
    c.text((x + set::NAV_PAD, y + set::GROUP_LABEL_H - line - 4.0), caps, st);
}

/// The account card, as the account tops macOS's sidebar: a round mark
/// with the name's first letter, the user's name and «Аккаунты и ключи»;
/// a press opens Аккаунты.
fn card(c: &mut Ctx, rect: RectF, user: &str, on: bool, coming: bool, m: &mut dyn Measure) {
    let action = Action::Settings(SettingsAction::Section(CARD.index()));
    if coming {
        shaded(c, "settings-card-shade", rect);
    } else if !on {
        shade(c, "settings-card", rect, &action);
    }
    let name = if user.is_empty() { CARD_NAMELESS } else { user };
    let ic = RectF::new(rect.x + set::NAV_PAD, rect.y + (rect.h - set::CARD_IC) / 2.0, set::CARD_IC, set::CARD_IC);
    let [top, bottom] = c.violet();
    c.plate("settings-card-ic", ic, PlateStyle { ring: Color::WHITE.with_alpha(0.45), ..PlateStyle::fill(set::CARD_IC / 2.0, top, bottom) });
    let letter: String = name.chars().next().map(|l| l.to_uppercase().collect()).unwrap_or_default();
    let ls = c.ts(15.0, 600, Color::WHITE);
    let lw = m.text_width(&letter, &ls);
    c.text((ic.x + (ic.w - lw) / 2.0, ic.y + (ic.h - 15.0 * 1.3) / 2.0), letter, ls);
    let tx = ic.x + set::CARD_IC + set::SIC_GAP + 2.0;
    let tw = rect.x + rect.w - set::NAV_PAD - tx;
    let (ts, ls) = (c.ts(14.0, 600, c.text_color()), c.ts(12.0, 400, c.text2()));
    let ty = rect.y + (rect.h - 18.0 - 16.0) / 2.0;
    c.text((tx, ty + (18.0 - 14.0 * 1.3) / 2.0), m.ellipsize(name, tw, &ts), ts);
    c.text((tx, ty + 18.0 + (16.0 - 12.0 * 1.3) / 2.0), m.ellipsize(CARD_LINE, tw, &ls), ls);
    c.names.push((rect, format!("{name} {CARD_LINE}")));
    c.hits.push(Hit { rect, action });
}

/// What the search found, in `area`: a setting's title over its section's
/// name, a section by its name alone; as many as the sidebar holds.
fn results(c: &mut Ctx, nav: &SettingsNav, area: RectF, m: &mut dyn Measure) {
    if nav.results.is_empty() {
        let st = c.ts(13.0, 400, c.text2());
        c.text((area.x + set::NAV_PAD, area.y + set::GROUP_SEP), "Ничего не найдено", st);
        return;
    }
    let mut y = area.y + set::GROUP_SEP;
    // All of them: those below the window's bottom scroll into sight.
    for (i, hit) in nav.results.iter().enumerate() {
        let row = RectF::new(area.x, y, area.w, set::RESULT_H);
        let action = Action::SettingsNav(NavAction::Result(i));
        shade(c, &format!("settings-found-{i}"), row, &action);
        let section = section_of(hit.section);
        let (icon, colors) = section.icon(&c.input.theme.accent);
        let ic = RectF::new(row.x + set::NAV_PAD, row.y + (row.h - set::SIC) / 2.0, set::SIC, set::SIC);
        c.squircle(&format!("settings-found-ic-{i}"), ic, icon, colors);
        let tx = ic.x + set::SIC + set::SIC_GAP;
        let tw = row.x + row.w - set::NAV_PAD - tx;
        let ts = c.ts(13.5, 500, c.text_color());
        if hit.label == section.name() {
            c.text((tx, row.y + (row.h - 13.5 * 1.3) / 2.0), m.ellipsize(hit.label, tw, &ts), ts);
        } else {
            let ss = c.ts(11.5, 400, c.text2());
            let ty = row.y + (row.h - 17.0 - 14.0) / 2.0;
            c.text((tx, ty + (17.0 - 13.5 * 1.3) / 2.0), m.ellipsize(hit.label, tw, &ts), ts);
            c.text((tx, ty + 17.0 + (14.0 - 11.5 * 1.3) / 2.0), m.ellipsize(section.name(), tw, &ss), ss);
        }
        c.hits.push(Hit { rect: row, action });
        y += set::RESULT_H + set::NAV_GAP;
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn scene_with(t: &Theme, nav: &SettingsNav, section: usize) -> Scene {
        let v = SECTIONS[section].sample();
        let mut inp = input(t, &[]);
        inp.settings = Some(&v);
        inp.settings_nav = Some(nav);
        build(&inp, &mut Mono)
    }

    #[test]
    fn groups_with_hairlines_and_the_card_on_top() {
        let t = theme();
        let nav = SettingsNav { user: "demo", ..Default::default() };
        let s = scene_with(&t, &nav, section::KEYBOARD);
        assert!(plate(&s, "settings-card").is_none(), "the card is lit only when Аккаунты are open");
        let opens: Vec<_> = s.hits.iter().filter(|h| h.action == Action::Settings(SettingsAction::Section(section::ACCOUNTS))).collect();
        assert_eq!(opens.len(), 1, "Аккаунты only on the card, no row besides");
        assert_eq!(opens[0].rect.h, set::CARD_H, "the card opens Аккаунты");
        assert!(plate(&scene_with(&t, &nav, section::ACCOUNTS), "settings-card").is_some(), "lit when open");
        let texts = texts(&s);
        assert!(texts.contains(&"demo") && texts.contains(&"Аккаунты и ключи") && texts.contains(&"D"), "the user's name and its letter: {texts:?}");
        assert!(texts.contains(&"ПРОГРАММЫ"), "the programs' group is captioned");
        // Настройки → System Brain: one row among the programs opens the System Brain window (its page has no body here).
        assert!(texts.contains(&"System Brain") && !texts.contains(&"Помощник"), "System Brain is reached from Settings: {texts:?}");
        assert_eq!(s.hits.iter().filter(|h| h.action == Action::Settings(SettingsAction::Section(section::ASSISTANT))).count(), 1);
        let row_y = |i: usize| s.hits.iter().find(|h| h.action == Action::Settings(SettingsAction::Section(i))).map(|h| h.rect.y).unwrap();
        assert!(row_y(section::REPORT) < row_y(section::TERMINAL) && row_y(section::TERMINAL) < row_y(section::SCREENSHOTS), "the programs after the system");
        let nameless = scene_with(&t, &SettingsNav::default(), section::KEYBOARD);
        assert!(super::super::super::testkit::texts(&nameless).contains(&"Аккаунты"), "a window that does not know the user: «Аккаунты»");
        for g in 0..SIDEBAR.len() {
            assert!(plate(&s, &format!("settings-sep-{g}")).is_some(), "a hairline before group {g}");
        }
        let side = plate(&s, "settings-side").unwrap();
        assert!(!s.hits.iter().any(|h| h.action == Action::Settings(SettingsAction::Section(section::SHORTCUTS)) && h.rect.x < side.x + side.w), "Сочетания is a page under Клавиатура: no row of its own");
        // Its row ends Клавиатура's page: on a tall screen it is in sight.
        let tall = super::super::tests::scene_on(&t, (1920.0, 1600.0), SECTIONS[section::KEYBOARD].sample());
        let tall_side = plate(&tall, "settings-side").unwrap();
        assert!(tall.hits.iter().any(|h| h.action == Action::Settings(SettingsAction::Section(section::SHORTCUTS)) && h.rect.x > tall_side.x + tall_side.w), "a row of Клавиатура opens it");
        let last = s.hits.iter().filter(|h| h.rect.x < side.x + side.w && matches!(h.action, Action::Settings(SettingsAction::Section(_)))).map(|h| h.rect.y + h.rect.h).fold(0.0, f32::max);
        assert!(last <= side.y + side.h, "every row inside the panel");
        // Сочетания open: Клавиатура's row is lit.
        let s = scene_with(&t, &SettingsNav::default(), section::SHORTCUTS);
        assert!(plate(&s, &format!("settings-nav-{}", section::KEYBOARD)).is_some());
    }

    #[test]
    fn the_search_field_finds_and_its_results_take_the_groups_place() {
        let t = theme();
        let results = search("прокрутк");
        let nav = SettingsNav { search: FieldView { text: "прокрутк", caret: 16, anchor: 16, focused: true, ..Default::default() }, results: &results, ..Default::default() };
        let s = scene_with(&t, &nav, section::KEYBOARD);
        let field = s.hits.iter().find(|h| matches!(h.action, Action::SettingsNav(NavAction::Search(_)))).expect("the field takes a press").rect;
        let side = plate(&s, "settings-side").unwrap();
        assert_eq!(field.y, side.y + set::SEARCH_X, "as far in from the panel's top as from its sides: no empty band over it");
        assert!(field.x - side.x >= set::SEARCH_X && side.x + side.w - (field.x + field.w) >= set::SEARCH_X, "clear of the panel's sides");
        assert!(s.hits.iter().any(|h| h.action == Action::SettingsNav(NavAction::Result(0))));
        assert!(texts(&s).iter().any(|t| t.starts_with("Естественн")), "{:?}", texts(&s));
        assert!(plate(&s, "settings-sep-0").is_none(), "no groups while it finds");
        let none = SettingsNav { search: FieldView { text: "ыыы", ..Default::default() }, ..Default::default() };
        assert!(texts(&scene_with(&t, &none, 0)).contains(&"Ничего не найдено"));
    }

    #[test]
    fn the_row_pressed_is_lit_before_its_model_comes() {
        // Клавиатура's model is still drawn; the window has gone to Wi-Fi.
        let t = theme();
        let nav = SettingsNav { open: Some(SectionId::Wifi), ..Default::default() };
        let s = scene_with(&t, &nav, section::KEYBOARD);
        assert!(plate(&s, &format!("settings-nav-{}", section::WIFI)).is_some(), "the pressed row does not go dark");
        assert!(plate(&s, &format!("settings-nav-{}", section::KEYBOARD)).is_none(), "the one left is not lit with it");
    }

    #[test]
    fn the_open_rows_plate_glides_to_the_row_pressed() {
        let t = theme();
        let rect = |s: &Scene, id: &str| plate(s, id).unwrap_or_else(|| panic!("no {id}"));
        let nav = SettingsNav { open: Some(SectionId::Wifi), ..Default::default() };
        let s = scene_with(&t, &nav, section::WIFI);
        let wifi = format!("settings-nav-{}", section::WIFI);
        let (key, chosen) = s.slides.iter().find(|(k, _)| k == OPEN_SLIDE).expect("the open row's plate is a slide").clone();
        let row = |i: usize| s.hits.iter().find(|h| h.action == Action::Settings(SettingsAction::Section(i))).expect("a row").rect;
        let (card, open) = (row(CARD.index()), row(section::WIFI));
        assert_eq!(rect(&s, &wifi), open, "at rest it lies under its row");
        // Half way from the card to Wi-Fi: between the two.
        let half = [(key, SlideAt { at: chosen as f32 / 2.0, speed: 0.0, alpha: 1.0, from: None })];
        let v = SECTIONS[section::WIFI].sample();
        let mut inp = input(&t, &[]);
        inp.settings = Some(&v);
        inp.settings_nav = Some(&nav);
        inp.slides = &half;
        let r = rect(&build(&inp, &mut Mono), &wifi);
        assert!(r.y > card.y && r.y < open.y, "on its way: {r:?} between {card:?} and {open:?}");
        assert_eq!(plate(&s, &format!("{wifi}-shade")), None, "at rest the plate is all it has");
        assert_eq!(plate(&build(&inp, &mut Mono), &format!("{wifi}-shade")), Some(open), "meanwhile the row pressed is shaded, never bare");
    }

    #[test]
    fn no_two_plates_of_the_window_share_an_id() {
        // A plate is drawn by its id: two with one id are one element, drawn
        // with the colours of whichever came last and not put out where it went.
        let t = theme();
        let nav = SettingsNav { back: true, forward: true, ..Default::default() };
        for (section, sec) in SECTIONS.iter().enumerate() {
            let s = scene_with(&t, &nav, section);
            let mut seen = std::collections::HashSet::new();
            for p in &s.prims {
                if let Prim::Plate { id, .. } | Prim::Shadow { id, .. } | Prim::Backdrop { id, .. } = p {
                    assert!(seen.insert(id.as_str()), "{}: {id} twice", sec.name());
                }
            }
        }
    }

    #[test]
    fn back_and_forward_act_only_where_there_is_somewhere_to_go() {
        let t = theme();
        let nav = SettingsNav { back: true, ..Default::default() };
        let s = scene_with(&t, &nav, section::KEYBOARD);
        assert!(s.hits.iter().any(|h| h.action == Action::SettingsNav(NavAction::Back)));
        assert!(!s.hits.iter().any(|h| h.action == Action::SettingsNav(NavAction::Forward)));
    }

    #[test]
    fn a_found_setting_is_lit_on_its_page() {
        let t = theme();
        let nav = SettingsNav { highlight: Some("Естественная прокрутка"), ..Default::default() };
        let s = scene_with(&t, &nav, section::MOUSE);
        assert!(s.prims.iter().any(|p| format!("{p:?}").contains("set-scroll-found")), "a ring around the row");
    }
}

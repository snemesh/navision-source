// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Звук → «Библиотека»: the user's sound files to go through
//! one by one — the event a sound is being picked for and how many are
//! heard on top; «Звуки» with the filters and the kind in its head; a row
//! per file with «Прослушать», a star and «Назначить», the chosen row's
//! length and fade under it; the keys under the list, the folder at the
//! bottom. Its menus are the page's pop-up buttons ([`super::picker`]).

use super::picker::{self, pk};
use super::*;
use nova_settings::{LibraryMenu, LibraryModel, LibraryRow, SoundsAction};

/// A file's row: its height, the round «Прослушать», the star's room.
const ROW_H: f32 = 52.0;
const PLAY: f32 = 28.0;
const STAR: f32 = 28.0;
/// The dot of a sound not heard yet.
const DOT: f32 = 7.0;
/// Between the parts of a row.
const GAP: f32 = 10.0;
/// The «Прослушано» bar.
const BAR_H: f32 = 6.0;
/// «Назначить», a pill.
const GIVE_H: f32 = 26.0;
const GIVE_PAD: f32 = 12.0;
/// What a press of a key does, under the list.
const KEYS: &str = "↑ ↓ — следующий звук, и он сразу играет · Пробел — ещё раз · S — звёздочка · Enter — назначить";

/// The library tab at `area`'s top.
pub(super) fn draw(v: &LibraryModel, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
    let (x, w) = (area.x, area.w);
    let mut buttons = Buttons::default();
    let y = head(v, c, x, area.y, w, &mut buttons, m);
    let y = filters(v, c, x, y + row::GROUP_GAP, w, &mut buttons, m);
    let mut y = list(v, c, x, y, w, m);
    if !v.rows.is_empty() {
        y = c.footnotes(x, y, w, f32::INFINITY, &[KEYS], m);
    }
    folder(v, c, x, y + row::GROUP_GAP, w, m);
    // The open menu, over everything else of the page.
    let close = SoundsAction::CloseMenu.into();
    match v.menu {
        Some(LibraryMenu::Event) => {
            let pick = |at| SoundsAction::LibPick(LibraryMenu::Event, at).into();
            picker::list(c, "set-lib-events-menu", buttons.event, (&v.events, v.event), &pick, close, m);
        }
        Some(LibraryMenu::Kind) => {
            let pick = |at| SoundsAction::LibPick(LibraryMenu::Kind, at).into();
            picker::list(c, "set-lib-kinds-menu", buttons.kind, (&v.kinds, v.kind), &pick, close, m);
        }
        None => {}
    }
}

/// Where the pop-up buttons went, for their menus.
#[derive(Default)]
struct Buttons {
    event: RectF,
    kind: RectF,
}

/// The event a sound is picked for, and how much of the folder was heard.
fn head(v: &LibraryModel, c: &mut Ctx, x: f32, y: f32, w: f32, b: &mut Buttons, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, "set-lib-head", x, y, w);
    let pw = picker::width(c, &v.events, m);
    let now = if v.event == 0 { "Звуки только играют: назначить их некуда".to_string() } else { format!("Сейчас у события: {}", v.now) };
    let at = g.row(c, Row::new("set-lib-for", "Подбираю звук для", &now, Trail::Space(pw, pk::H)), m).control;
    b.event = RectF::new(at.x, at.y, pw, pk::H);
    let label = v.events.get(v.event).cloned().unwrap_or_default();
    let open = v.menu == Some(LibraryMenu::Event);
    picker::button(c, "set-lib-for-pick", b.event, &label, open, SoundsAction::LibMenu(LibraryMenu::Event).into(), m);
    if v.total > 0 {
        let r = g.custom(c, HEARD_H, 0.0);
        heard(v, c, r, m);
    }
    g.end(c)
}

/// The row of «Прослушано»: its line, the bar and the line under it.
const HEARD_H: f32 = 72.0;

/// «Прослушано N из M» and a bar of it, the stars beside.
fn heard(v: &LibraryModel, c: &mut Ctx, r: RectF, m: &mut dyn Measure) {
    let (ts, ss) = (c.ts(row::TITLE.0, 600, c.text_color()), c.ts(row::SUB.0, 400, c.text2()));
    let tx = r.x + row::PAD;
    let ty = r.y + (HEARD_H - row::TITLE.1 - 8.0 - BAR_H - 6.0 - row::SUB.1) / 2.0;
    c.text((tx, ty + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), format!("Прослушано {} из {}", v.heard, v.total), ts);
    let stars = format!("★ {}", v.stars);
    let sw = m.text_width(&stars, &ss);
    c.text((r.x + r.w - row::PAD - sw, ty + 1.0), stars, ss);
    let track = RectF::new(tx, ty + row::TITLE.1 + 8.0, r.w - 2.0 * row::PAD, BAR_H);
    let tr = c.pal().track;
    c.plate("set-lib-heard-track", track, PlateStyle::fill(BAR_H / 2.0, tr, tr));
    let done = v.heard.min(v.total) as f32 / v.total.max(1) as f32;
    if done > 0.0 {
        let a = c.accent();
        let fill = RectF::new(track.x, track.y, (track.w * done).max(BAR_H), BAR_H);
        c.plate("set-lib-heard-bar", fill, PlateStyle::fill(BAR_H / 2.0, a[0], a[1]));
    }
    let left = v.total.saturating_sub(v.heard);
    let sub = if left == 0 { "Ты прослушал всё".to_string() } else { format!("Осталось {left}: они отмечены точкой") };
    c.text((tx, track.y + BAR_H + 6.0), sub, ss);
}

/// The list's head: «Звуки», then «Все», «Не прослушаны», «Избранные» and
/// the kind at the right — under each other when the window is narrow.
/// Returns where the list starts.
fn filters(v: &LibraryModel, c: &mut Ctx, x: f32, y: f32, w: f32, b: &mut Buttons, m: &mut dyn Measure) -> f32 {
    // Nothing to filter: the list says why, a group's gap under the head.
    if v.total == 0 {
        return y;
    }
    let labels = [format!("Все · {}", v.total), format!("Не прослушаны · {}", v.total.saturating_sub(v.heard)), format!("★ Избранные · {}", v.stars)];
    let items: Vec<(&str, bool)> = labels.iter().enumerate().map(|(i, l)| (l.as_str(), i == v.filter)).collect();
    let (sw, pw, h) = (c.segments_width(&items, m), picker::width(c, &v.kinds, m), Size::M.height());
    let title = "Звуки";
    let st = c.ts(13.0, 600, c.text_color());
    let tw = m.text_width(title, &st);
    let one_line = tw + 2.0 * GAP + sw + GAP + pw <= w;
    c.text((x + 2.0, y + (h - 13.0 * 1.3) / 2.0), title, st);
    let right = x + w;
    let (seg_x, seg_y, kind) = if one_line {
        (right - pw - GAP - sw, y, RectF::new(right - pw, y + (h - pk::H) / 2.0, pw, pk::H))
    } else {
        (x, y + h + GAP, RectF::new(right - pw, y + (h - pk::H) / 2.0, pw, pk::H))
    };
    let seg = RectF::new(seg_x, seg_y, sw.min(w), h);
    let pick = |i| SoundsAction::LibFilter(i).into();
    let input = c.input;
    let hovered = |r: RectF, i: usize| input.hover.is_some_and(|hv| crate::chrome::hover::is_hit(hv, r, &pick(i)));
    let rects = c.segments("set-lib-filter-seg", seg.x, seg.y + h / 2.0, seg.w, &items, Tint::Clear, false, &hovered, m);
    for (i, r) in rects.into_iter().enumerate() {
        c.hits.push(Hit { rect: r, action: pick(i) });
    }
    b.kind = kind;
    let label = v.kinds.get(v.kind).cloned().unwrap_or_default();
    picker::button(c, "set-lib-kind-pick", b.kind, &label, v.menu == Some(LibraryMenu::Kind), SoundsAction::LibMenu(LibraryMenu::Kind).into(), m);
    seg.y + h + row::HEAD.1 + 4.0
}

/// «Папка библиотеки» and «Открыть папку», at the bottom.
fn folder(v: &LibraryModel, c: &mut Ctx, x: f32, y: f32, w: f32, m: &mut dyn Measure) {
    let mut g = Group::new(c, "set-lib-folder-group", x, y, w);
    let sub = format!("{} · положите туда mp3, ogg, flac или wav", v.dir);
    let label = "Открыть папку";
    let bw = c.button_width(Size::S, label, m);
    let at = g.row(c, Row::new("set-lib-folder", "Папка библиотеки", &sub, Trail::Space(bw, Size::S.height())), m).control;
    c.row_buttons("set-lib-folder-open", "Папка библиотеки", at.x + at.w, at.y, Size::S, &[(Tint::Clear, label, SoundsAction::LibFolder.into())], m);
    g.end(c);
}

/// The files, or why there are none; returns its bottom.
fn list(v: &LibraryModel, c: &mut Ctx, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, "set-lib-list", x, y, w);
    if v.rows.is_empty() {
        let (title, sub) = match (v.scanning, v.total) {
            (true, 0) => ("Ищу звуки в папке…", ""),
            (false, 0) => ("В папке пока нет звуков", "Положи туда файлы mp3, ogg, flac или wav — они появятся здесь"),
            _ => ("Под фильтр ничего не подходит", "Выбери «Все» или другой раздел"),
        };
        g.row(c, Row::new("set-lib-empty", title, sub, Trail::None), m);
        return g.end(c);
    }
    let give_w = give_width(c, m);
    // The part of the page in the window, and as much again above and
    // below for the scroll's run: a library of hundreds of files lays out
    // the dozen rows in it, the rest only take their place (#1038).
    let sight = c.seen.map(|(view, scrolled)| (view.y + scrolled - view.h, view.y + scrolled + 2.0 * view.h));
    for (i, r) in v.rows.iter().enumerate() {
        let cur = v.cur == Some(i);
        if !cur && sight.is_some_and(|(top, bottom)| g.y() + ROW_H < top || g.y() > bottom) {
            g.skip(ROW_H);
            continue;
        }
        let rect = g.custom(c, ROW_H, PLAY + GAP);
        file(c, i, r, rect, cur, (v.event > 0).then_some(give_w), m);
        if cur {
            // The row and its cut are what the arrows went to: kept in sight.
            let end = cut(v, c, &mut g, x, m);
            c.keep = Some(RectF::new(rect.x, rect.y, rect.w, end - rect.y));
        }
    }
    g.end(c)
}

/// How wide «Назначить» is, and «✓ Назначен» in its place.
fn give_width(c: &Ctx, m: &mut dyn Measure) -> f32 {
    let st = c.ts(12.5, 500, c.text_color());
    (m.text_width("Назначить", &st).max(m.text_width("✓ Назначен", &st)) + 2.0 * GIVE_PAD).ceil()
}

/// A file's row: dot, «Прослушать», name and what it is, its length, the
/// star and «Назначить» (`give`: its width, when there is an event to give to).
fn file(c: &mut Ctx, i: usize, r: &LibraryRow, rect: RectF, cur: bool, give: Option<f32>, m: &mut dyn Measure) {
    let id = format!("set-lib-{i}");
    let listen = Action::from(SoundsAction::LibPlay(i));
    if cur {
        let lit = c.accent()[1].with_alpha(if c.dark() { 0.22 } else { 0.10 });
        c.plate(format!("{id}-cur"), RectF::new(rect.x + 4.0, rect.y + 3.0, rect.w - 8.0, rect.h - 6.0), PlateStyle::fill(10.0, lit, lit));
    } else if c.hovered(rect, &listen) {
        let shade = c.pal().line;
        c.plate(format!("{id}-hover"), rect, PlateStyle::fill(0.0, shade, shade));
    }
    // The row itself listens; its buttons, pushed after, are over it.
    c.hits.push(Hit { rect, action: listen.clone() });
    let cy = rect.y + rect.h / 2.0;
    if !r.heard {
        let a = c.accent()[1];
        c.plate(format!("{id}-new"), RectF::new(rect.x + (row::PAD - DOT) / 2.0, cy - DOT / 2.0, DOT, DOT), PlateStyle::fill(DOT / 2.0, a, a));
    }
    let play = RectF::new(rect.x + row::PAD, cy - PLAY / 2.0, PLAY, PLAY);
    super::sounds::play(c, &format!("{id}-play"), play, listen);

    // From the right: «Назначить», the star, the length.
    let mut right = rect.x + rect.w - row::PAD;
    if let Some(gw) = give {
        right -= gw;
        give_button(c, &id, RectF::new(right, cy - GIVE_H / 2.0, gw, GIVE_H), i, r.given, m);
        right -= GAP;
    }
    right -= STAR;
    let star = RectF::new(right, cy - STAR / 2.0, STAR, STAR);
    star_button(c, &id, star, i, r.star);
    let ss = c.ts(row::SUB.0, 400, c.text2());
    let secs_w = m.text_width(&r.secs, &ss);
    right -= GAP + secs_w;
    c.text((right, cy - row::SUB.0 * 1.3 / 2.0), r.secs.clone(), ss);

    let tx = play.x + PLAY + GAP;
    let room = right - GAP - tx;
    let ts = c.ts(row::TITLE.0, if r.heard { 500 } else { 650 }, c.text_color());
    let ty = rect.y + (rect.h - row::TITLE.1 - row::SUB.1) / 2.0;
    c.text((tx, ty + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), m.ellipsize(&r.name, room, &ts), ts);
    c.text((tx, ty + row::TITLE.1 + (row::SUB.1 - row::SUB.0 * 1.3) / 2.0), m.ellipsize(&r.about, room, &ss), ss);
}

/// The star of row `i`: an outline, filled once given.
fn star_button(c: &mut Ctx, id: &str, r: RectF, i: usize, on: bool) {
    let action = Action::from(SoundsAction::LibStar(i));
    if c.hovered(r, &action) {
        let shade = c.pal().line;
        c.plate(format!("{id}-star-hover"), r, PlateStyle::fill(r.h / 2.0, shade, shade));
    }
    let g = 18.0;
    let color = if on { c.input.theme.accent.warning } else { c.text2() };
    c.icon(RectF::new(r.x + (r.w - g) / 2.0, r.y + (r.h - g) / 2.0, g, g), if on { Icon::StarOn } else { Icon::Star }, color);
    c.hits.push(Hit { rect: r, action });
}

/// «Назначить», an accent pill as the kit's main button, or «✓ Назначен»
/// once the chosen event plays the row.
fn give_button(c: &mut Ctx, id: &str, r: RectF, i: usize, given: bool, m: &mut dyn Measure) {
    let ink = if given { c.tick() } else { c.on_accent() };
    let st = c.ts(12.5, if given { 500 } else { 600 }, ink);
    let label = if given { "✓ Назначен" } else { "Назначить" };
    let lw = m.text_width(label, &st);
    if !given {
        let action = Action::from(SoundsAction::LibGive(i));
        let [top, bottom] = c.accent();
        // Lit under the pointer: the darker end over the whole pill.
        let style = if c.hovered(r, &action) { PlateStyle::fill(r.h / 2.0, bottom, bottom) } else { c.gradient(r.h / 2.0, [top, bottom]) };
        c.plate(format!("{id}-give"), r, style);
        c.hits.push(Hit { rect: r, action });
    }
    c.text((r.x + (r.w - lw) / 2.0, r.y + (r.h - 12.5 * 1.3) / 2.0), label, st);
}

/// Under the chosen row, on a faint accent and from where its name starts:
/// how long its sound plays, and whether it fades; returns where they end.
fn cut(v: &LibraryModel, c: &mut Ctx, g: &mut Group, x: f32, m: &mut dyn Measure) -> f32 {
    let lens: Vec<&str> = v.cut.lens.iter().map(String::as_str).collect();
    let items = one_of(&lens, v.cut.len);
    let inset = PLAY + GAP;
    let w = g.width();
    let (tx, right) = (x + row::PAD + inset, x + w - row::PAD);
    let sw = c.segments_width(&items, m).min(right - tx);
    let (title, sub) = ("Длина", "Сколько играет событие от начала файла");
    let text_w = m.text_width(title, &c.ts(row::TITLE.0, 500, c.text_color())).max(m.text_width(sub, &c.ts(row::SUB.0, 400, c.text2())));
    // A narrow window puts the lengths under the words.
    let beside = tx + text_w + row::TRAIL_GAP + sw <= right;
    let len_h = if beside { row::H_SUB } else { row::H_SUB + row::BELOW_GAP + Size::M.height() + row::BELOW_PAD };
    let tint = c.accent()[1].with_alpha(if c.dark() { 0.10 } else { 0.05 });
    c.plate("set-lib-cut", RectF::new(x, g.y(), w, len_h + row::H_SUB), PlateStyle::fill(0.0, tint, tint));

    let r = g.custom(c, len_h, inset);
    words(c, (tx, r.y), title, sub);
    let (sx, cy) = if beside { (right - sw, r.y + row::H_SUB / 2.0) } else { (tx, r.y + row::H_SUB + row::BELOW_GAP + Size::M.height() / 2.0) };
    let pick = |i| Action::from(SoundsAction::LibLen(i));
    let input = c.input;
    let hovered = |b: RectF, i: usize| input.hover.is_some_and(|h| crate::chrome::hover::is_hit(h, b, &pick(i)));
    for (i, b) in c.segments("set-lib-len-seg", sx, cy, sw, &items, Tint::Clear, false, &hovered, m).into_iter().enumerate() {
        c.hits.push(Hit { rect: b, action: pick(i) });
    }

    let r = g.custom(c, row::H_SUB, inset);
    words(c, (tx, r.y), "Затухание в конце", "Мягко гаснет, если файл длиннее");
    let sy = r.y + (row::H_SUB - SWITCH_H) / 2.0;
    c.switch("set-lib-fade-sw", "Затухание в конце", right - SWITCH_W, sy, v.cut.fade, SoundsAction::LibFade.into());
    r.y + r.h
}

/// A title and the line under it, in a row of [`row::H_SUB`] from `y`.
fn words(c: &mut Ctx, (x, y): (f32, f32), title: &str, sub: &str) {
    let (ts, ss) = (c.ts(row::TITLE.0, 500, c.text_color()), c.ts(row::SUB.0, 400, c.text2()));
    let ty = y + (row::H_SUB - row::TITLE.1 - row::SUB.1) / 2.0;
    c.text((x, ty + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), title, ts);
    c.text((x, ty + row::TITLE.1 + (row::SUB.1 - row::SUB.0 * 1.3) / 2.0), sub, ss);
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;
    use nova_settings::{CutModel, SoundsModel};

    fn row(i: usize) -> LibraryRow {
        let name = format!("universfield-swoosh-{i:02}");
        LibraryRow { name, about: "Вжух".into(), secs: "2,5 с".into(), heard: i.is_multiple_of(2), star: i == 1, given: i == 2 }
    }

    /// The library with `n` files, the second chosen, giving to an event.
    fn model(n: usize, menu: Option<LibraryMenu>) -> SoundsModel {
        let events: Vec<String> = std::iter::once("Просто слушаю".to_string()).chain((0..20).map(|i| format!("Событие {i}"))).collect();
        let kinds = ["Все разделы", "Вжух · 30", "Удар · 6"].map(String::from).to_vec();
        let cut = CutModel { lens: ["0,3 с", "0,5 с", "0,9 с", "1,5 с", "3 с"].map(String::from).to_vec(), len: 2, fade: true };
        let library = LibraryModel {
            dir: "~/.local/share/nova/sounds".into(),
            rows: (0..n).map(row).collect(),
            total: n,
            heard: n / 2,
            stars: 1,
            kinds,
            events,
            event: 3,
            now: "Мягкий · Рабочий стол".into(),
            menu,
            cur: Some(1),
            cut,
            ..Default::default()
        };
        SoundsModel { tab: 1, library, ..Default::default() }
    }

    fn library(n: usize, menu: Option<LibraryMenu>) -> SettingsView<'static> {
        model(n, menu).into()
    }

    fn at(v: &SettingsView<'static>, size: (f32, f32), offset: f32) -> Scene {
        let t = theme();
        let mut inp = input(&t, &[]);
        inp.settings = Some(v);
        let scrolls = Scrolls { page: ScrollAsk { offset, over: 0.0 }, ..Default::default() };
        crate::build_settings(&inp, size, size.0, scrolls, &mut Mono)
    }

    /// The page scrolled `offset` past the library's top: «Выход и вход»
    /// and «Звуки интерфейса» stand over it.
    fn app(v: &SettingsView<'static>, size: (f32, f32), offset: f32) -> Scene {
        let s = at(v, size, 0.0);
        let top = plate(&s, "set-lib-head").map_or(0.0, |h| h.y - s.scroll(ScrollPart::Page).unwrap().view.y);
        at(v, size, top + offset)
    }

    fn has(s: &Scene, a: SoundsAction) -> bool {
        s.hits.iter().any(|h| h.action == Action::from(a))
    }

    #[test]
    fn a_file_can_be_heard_starred_and_given() {
        let s = app(&library(3, None), (1331.0, 922.0), 0.0);
        for i in 0..3 {
            assert!(has(&s, SoundsAction::LibPlay(i)) && has(&s, SoundsAction::LibStar(i)), "row {i}");
        }
        assert!(has(&s, SoundsAction::LibGive(0)));
        assert!(!has(&s, SoundsAction::LibGive(2)), "the event plays it already");
        assert!(texts(&s).contains(&"✓ Назначен"));
        assert!(has(&s, SoundsAction::LibFolder) && has(&s, SoundsAction::LibMenu(LibraryMenu::Event)));
        assert!(has(&s, SoundsAction::LibFilter(1)) && has(&s, SoundsAction::LibMenu(LibraryMenu::Kind)));
        assert!(plate(&s, "set-lib-0-new").is_none() && plate(&s, "set-lib-1-new").is_some(), "the unheard one has its dot");
        assert!(texts(&s).contains(&"Прослушано 1 из 3"));
        assert!(has(&s, SoundsAction::LibLen(4)) && has(&s, SoundsAction::LibFade), "the chosen row's cut");
        assert!(plate(&s, "set-lib-1-cur").is_some());
    }

    #[test]
    fn the_chosen_row_and_its_cut_are_asked_to_be_in_sight() {
        let s = app(&library(30, None), (760.0, 520.0), 0.0);
        let page = *s.scroll(ScrollPart::Page).unwrap();
        let keep = page.keep.expect("the chosen row");
        let row = plate(&s, "set-lib-1-cur").unwrap();
        assert!((keep.y + page.view.y - page.offset - row.y).abs() < 4.0, "from the row's top: {keep:?} {row:?}");
        assert!(keep.h > 3.0 * row.h, "with its cut under it: {keep:?}");
        let mut m = model(30, None);
        m.library.cur = None;
        assert!(app(&m.into(), (760.0, 520.0), 0.0).scroll(ScrollPart::Page).unwrap().keep.is_none(), "none chosen: nothing to keep");
    }

    /// #1038: the page is as tall as its files; the rows drawn are those in sight.
    #[test]
    fn rows_out_of_sight_take_their_place_and_draw_nothing() {
        let rows = |s: &Scene| (0..400).filter(|&i| has(s, SoundsAction::LibPlay(i))).collect::<Vec<_>>();
        let top = app(&library(400, None), (760.0, 520.0), 0.0);
        let shown = rows(&top);
        assert!(shown.contains(&0) && shown.len() < 40, "the first rows only: {shown:?}");
        let max = top.scroll(ScrollPart::Page).unwrap().max;
        assert!(max > 390.0 * ROW_H, "the page keeps the place of them all: {max}");
        let end = at(&library(400, None), (760.0, 520.0), max);
        let shown = rows(&end);
        assert!(shown.contains(&399) && !shown.contains(&0) && shown.len() < 40, "scrolled to the end: {shown:?}");
    }

    #[test]
    fn a_rows_buttons_are_over_the_row() {
        let s = app(&library(3, None), (1331.0, 922.0), 0.0);
        let star = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::LibStar(0))).unwrap().rect;
        let (cx, cy) = (star.x + star.w / 2.0, star.y + star.h / 2.0);
        assert_eq!(s.top_hit(cx, cy).map(|h| h.action.clone()), Some(Action::from(SoundsAction::LibStar(0))));
        let row = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::LibPlay(0)) && h.rect.w > 200.0).unwrap().rect;
        assert_eq!(s.top_hit(row.x + row.w / 2.0, row.y + 4.0).map(|h| h.action.clone()), Some(Action::from(SoundsAction::LibPlay(0))));
    }

    #[test]
    fn just_listening_has_nothing_to_give() {
        let mut m = model(3, None);
        m.library.event = 0;
        let s = app(&m.into(), (1331.0, 922.0), 0.0);
        assert!(!(0..3).any(|i| has(&s, SoundsAction::LibGive(i))));
        assert!(has(&s, SoundsAction::LibPlay(0)));
    }

    #[test]
    fn a_long_menu_goes_in_columns_and_stays_on_the_page_whole() {
        for (size, offset) in [((760.0, 520.0), 0.0), ((1331.0, 922.0), 0.0), ((760.0, 520.0), 400.0)] {
            let s = app(&library(30, Some(LibraryMenu::Event)), size, offset);
            let page = *s.scroll(ScrollPart::Page).unwrap();
            let list = plate(&s, "set-lib-events-menu").unwrap();
            assert!(list.y >= page.view.y && list.y + list.h <= page.view.y + page.view.h, "{size:?}: {list:?} in {:?}", page.view);
            assert!(list.x >= 0.0 && list.x + list.w <= size.0, "{size:?}: {list:?}");
            for at in 0..21 {
                let hit = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::LibPick(LibraryMenu::Event, at)));
                let hit = hit.unwrap_or_else(|| panic!("{size:?}: event {at} can be chosen")).rect;
                assert!(hit.y >= list.y && hit.y + hit.h <= list.y + list.h && hit.x >= list.x && hit.x + hit.w <= list.x + list.w + 0.5);
                let (cx, cy) = (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0);
                let top = s.top_hit(cx, cy).map(|h| h.action.clone());
                assert_eq!(top, Some(Action::from(SoundsAction::LibPick(LibraryMenu::Event, at))), "{size:?}: nothing over event {at}");
            }
            let button = plate(&s, "set-lib-for-pick");
            if let Some(b) = button.filter(|b| b.y >= page.view.y && b.y + b.h <= page.view.y + page.view.h) {
                let over = b.y < list.y + list.h && list.y < b.y + b.h && b.x < list.x + list.w && list.x < b.x + b.w;
                assert!(!over, "{size:?}: the menu leaves its button seen: {list:?} over {b:?}");
            }
        }
    }

    #[test]
    fn the_kind_menu_opens_by_its_button() {
        let s = app(&library(5, Some(LibraryMenu::Kind)), (1331.0, 922.0), 0.0);
        let (list, button) = (plate(&s, "set-lib-kinds-menu").unwrap(), plate(&s, "set-lib-kind-pick").unwrap());
        assert_eq!(list.x + list.w, button.x + button.w, "edge on edge");
        assert!(list.y >= button.y + button.h || list.y + list.h <= button.y);
        assert!((0..3).all(|k| has(&s, SoundsAction::LibPick(LibraryMenu::Kind, k))));
    }

    #[test]
    fn an_empty_folder_says_what_to_do() {
        let v: SettingsView<'static> = SoundsModel { tab: 1, ..Default::default() }.into();
        let s = app(&v, (1331.0, 922.0), 0.0);
        assert!(texts(&s).contains(&"В папке пока нет звуков"));
        assert!(has(&s, SoundsAction::LibFolder));
        assert!(!has(&s, SoundsAction::LibFilter(0)), "nothing to filter");
    }
}

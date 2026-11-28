// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Звук → «События»: «События и их звуки» with how many are
//! changed and «Вернуть все»; then the events in groups («Указатель и
//! кнопки», «Окна и столы», «Панели и Помощник», «Терминал»), one row each:
//! ▶, the name (a dot when it plays other than by default) and when it
//! plays, the sound's pop-up button ([`super::super::picker`]) and its
//! set's — «из библиотеки» for a file. The switches that belong to events
//! stand by them: «Щелчки при наведении», «Печать в терминале», «Звук печати
//! системы». The open menu goes over the page.

use super::super::picker::{self, pk};
use super::super::*;
use super::play;
use nova_settings::{EventGroup, SoundMenu, SoundRow, SoundsAction, SoundsModel};

/// The round «Прослушать» at a row's left, and the gap to the text.
const PLAY: f32 = 26.0;
const PLAY_GAP: f32 = 12.0;
/// Between the two pop-up buttons.
const PICK_GAP: f32 = 10.0;
/// The dot of a changed event, after its name.
const DOT: f32 = 7.0;
const DOT_GAP: f32 = 6.0;
/// The least room an event's words keep beside its buttons.
const TEXT_MIN: f32 = 160.0;
/// What a library file's row says in place of its set.
const FROM_LIBRARY: &str = "из библиотеки";
/// Under the last group.
const NOTE: &str = "В строке события: ▶ — прослушать, первое меню — какой звук (любой из наборов, свой файл из библиотеки или «Без звука»), \
                    второе — из какого набора. Точка — звук не тот, что по умолчанию.";

/// The events tab from `area`'s top.
pub(super) fn draw(v: &SoundsModel, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
    let (x, w) = (area.x, area.w);
    let mut y = head(v, c, x, area.y, w, m);
    let lay = Lay::of(v, c, w, m);
    let mut buttons: Vec<Option<(RectF, RectF)>> = vec![None; v.sounds.len()];
    for group in EventGroup::ALL {
        let rows = v.in_group(group);
        if rows.is_empty() {
            continue;
        }
        let top = c.group_title(x, y, group.title());
        let mut g = Group::new(c, format!("set-sounds-{group:?}").to_lowercase(), x, top, w);
        for (i, s) in rows {
            if let Some(key) = s.lead {
                lead(v, c, &mut g, key, m);
            }
            buttons[i] = Some(event(v, c, &mut g, i, s, &lay, m));
        }
        y = g.end(c) + row::GROUP_GAP;
    }
    let wrapped = nova_paint::wrap::lines(NOTE, w - 4.0, usize::MAX, &c.ts(12.0, 400, c.text2()), m);
    let lines: Vec<&str> = wrapped.lines.iter().map(String::as_str).collect();
    c.footnotes(x, y - row::GROUP_GAP, w, f32::INFINITY, &lines, m);
    menu(v, c, &buttons, m);
}

/// «События и их звуки», «N изменены» and «Вернуть все»; returns where
/// the groups start.
fn head(v: &SoundsModel, c: &mut Ctx, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let h = Size::S.height();
    let title = "События и их звуки";
    let st = c.ts(13.0, 600, c.text_color());
    let ty = y + (h - 13.0 * 1.3) / 2.0;
    c.text((x + 2.0, ty), title, st);
    let n = v.changed();
    if n > 0 {
        let tw = m.text_width(title, &st);
        let count = format!("{n} {}", nova_words::plural(n, ["изменено", "изменены", "изменены"]));
        c.text((x + 2.0 + tw + 10.0, ty), count, c.ts(13.0, 400, c.text2()));
    }
    // The way back, while there is somewhere to go back from.
    if v.reassigned {
        c.row_buttons("set-sounds-reset", title, x + w, y, Size::S, &[(Tint::Clear, "Вернуть все", SoundsAction::ResetAll.into())], m);
    }
    y + h + row::GROUP_GAP
}

/// A switch that stands by its events.
fn lead(v: &SoundsModel, c: &mut Ctx, g: &mut Group, key: SettingKey, m: &mut dyn Measure) {
    let (id, title, sub, on) = match key {
        SettingKey::SoundsHover => ("set-sounds-hover", "Щелчки при наведении", "Когда указатель проходит по Доку и кнопкам панели", v.hover),
        SettingKey::SoundsTyping => ("set-sounds-typing", "Печать в терминале", "Тихий щелчок на каждую клавишу в терминале", v.typing),
        SettingKey::SoundsTypingOut => {
            ("set-sounds-typing-out", "Звук печати системы", "Пока терминал печатает вывод по буквам (Настройки → Терминал)", v.typing_out)
        }
        _ => return,
    };
    g.row(c, Row::new(id, title, sub, Trail::Switch(on, Action::Toggle(key))), m);
}

/// How every event's row is laid: the same for all, so a narrow window
/// puts each one's buttons under its text, not only those of the longer ones.
struct Lay {
    pick_w: f32,
    set_w: f32,
    /// The buttons under the text.
    under: bool,
    /// Under the text, the set's button under the sound's: the window is
    /// too narrow for both side by side.
    stack: bool,
}

impl Lay {
    fn of(v: &SoundsModel, c: &Ctx, w: f32, m: &mut dyn Measure) -> Lay {
        let mut sets = v.sets.clone();
        sets.push(FROM_LIBRARY.into());
        let (mut pick_w, set_w) = (picker::width(c, &v.choices, m), picker::width(c, &sets, m));
        // The name must fit beside the buttons; the line under it, when
        // longer, is cut short with «…», as macOS cuts a caption.
        let mut name = |s: &SoundRow| m.text_width(&s.name, &c.ts(row::TITLE.0, 500, c.text_color())) + if s.changed { DOT_GAP + DOT } else { 0.0 };
        let room = w - 2.0 * row::PAD - PLAY - PLAY_GAP;
        let need = v.sounds.iter().map(&mut name).fold(TEXT_MIN, f32::max);
        let under = need + row::TRAIL_GAP + pick_w + PICK_GAP + set_w > room;
        // Under the text the buttons start under ▶: the row's whole width.
        let full = w - 2.0 * row::PAD;
        let stack = under && pick_w + PICK_GAP + set_w > full;
        pick_w = pick_w.min(full);
        Lay { pick_w, set_w: set_w.min(full), under, stack }
    }

    fn height(&self) -> f32 {
        let lines = if self.stack { 2.0 * pk::H + row::BELOW_GAP } else { pk::H };
        if self.under { row::H_SUB + row::BELOW_GAP + lines + row::BELOW_PAD } else { row::H_SUB }
    }
}

/// The row of event `i`; its set's and sound's buttons.
#[allow(clippy::too_many_arguments)] // a drawing step: the page, the frame, the group, which event and how rows lie, and the measure; each is used once
fn event(v: &SoundsModel, c: &mut Ctx, g: &mut Group, i: usize, s: &SoundRow, lay: &Lay, m: &mut dyn Measure) -> (RectF, RectF) {
    let id = format!("set-sound-{i}");
    let rect = g.custom(c, lay.height(), 0.0);
    let cy = rect.y + row::H_SUB / 2.0;
    let p = RectF::new(rect.x + row::PAD, cy - PLAY / 2.0, PLAY, PLAY);
    // «Без звука» has nothing to listen to.
    if s.heard != 0 {
        play(c, &format!("{id}-play"), p, Action::from(SoundsAction::Play(i)));
    }
    let tx = p.x + PLAY + PLAY_GAP;
    let (sound, set) = if lay.under {
        let (bx, by) = (rect.x + row::PAD, rect.y + row::H_SUB + row::BELOW_GAP);
        let (sx, sy) = if lay.stack { (bx, by + pk::H + row::BELOW_GAP) } else { (bx + lay.pick_w + PICK_GAP, by) };
        let set = RectF::new(sx, sy, lay.set_w, pk::H);
        (RectF::new(bx, by, lay.pick_w, pk::H), set)
    } else {
        let right = rect.x + rect.w - row::PAD;
        let by = cy - pk::H / 2.0;
        (RectF::new(right - lay.set_w - PICK_GAP - lay.pick_w, by, lay.pick_w, pk::H), RectF::new(right - lay.set_w, by, lay.set_w, pk::H))
    };
    let room = if lay.under { rect.x + rect.w - row::PAD - tx } else { sound.x - row::TRAIL_GAP - tx };
    text(c, &id, s, (tx, cy, room), m);
    let label = |list: &[String], at: usize| list.get(at).cloned().unwrap_or_default();
    let open = |which| v.menu == Some((i, which));
    let sound_label = label(&v.choices, s.heard);
    picker::button(c, &format!("{id}-pick"), sound, &sound_label, open(SoundMenu::Sound), SoundsAction::Menu(i, SoundMenu::Sound).into(), m);
    if s.file {
        let st = c.ts(13.0, 400, c.text2());
        c.text((set.x + 2.0, set.y + (pk::H - 13.0 * 1.3) / 2.0), FROM_LIBRARY, st);
    } else if s.heard != 0 {
        let set_label = label(&v.sets, s.set);
        picker::button(c, &format!("{id}-set"), set, &set_label, open(SoundMenu::Set), SoundsAction::Menu(i, SoundMenu::Set).into(), m);
    }
    (set, sound)
}

/// The name, its dot when changed, and when it plays under it, centred on `cy`.
fn text(c: &mut Ctx, id: &str, s: &SoundRow, (x, cy, room): (f32, f32, f32), m: &mut dyn Measure) {
    let (ts, ss) = (c.ts(row::TITLE.0, 500, c.text_color()), c.ts(row::SUB.0, 400, c.text2()));
    let ty = cy - (row::TITLE.1 + row::SUB.1) / 2.0;
    let name_room = room - if s.changed { DOT_GAP + DOT } else { 0.0 };
    let name = m.ellipsize(&s.name, name_room, &ts);
    let nw = m.text_width(&name, &ts);
    c.text((x, ty + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), name, ts);
    if s.changed {
        let a = c.accent()[1];
        let dot = RectF::new(x + nw + DOT_GAP, ty + (row::TITLE.1 - DOT) / 2.0, DOT, DOT);
        c.plate(format!("{id}-changed"), dot, PlateStyle::fill(DOT / 2.0, a, a));
    }
    c.text((x, ty + row::TITLE.1 + (row::SUB.1 - row::SUB.0 * 1.3) / 2.0), m.ellipsize(&s.about, room, &ss), ss);
}

/// The open menu of an event, over the page.
fn menu(v: &SoundsModel, c: &mut Ctx, buttons: &[Option<(RectF, RectF)>], m: &mut dyn Measure) {
    let Some((i, which)) = v.menu else { return };
    let (Some(s), Some(Some((set, sound)))) = (v.sounds.get(i), buttons.get(i)) else { return };
    let close = SoundsAction::CloseMenu.into();
    // A long list of sounds (many starred files) goes on in columns.
    match which {
        SoundMenu::Sound => {
            let pick = move |at| SoundsAction::Assign(i, at).into();
            picker::list(c, &format!("set-sound-menu-{i}"), *sound, (&v.choices, s.heard), &pick, close, m);
        }
        SoundMenu::Set => {
            let pick = move |at| SoundsAction::AssignSet(i, at).into();
            picker::list(c, &format!("set-sound-sets-{i}"), *set, (&v.sets, s.set), &pick, close, m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::{app, app_hovered, has, sample};
    use super::*;
    use nova_settings::SettingsAction;

    /// Звук with 13 events in two groups, the odd ones with long captions, and 14 choices.
    fn events(menu: Option<(usize, SoundMenu)>) -> SettingsView<'static> {
        let about = |i: usize| if i % 2 == 1 { "Значок Дока или кнопка панели под указателем мыши" } else { "Коротко" };
        let group = |i: usize| if i < 7 { EventGroup::Pointer } else { EventGroup::Panels };
        let row = |i: usize| SoundRow { name: format!("Событие {i}"), about: about(i).into(), heard: i + 1, set: i % 3, group: group(i), ..Default::default() };
        let choices = std::iter::once("Без звука".to_string()).chain((0..13).map(|i| format!("Звук {i}"))).collect();
        let sets = ["Общий набор", "Мягкий", "Лёгкий", "Стекло"].map(String::from).to_vec();
        SoundsModel { sounds: (0..13).map(row).collect(), choices, sets, menu, ..Default::default() }.into()
    }

    /// Звук with 13 events and 44 choices, most of them starred files with
    /// long names, as a library makes them.
    fn many(menu: Option<(usize, SoundMenu)>) -> SettingsView<'static> {
        let row = |i: usize| SoundRow { name: format!("Событие {i}"), about: "Коротко".into(), heard: 1 + i * 3, file: i.is_multiple_of(2), ..Default::default() };
        let file = |i: usize| format!("★ submority-traimory-mega-horn-angry-siren-{i:02}-240243");
        let choices = std::iter::once("Без звука".to_string()).chain((0..29).map(file)).chain((0..14).map(|i| format!("Звук {i}"))).collect();
        let sets = ["Общий набор", "Мягкий", "Стекло"].map(String::from).to_vec();
        SoundsModel { sounds: (0..13).map(row).collect(), choices, sets, menu, ..Default::default() }.into()
    }

    #[test]
    fn each_event_is_one_row_in_its_group_with_its_switches_beside() {
        let s = app(&sample().into(), (1331.0, 2600.0), 0.0);
        for title in ["Указатель и кнопки", "Окна и столы", "Панели и Помощник", "Терминал", "События и их звуки", "2 изменены"] {
            assert!(texts(&s).contains(&title), "{title}");
        }
        // One line: ▶, the name, the sound's button and the set's, all across.
        let (play, pick, set) = (plate(&s, "set-sound-0-play").unwrap(), plate(&s, "set-sound-0-pick").unwrap(), plate(&s, "set-sound-0-set").unwrap());
        assert!((play.y + play.h / 2.0 - (pick.y + pick.h / 2.0)).abs() < 1.0 && pick.y == set.y && pick.x < set.x);
        // The switches stand just before their events.
        let at = |a: Action| s.hits.iter().find(|h| h.action == a).unwrap().rect.y;
        let (hover, typing, out) = (at(Action::Toggle(SettingKey::SoundsHover)), at(Action::Toggle(SettingKey::SoundsTyping)), at(Action::Toggle(SettingKey::SoundsTypingOut)));
        let event = |i| at(Action::from(SoundsAction::Play(i)));
        assert!(hover < event(0) && event(0) < event(1));
        assert!(typing < event(12) && event(12) < out && out < event(13), "{typing} {} {out} {}", event(12), event(13));
        // In the page's order, not the actions': «Прокрутка» (14) before «Нельзя» (11).
        assert!(plate(&s, "set-sound-14-pick").unwrap().y < event(11));
        assert!(has(&s, SoundsAction::ResetAll));
    }

    #[test]
    fn a_changed_event_has_its_dot_and_a_file_says_it_is_from_the_library() {
        let s = app(&sample().into(), (1331.0, 2600.0), 0.0);
        assert!(plate(&s, "set-sound-0-changed").is_some() && plate(&s, "set-sound-1-changed").is_none());
        assert!(texts(&s).contains(&FROM_LIBRARY));
        assert!(!has(&s, SoundsAction::Menu(6, SoundMenu::Set)), "a file is from no set");
        assert!(!has(&s, SoundsAction::Menu(14, SoundMenu::Set)) && !has(&s, SoundsAction::Play(14)), "«Без звука»: nothing to hear or set");
        assert!(texts(&s).contains(&"Без звука"));
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Settings(SettingsAction::Sounds(SoundsAction::Assign(..))))), "no menu while none is open");
    }

    #[test]
    fn the_way_back_to_the_defaults_is_there_only_when_there_is_somewhere_to_go_back_from() {
        let mut v = sample();
        for s in &mut v.sounds {
            s.changed = false;
        }
        v.reassigned = false;
        let s = app(&v.into(), (1331.0, 922.0), 0.0);
        assert!(!has(&s, SoundsAction::ResetAll));
        assert!(!texts(&s).iter().any(|t| t.contains("изменен")));
    }

    #[test]
    fn on_a_scrolled_page_the_menu_lights_the_row_under_the_pointer_and_opens_as_wide_as_its_button() {
        let (size, row) = ((760.0, 700.0), 6);
        let v = events(Some((row, SoundMenu::Sound)));
        // Scrolled so that its button is near the view's top: the list has room under it.
        let s = app(&v, size, 0.0);
        let off = plate(&s, &format!("set-sound-{row}-pick")).unwrap().y - s.scroll(ScrollPart::Page).unwrap().view.y - 40.0;
        let s = app(&v, size, off);
        let (list, button) = (plate(&s, &format!("set-sound-menu-{row}")).unwrap(), plate(&s, &format!("set-sound-{row}-pick")).unwrap());
        assert_eq!((list.x, list.w), (button.x, button.w), "edge on edge with its button");
        let hit = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::Assign(row, 2))).unwrap().clone();
        let lit = app_hovered(&v, size, off, Some(&hit));
        let shade = plate(&lit, &format!("set-sound-menu-{row}-hover")).expect("the row under the pointer lights up");
        assert!(shade.y >= hit.rect.y - 1.0 && shade.y + shade.h <= hit.rect.y + hit.rect.h + 1.0, "{shade:?} on {:?}", hit.rect);
        let was = app(&events(None), size, off);
        for action in [SoundsAction::Play(7), SoundsAction::Menu(7, SoundMenu::Set), SoundsAction::Menu(8, SoundMenu::Sound)] {
            let hit = was.hits.iter().find(|h| h.action == Action::from(action)).unwrap().clone();
            assert_ne!(app_hovered(&events(None), size, off, Some(&hit)).prims, was.prims, "{action:?} lights up");
        }
    }

    #[test]
    fn a_menu_s_choices_are_named_by_their_own_labels_not_the_page_under_them() {
        // #651: a choice's place also holds the page's words under the menu.
        let row = 6;
        let s = app(&events(Some((row, SoundMenu::Sound))), (760.0, 700.0), 600.0);
        for (at, label) in [(0, "Без звука"), (1, "Звук 0"), (13, "Звук 12")] {
            let hit = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::Assign(row, at))).unwrap();
            let (_, name) = crate::chrome::access::describe(&s, hit.rect, &hit.action).unwrap();
            assert_eq!(name, label, "choice {at}");
        }
    }

    #[test]
    fn every_event_lays_its_buttons_the_same_way_in_a_narrow_window_and_a_wide_one() {
        for size in [(760.0, 700.0), (1400.0, 900.0)] {
            let s = app(&events(None), size, 0.0);
            for part in ["set", "pick"] {
                let xs: Vec<f32> = (0..13).filter_map(|i| plate(&s, &format!("set-sound-{i}-{part}")).map(|r| r.x)).collect();
                assert!(!xs.is_empty(), "{size:?} {part}");
                assert!(xs.iter().all(|&x| x == xs[0]), "{size:?} {part}: {xs:?}");
            }
        }
    }

    #[test]
    fn a_menu_on_a_scrolled_page_is_seen_whole_and_does_not_lengthen_it() {
        for (size, row) in [((1331.0, 922.0), 1), ((760.0, 700.0), 5), ((760.0, 700.0), 12)] {
            let closed = app(&events(None), size, 600.0);
            let s = app(&events(Some((row, SoundMenu::Sound))), size, 600.0);
            let (page, was) = (*s.scroll(ScrollPart::Page).unwrap(), *closed.scroll(ScrollPart::Page).unwrap());
            assert_eq!(page.max, was.max, "{size:?}: the menu is over the page, not in it");
            let list = plate(&s, &format!("set-sound-menu-{row}")).unwrap();
            assert!(list.y >= page.view.y && list.y + list.h <= page.view.y + page.view.h, "{size:?} row {row}: {list:?} in {:?}", page.view);
            for at in 0..14 {
                let hit = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::Assign(row, at)));
                let hit = hit.unwrap_or_else(|| panic!("{size:?} row {row}: choice {at} can be pressed"));
                assert!(hit.rect.y >= list.y && hit.rect.y + hit.rect.h <= list.y + list.h);
            }
            assert!(s.hits.iter().any(|h| h.action == Action::from(SoundsAction::CloseMenu) && h.rect.y == 0.0), "a click anywhere else closes it");
        }
    }

    #[test]
    fn a_menu_of_many_long_files_stays_in_the_window_and_every_choice_can_be_pressed() {
        for (size, offset) in [((1331.0, 922.0), 400.0), ((1331.0, 922.0), 800.0), ((760.0, 520.0), 600.0), ((760.0, 520.0), 1200.0)] {
            for row in [0, 9, 12] {
                let s = app(&many(Some((row, SoundMenu::Sound))), size, offset);
                let page = *s.scroll(ScrollPart::Page).unwrap();
                let list = plate(&s, &format!("set-sound-menu-{row}")).unwrap();
                let at = format!("{size:?} +{offset} row {row}: {list:?} in {:?}", page.view);
                assert!(list.x >= page.view.x && list.x + list.w <= page.view.x + page.view.w, "{at}");
                assert!(list.y >= page.view.y && list.y + list.h <= page.view.y + page.view.h, "{at}");
                for k in 0..44 {
                    let hit = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::Assign(row, k))).map(|h| h.rect);
                    let hit = hit.unwrap_or_else(|| panic!("{at}: choice {k}"));
                    let top = s.top_hit(hit.x + hit.w / 2.0, hit.y + hit.h / 2.0).map(|h| h.action.clone());
                    assert_eq!(top, Some(Action::from(SoundsAction::Assign(row, k))), "{at}: choice {k} is on top");
                }
            }
            let s = app(&many(None), size, offset);
            let page = *s.scroll(ScrollPart::Page).unwrap();
            for part in ["pick", "set"] {
                if let Some(b) = plate(&s, &format!("set-sound-1-{part}")) {
                    assert!(b.x + b.w <= page.view.x + page.view.w, "{size:?}: the {part} button in the window: {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_set_menu_offers_the_shared_set_and_each_one() {
        let s = app(&events(Some((4, SoundMenu::Set))), (1331.0, 922.0), 400.0);
        let list = plate(&s, "set-sound-sets-4").unwrap();
        for at in 0..3 {
            let hit = s.hits.iter().find(|h| h.action == Action::from(SoundsAction::AssignSet(4, at))).unwrap_or_else(|| panic!("set {at}"));
            assert!(hit.rect.y >= list.y && hit.rect.y + hit.rect.h <= list.y + list.h);
        }
        assert!(texts(&s).contains(&"Стекло"));
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Settings(SettingsAction::Sounds(SoundsAction::Assign(..))))), "one menu at a time");
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник in a narrow or low window: a page's head buttons never lie
//! on its title or the sidebar, a form's buttons stay inside its card, a
//! server's buttons leave its name room (#2121); «Задачи» scrolls (#2152);
//! the chat's name takes the free title row (#2154); the mode chip is words
//! or its glyph (#2155); a task's name keeps its words on «Задачи» (#2166)
//! and in its chat's header beside the chips (#2173). Widths step, not one
//! (the lesson of #814).

use super::tests::{app, marks, theme, Mono};
use super::{brain_body, BrainAction, Body, FieldSpots, TranscriptRows};
use crate::draft::DraftView;
use crate::select::Selection;
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_brain::{Autonomy, BrainApp, Provider, SessionInfo, State};
use nova_theme::Mode;

const WIDTHS: [f32; 9] = [700.0, 760.0, 820.0, 897.0, 960.0, 1040.0, 1120.0, 1200.0, 1300.0];

/// The page `w` wide and `h` high.
fn body(a: &mut BrainApp, w: f32, h: f32) -> Body {
    let t = theme();
    let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
    brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (w, h), &t, Mode::Light, true, &mut Mono)
}

/// Where `text` is drawn, as wide as its words.
fn text_rect(b: &Body, text: &str) -> RectF {
    b.prims
        .iter()
        .find_map(|p| match p {
            Prim::Text { pos, text: t, style } if t == text => Some(RectF::new(pos.0, pos.1, Mono.text_width(t, style), style.size)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("«{text}» is drawn: {:?}", top_texts(b)))
}

/// The words drawn in the title row: what a missing name was drawn as.
fn top_texts(b: &Body) -> Vec<&str> {
    b.prims.iter().filter_map(|p| match p { Prim::Text { text, pos, .. } if pos.1 < 40.0 => Some(text.as_str()), _ => None }).collect()
}

fn meet(a: RectF, b: RectF) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// The topmost place that does `action` (the sidebar's foot has its own «Настройки»).
fn hit(b: &Body, action: &BrainAction) -> RectF {
    let found = b.hits.iter().filter(|h| h.action == *action).min_by(|x, y| x.rect.y.total_cmp(&y.rect.y));
    found.unwrap_or_else(|| panic!("{action:?} is on the page")).rect
}

/// The head's `buttons` are off its title, inside the window and right of the sidebar.
fn head_clear(b: &Body, w: f32, title: &str, buttons: &[BrainAction]) {
    let t = text_rect(b, title);
    let side = hit(b, &BrainAction::NewChat);
    for action in buttons {
        let r = hit(b, action);
        assert!(!meet(r, t), "{w}: {action:?} {r:?} on the title {t:?}");
        assert!(r.x >= side.x + side.w && r.x + r.w <= w, "{w}: {action:?} {r:?} off the sidebar, inside the window");
    }
}

#[test]
fn the_servers_head_and_form_fit_a_narrow_window() {
    let mut a = app();
    a.profiles.open = true;
    a.profiles.loaded = true;
    a.profiles.list = vec![nova_agent::profiles::Profile {
        aliases: Vec::new(),
        window: None,
        name: "qwen3.8-next Windows".into(),
        kind: nova_agent::ApiKind::OpenAi,
        base_url: "http://demo-ai:8080".into(),
        model: None,
        runner: Default::default(),
    }];
    for w in WIDTHS {
        let b = body(&mut a, w, 900.0);
        head_clear(&b, w, "Серверы моделей", &[BrainAction::AssistantSettings, BrainAction::CloseProfiles]);
        // The server's name keeps room beside its health and buttons.
        let name = b.prims.iter().find_map(|p| match p {
            Prim::Text { text, .. } if text.starts_with("qwen") || text.starts_with("qw") => Some(text.clone()),
            _ => None,
        });
        let name = name.expect("the server's name");
        assert!(name.trim_end_matches('…').chars().count() >= 8, "{w}: the name cut to «{name}»");
        let n = text_rect(&b, &name);
        for action in [BrainAction::LookProfile("qwen3.8-next Windows".into()), BrainAction::EditProfile("qwen3.8-next Windows".into())] {
            assert!(!meet(hit(&b, &action), n), "{w}: {action:?} on the name");
        }
    }
    a.profiles.add();
    for w in WIDTHS {
        let b = body(&mut a, w, 1400.0);
        let card_right = b.hits.iter().filter(|h| matches!(h.action, BrainAction::ProfileKind(_))).map(|h| h.rect.x + h.rect.w).fold(0.0, f32::max);
        let side = hit(&b, &BrainAction::NewChat);
        let main_right = w;
        for action in [BrainAction::SaveProfile, BrainAction::CheckProfile, BrainAction::CancelProfile] {
            let r = hit(&b, &action);
            assert!(r.x >= side.x + side.w && r.x + r.w <= main_right - 16.0, "{w}: {action:?} {r:?} inside the card");
        }
        assert!(card_right <= main_right - 16.0, "{w}: the API's chips inside the card: {card_right}");
    }
}

#[test]
fn the_tasks_head_fits_a_narrow_window() {
    let mut a = app();
    a.sessions = vec![session(1, "Диспетчер", nova_brain::Role::Dispatcher, State::Idle)];
    a.tasks.open = true;
    use super::tasks_page::TasksAction;
    use super::reclaim_page::ReclaimAct;
    for w in WIDTHS {
        let b = body(&mut a, w, 400.0);
        let buttons = [BrainAction::Reclaim(ReclaimAct::Show), BrainAction::Tasks(TasksAction::Rest(1, true)), BrainAction::Tasks(TasksAction::Close)];
        head_clear(&b, w, "Задачи", &buttons);
        // The filters wrap rather than run past the edge, «Архив» the last of them.
        let b = body(&mut a, w, 900.0);
        let archive = hit(&b, &BrainAction::Tasks(TasksAction::Filter(nova_brain::tasks::board::Filter::Only(nova_brain::tasks::board::Group::Archived))));
        assert!(archive.x + archive.w <= w, "{w}: «Архив» {archive:?} inside the window");
    }
}

/// A session `id` named `title`.
fn session(id: u64, title: &str, role: nova_brain::Role, state: State) -> SessionInfo {
    SessionInfo {
        goal: None,
        talk: false,
        remote: None,
        account: None,
        id,
        provider: Provider::CLAUDE,
        cwd: "/".into(),
        model: None,
        autonomy: Autonomy::Ask,
        effort: None,
        profile: None,
        title: title.into(),
        state,
        agent_session: None,
        created: 0,
        updated: 0,
        plan: None,
        role,
        parent: None,
        voice_of: None,
        project: None,
        rest: false,
        repeat: None,
        queued: Vec::new(),
        queue_held: false,
        judging: 0,
        snoozed: None, person_at: None,
        resume_at: None,
        legs: Vec::new(),
        handing: None,
        compaction: None,
        past_only: false, user_desk: None,
        asks: None,
        autopilot: false,
    }
}

/// «Задачи» in a low window scrolls (#2152): the wheel brings the last task
/// into sight, and the page stops at its end.
#[test]
fn the_tasks_page_scrolls_to_its_last_task() {
    use super::tasks_page::TasksAction;
    let mut a = app();
    a.sessions = vec![session(1, "Диспетчер", nova_brain::Role::Dispatcher, State::Idle)];
    for id in 2..14 {
        let mut s = session(id, &format!("задача {id}"), nova_brain::Role::default(), State::Working);
        s.parent = Some(1);
        a.sessions.push(s);
    }
    a.open_tasks_page();
    for (w, h) in [(897.0, 400.0), (1200.0, 400.0), (897.0, 616.0)] {
        a.tasks.scroll = 0.0;
        let b = body(&mut a, w, h);
        assert!(!b.hits.iter().any(|x| x.action == BrainAction::Tasks(TasksAction::Open(13))), "{w}×{h}: the last task is below at first");
        a.tasks.scroll = 10_000.0;
        let b = body(&mut a, w, h);
        let last = hit(&b, &BrainAction::Tasks(TasksAction::Open(13)));
        assert!(last.y + last.h <= h + 0.5, "{w}×{h}: the last task {last:?} scrolled into sight");
        assert!(a.tasks.scroll > 0.0 && a.tasks.scroll < 10_000.0, "{w}×{h}: the scroll stops at the page's end: {}", a.tasks.scroll);
        // Nothing of the page is drawn or pressed over the title row.
        let head = b.hits.iter().filter(|x| matches!(x.action, BrainAction::Tasks(_))).map(|x| x.rect.y).fold(f32::MAX, f32::min);
        assert!(head >= super::g::HEADER - 0.5, "{w}×{h}: a press of the page at {head} over the title row");
    }
    // Another group, or the page shown again, starts at its top.
    a.tasks.scroll = 300.0;
    a.close_tasks_page();
    a.open_tasks_page();
    assert_eq!(a.tasks.scroll, 0.0);
}

/// The body `w` × `h` with the compositor's □ and × at the title row's right.
fn framed(a: &mut BrainApp, w: f32, h: f32) -> Body {
    let t = theme();
    let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
    let mut mk = marks(&mut sel, &mut draft, &mut spots, &mut rows);
    mk.strip = Some(nova_app::Strip { height: super::g::HEADER, controls: 96.0 });
    brain_body(a, mk, (w, h), &t, Mode::Light, true, &mut Mono)
}

/// The chat's name in the title row is whole while the row has room for it,
/// over the sidebar's part of the row too (#2154); off the sessions' and the
/// panes' buttons, and in a wide window where it always was.
#[test]
fn the_chats_name_takes_the_free_title_row() {
    let mut a = app();
    let name = "Новый чат";
    for side in [272.0, 330.0, 387.0, 440.0] {
        a.layout.set_sidebar_width(side);
        for w in WIDTHS {
            let b = framed(&mut a, w, 400.0);
            let n = text_rect(&b, name);
            let toggle = hit(&b, &BrainAction::ToggleSidebar);
            assert!(n.x >= toggle.x + toggle.w, "{side}/{w}: the name {n:?} on the sessions' button");
            for p in b.hits.iter().filter(|h| matches!(h.action, BrainAction::TogglePane(_))) {
                assert!(n.x + n.w <= p.rect.x, "{side}/{w}: the name {n:?} on {:?}", p.action);
            }
        }
        // Room enough past the sidebar: the header starts there, as it did.
        let left = a.layout.sidebar_width(1300.0);
        let n = text_rect(&framed(&mut a, 1300.0, 400.0), name);
        assert!(n.x > left, "{side}: the name {n:?} past the sidebar's {left}");
    }
}

/// The mode under the composer keeps its words or is its glyph, with its
/// words in a tooltip — never a stump like «Авт…» (#2155). Widths step.
#[test]
fn the_mode_chip_is_words_or_its_glyph() {
    let mut a = app();
    for (autonomy, words) in [(Autonomy::Auto, "Автономно"), (Autonomy::Ask, "Спрашивать")] {
        a.new_chat.autonomy = autonomy;
        for side in [None, Some(272.0), Some(387.0)] {
            a.layout.sidebar = side.is_some();
            if let Some(side) = side {
                a.layout.set_sidebar_width(side);
            }
            let mut w = 360.0;
            while w <= 1300.0 {
                let b = framed(&mut a, w, 400.0);
                let stumps: Vec<&String> = b.prims.iter().filter_map(|p| match p {
                    Prim::Text { text, .. } if text.ends_with('…') && words.starts_with(text.trim_end_matches('…')) => Some(text),
                    _ => None,
                }).collect();
                assert!(stumps.is_empty(), "{side:?}/{w}: the mode cut to {stumps:?}");
                let whole = b.prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == words));
                let mode = hit(&b, &BrainAction::ChipMenu(nova_brain::models::Chip::Mode));
                assert!(whole || mode.w > 0.0, "{side:?}/{w}: the mode is shown");
                w += 5.0;
            }
        }
    }
}

/// A task's name on «Задачи» keeps a few words beside its buttons and time,
/// never a stump like «Исп…» (#2166), and nothing lies on it: in a working,
/// a done and an archived row, by widths with the sidebar wide and narrow.
#[test]
fn the_tasks_names_keep_their_words_in_a_narrow_window() {
    use super::tasks_page::TasksAction;
    let mut a = app();
    a.sessions = vec![session(1, "Диспетчер", nova_brain::Role::Dispatcher, State::Idle)];
    let names = [(2, "Исправить имена задач в узком окне"), (3, "Душа Диспетчера в голосе секретаря")];
    for (id, name) in names {
        let mut s = session(id, name, nova_brain::Role::default(), if id == 2 { State::Working } else { State::Idle });
        s.parent = Some(1);
        a.sessions.push(s);
    }
    a.open_tasks_page();
    for side in [None, Some(272.0), Some(387.0)] {
        a.layout.sidebar = side.is_some();
        if let Some(side) = side {
            a.layout.set_sidebar_width(side);
        }
        let mut w = 640.0;
        while w <= 1300.0 {
            a.tasks.scroll = 0.0;
            let b = body(&mut a, w, 1400.0);
            for (id, name) in names {
                // The row's own name, not the sidebar's.
                let row = hit(&b, &BrainAction::Tasks(TasksAction::Open(id)));
                let n = b.prims.iter().find_map(|p| match p {
                    Prim::Text { text, pos, style } if pos.1 >= row.y && pos.1 < row.y + row.h && pos.0 >= row.x && pos.0 < row.x + row.w
                        && text.chars().count() > 1 && name.starts_with(text.trim_end_matches('…')) =>
                    {
                        Some((text.clone(), RectF::new(pos.0, pos.1, Mono.text_width(text, style), style.size)))
                    }
                    _ => None,
                });
                let (shown, n) = n.unwrap_or_else(|| panic!("{side:?}/{w}: the name of {id} is drawn in its row"));
                assert!(shown.trim_end_matches('…').chars().count() >= 16, "{side:?}/{w}: the name cut to «{shown}»");
                let mine = |r: RectF| r.y >= row.y && r.y < row.y + row.h;
                for other in b.hits.iter().filter(|x| mine(x.rect) && !matches!(x.action, BrainAction::Tasks(TasksAction::Open(_)))) {
                    assert!(!meet(other.rect, n), "{side:?}/{w}: {:?} on the name «{shown}»", other.action);
                }
                // The time and the rest of the row's words beside it, not on it.
                for p in &b.prims {
                    if let Prim::Text { text, pos, style } = p {
                        let r = RectF::new(pos.0, pos.1, Mono.text_width(text, style), style.size);
                        if *text != shown && mine(r) {
                            assert!(!meet(r, n), "{side:?}/{w}: «{text}» on the name «{shown}»");
                        }
                    }
                }
                assert!(n.x + n.w <= row.x + row.w, "{side:?}/{w}: the name inside its row");
            }
            w += 10.0;
        }
    }
}

/// A dispatcher's task in a window 520–1300 px wide, with the sidebar and
/// without: its chips («Повторять», ✎, «Итог», «Остановить») go to their
/// glyphs and away before the chat's name is cut to «Ис…» or goes with
/// its menu (#2173).
#[test]
fn the_tasks_chat_keeps_its_name_and_menu_beside_the_chips() {
    use super::chat_menu::ChatAct;
    let name = "Исправление находок по грузам и PDF";
    for working in [false, true] {
        let mut a = app();
        a.sessions = vec![session(1, "Диспетчер", nova_brain::Role::Dispatcher, State::Idle)];
        let mut s = session(2, name, nova_brain::Role::default(), if working { State::Working } else { State::Idle });
        s.parent = Some(1);
        a.sessions.push(s);
        a.current = Some(2);
        for side in [false, true] {
            a.layout.sidebar = side;
            let mut w = 520.0;
            while w <= 1300.0 {
                let b = framed(&mut a, w, 400.0);
                let shown = b.prims.iter().find_map(|p| match p {
                    Prim::Text { text, pos, .. } if pos.1 < super::g::HEADER && text.chars().count() > 1 && name.starts_with(text.trim_end_matches('…')) => {
                        Some(text.clone())
                    }
                    _ => None,
                });
                let shown = shown.unwrap_or_else(|| panic!("{working}/{side}/{w}: the chat's name is in the title row: {:?}", top_texts(&b)));
                assert!(shown.trim_end_matches('…').chars().count() >= 10, "{working}/{side}/{w}: the name cut to «{shown}»");
                let menu = hit(&b, &BrainAction::Chat(ChatAct::Menu(2)));
                let n = text_rect(&b, &shown);
                for h in b.hits.iter().filter(|h| h.rect.y < super::g::HEADER && h.action != BrainAction::Chat(ChatAct::Menu(2))) {
                    assert!(!meet(h.rect, n), "{working}/{side}/{w}: {:?} {:?} on the name {n:?}", h.action, h.rect);
                }
                assert!(menu.x < n.x + n.w, "{working}/{side}/{w}: the menu opens from the name");
                w += 10.0;
            }
        }
    }
}

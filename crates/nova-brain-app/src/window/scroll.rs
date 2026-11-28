// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wheel over the window: the part under the pointer scrolls — a
//! project's page, «Задачи», «Настроить»'s list, the terminal, the sidebar, a pane, a long draft, else
//! the transcript, which then leaves the bottom.

use super::BrainWindow;
use crate::ui::{self, BrainAction};
use nova_app::{ScrollSource, Scroller};
use nova_brain::layout::PaneId;

impl BrainWindow {
    pub(super) fn scroll(&mut self, pos: (f32, f32), dy: f32, source: ScrollSource, time: u32, stop: bool) {
        let over = self.hit(pos);
        if self.app.projects.open && matches!(over, Some(BrainAction::Project(_))) {
            // The page moves with the wheel as it is turned: it is short.
            self.app.projects.scroll += dy;
            return;
        }
        // «Серверы моделей»: the page under the pointer anywhere on it (#1696).
        if self.app.profiles.open && !self.over_sidebar(pos) {
            self.app.profiles.scroll += dy;
            return;
        }
        // «Задачи»: the page under the pointer anywhere on it (#2152).
        if self.app.tasks.open && !self.over_sidebar(pos) {
            self.app.tasks.scroll += dy;
            return;
        }
        // «Доска проекта»: the page under the pointer anywhere on it.
        if self.app.board().open && matches!(over, Some(BrainAction::Board(_))) {
            self.app.board_mut().scroll += dy;
            return;
        }
        // «Настроить»: its list, under the pointer anywhere on the page.
        if self.app.kit_open() && matches!(over, Some(BrainAction::Kit(_) | BrainAction::Transcript)) {
            self.app.projects.kit.scroll = (self.app.projects.kit.scroll + dy).max(0.0);
            return;
        }
        if over == Some(BrainAction::Pane(ui::TERMINAL, ui::TERMINAL_SCREEN.into())) && self.terminal_wheel(pos, dy, source) {
            return;
        }
        if self.over_sidebar(pos) {
            self.side_scroll.scroll(dy, source, time, stop);
        } else if let Some(BrainAction::Pane(id, _)) = over {
            self.pane_scroller(id).scroll(dy, source, time, stop);
        } else if over == Some(BrainAction::Composer) && self.draft.overflows() {
            self.draft.scroll(dy);
        } else {
            self.talk_scroll.scroll(dy, source, time, stop);
            // Scrolling leaves the bottom; the drawing code sticks again
            // when the view reaches it.
            if dy != 0.0 {
                self.app.scroll.stick = false;
            }
        }
    }

    /// The scroller of the pane `id`, made under a key of its own the
    /// first time it is wanted.
    pub(super) fn pane_scroller(&mut self, id: PaneId) -> &mut Scroller {
        let i = self.pane_scroll.iter().position(|(p, _)| *p == id).unwrap_or_else(|| {
            self.pane_scroll.push((id, Scroller::default().keyed(format!("pane-{}", id.0))));
            self.pane_scroll.len() - 1
        });
        &mut self.pane_scroll[i].1
    }

    /// The pointer is over the sidebar — over a chat's row as well, whose
    /// hit lies above the sidebar's own — and no open menu covers it.
    fn over_sidebar(&self, pos: (f32, f32)) -> bool {
        super::all_under(&self.hits, pos)
            .find(|h| matches!(h.action, BrainAction::Sidebar | BrainAction::CloseMenu))
            .is_some_and(|h| h.action == BrainAction::Sidebar)
    }
}

/// T47: while the window's viewer scrolls it (Remote Navision's Mac), each
/// scroller has a key of its own, and the transcript lays out its rows
/// over `nova_app::reach(view)`, clipped to the view: the viewer moves its
/// prims by up to a window's height before the next frame and shows what
/// that frame will.
#[cfg(test)]
mod scroll_reach {
    use crate::ui::{BrainAction, BrainHit};
    use crate::window::tests::window_in;
    use crate::window::{BrainWindow, Launch};
    use nova_app::prints::{assert_seen_alike, beyond, seen, Frames};
    use nova_app::{Prim, RectF, ScrollSource};
    use nova_brain::layout::PaneId;
    use nova_brain::{Entry, Event as AgentEvent, Item};
    use nova_paint::hint::Hint;
    use std::collections::HashSet;

    const SIZE: (f32, f32) = (1040.0, 680.0);

    /// A `Scroll` hint: key, range, view, laid, max.
    pub(super) type Scroll = (String, (u32, u32), RectF, f32, f32);

    pub(super) fn scrolls(hints: &[Hint]) -> Vec<Scroll> {
        hints
            .iter()
            .filter_map(|h| match h {
                Hint::Scroll { key, range, view, laid, max, .. } => Some((key.clone(), *range, *view, *laid, *max)),
                _ => None,
            })
            .collect()
    }

    /// An answer without code blocks, tables or quotes (their backdrops
    /// are named by where the layout lies in memory).
    const ANSWER: &str = "Вот что в папке:\n\n- **src** — код\n- `Cargo.toml` — сборка\n\n1. Собери\n2. Запусти `cargo run`.\n\nГотово: _ничего_ не сломано.";

    /// A long chat, scrolled back from its end by the wheel, at rest.
    pub(super) fn shown(tag: &str) -> (BrainWindow, Frames) {
        let (mut w, mut f) = window_in(tag, &Launch::default(), SIZE);
        w.app.current = Some(1);
        for i in 0..40u64 {
            let text = format!("Вопрос {i}: а что в src/{i}?");
            w.app.transcript.push(Entry { seq: 1 + 2 * i, at: 0, item: Item::User { relayed: false, aloud: None, delivery: None,
                text, attachments: vec![], source: None, aside: None, reaction: None } });
            let event = AgentEvent::Text { id: format!("t{i}"), delta: ANSWER.into() };
            w.app.transcript.push(Entry { seq: 2 + 2 * i, at: 0, item: Item::Agent { event } });
        }
        f.settled(&mut w);
        f.wheel(&mut w, (700.0, 300.0), 0.0, -80.0);
        f.wheel(&mut w, (700.0, 300.0), 0.0, -80.0);
        f.settled(&mut w);
        (w, f)
    }

    #[test]
    fn each_scroller_has_a_key_of_its_own() {
        let (mut w, mut f) = shown("reach-keys");
        // Two panes scrolled by the wheel: each gets a scroller.
        for (k, id) in ["changes-a", "changes-b"].into_iter().enumerate() {
            let rect = RectF::new(10.0 + 50.0 * k as f32, 10.0, 40.0, 40.0);
            w.hits = vec![BrainHit { rect, action: BrainAction::Pane(PaneId(id), "x".into()), glass: false }];
            w.scroll((rect.x + 5.0, rect.y + 5.0), 5.0, ScrollSource::Wheel, 1000, false);
        }
        assert_eq!(w.pane_scroll.len(), 2, "a scroller for each pane");
        let mut all = vec![w.talk_scroll.key(), w.side_scroll.key()];
        all.extend(w.pane_scroll.iter().map(|(_, s)| s.key()));
        let keys: Vec<Option<String>> = all.into_iter().map(|k| k.map(str::to_owned)).collect();
        assert!(keys.iter().all(Option::is_some), "every scroller is keyed: {keys:?}");
        let distinct: HashSet<_> = keys.iter().flatten().collect();
        assert_eq!(distinct.len(), keys.len(), "no two share a key: {keys:?}");
        let drawn = f.viewed(&mut w, 16, &[]);
        let (talk, side) = (keys[0].clone().unwrap_or_default(), keys[1].clone().unwrap_or_default());
        assert!(drawn.worked.contains(&talk) && drawn.worked.contains(&side), "the transcript and the sidebar are laid out under their keys: {:?}", drawn.worked);
    }

    /// The transcript moved by `d` within the reach is what the window lays
    /// out at its offset plus `d`, to 1/256 px; its clip is the view.
    #[test]
    fn a_shift_within_the_reach_is_the_layout_at_the_offset_moved_on() {
        let (mut w, mut f) = shown("reach-shift");
        let far = SIZE.1;
        let first = f.viewed(&mut w, 16, &[]);
        let talk = scrolls(&first.hints).into_iter().max_by(|a, b| a.4.total_cmp(&b.4));
        assert!(talk.is_some(), "the transcript says the viewer may scroll it (Hint::Scroll), it put: {:?}", first.hints.iter().map(Hint::kind).collect::<Vec<_>>());
        let (key, _, _, _, max) = talk.unwrap_or_default();
        let at = 2.0 * far;
        assert!(max >= at + far, "40 questions and answers scroll farther than two windows and the reach: max {max}");

        let laid = |f: &mut Frames, w: &mut BrainWindow, to: f32| {
            let drawn = f.viewed(w, 0, &[(key.as_str(), to)]);
            let hint = scrolls(&drawn.hints).into_iter().find(|s| s.0 == key);
            assert!(hint.is_some(), "the transcript's hint keyed «{key}» at {to}");
            let hint = hint.unwrap_or_default();
            assert!(drawn.taken.contains(&key) && drawn.moved.is_empty(), "the transcript took the viewer's offset {to}");
            assert!((hint.3 - to).abs() < 1.0, "laid out where the viewer put it, {to}: {}", hint.3);
            (drawn.prims, hint)
        };
        let (prims, (_, range, view, from, _)) = laid(&mut f, &mut w, at);
        assert!(view.h <= SIZE.1, "the view is what is seen, not the reach: {view:?}");
        assert!(prims.contains(&Prim::Clip(Some(view))), "the rows are clipped to the view {view:?}, not to the reach");
        assert!(beyond(&prims, range, view) > 0, "rows past the view are laid out: the reach");
        for dy in [0.37 * far, 0.99 * far, -0.71 * far] {
            let (moved, (_, moved_range, moved_view, to, _)) = laid(&mut f, &mut w, at + dy);
            // What the viewer moves the prims by: from one laid offset to the other.
            let dy = to - from;
            assert_eq!(moved_view, view, "the view stays");
            let shifted = seen(&prims, range, view, -dy);
            let wanted = seen(&moved, moved_range, view, 0.0);
            assert!(!wanted.is_empty(), "rows show at {}", at + dy);
            assert_seen_alike(&shifted, &wanted, &format!("the transcript at {at} moved by {dy}"));
        }
    }
}

/// T47c: the transcript sticks to its bottom while the window's viewer
/// (Remote Navision's Mac) scrolls it, as it does locally. The viewer
/// knows only the bottom of the last hint: an answer streaming in has
/// moved it on by the time its offset comes back. And «вниз» puts the
/// transcript at its bottom itself, over what the viewer still scrolls.
#[cfg(test)]
mod stick_by_viewer {
    use super::scroll_reach::{scrolls, shown, Scroll};
    use crate::ui::BrainAction;
    use crate::window::BrainWindow;
    use nova_app::prints::{Frames, Viewed};
    use nova_brain::{Entry, Event as AgentEvent, Item};

    /// The answer streams on: `n` more lines of it, a question and its
    /// answer each, past the seqs of `shown`'s 40.
    fn stream(w: &mut BrainWindow, from: u64, n: u64) {
        for i in from..from + n {
            let text = format!("Ещё вопрос {i}: а в tests/{i}?");
            w.app.transcript.push(Entry { seq: 100 + 2 * i, at: 0, item: Item::User { relayed: false, aloud: None, delivery: None,
                text, attachments: vec![], source: None, aside: None, reaction: None } });
            let event = AgentEvent::Text { id: format!("s{i}"), delta: format!("Строка ответа {i}.\n\nИ ещё одна строка {i}.") };
            w.app.transcript.push(Entry { seq: 101 + 2 * i, at: 0, item: Item::Agent { event } });
        }
    }

    /// The transcript's hint of `drawn`: the one that scrolls farthest.
    fn talk(drawn: &Viewed) -> Scroll {
        let hint = scrolls(&drawn.hints).into_iter().max_by(|a, b| a.4.total_cmp(&b.4));
        assert!(hint.is_some(), "the transcript puts its Hint::Scroll");
        hint.unwrap_or_default()
    }

    /// A long chat scrolled back from its end, drawn once for the viewer:
    /// the transcript's key and the bottom (`max`) its hint gave.
    fn viewed(tag: &str) -> (BrainWindow, Frames, String, f32, f32) {
        let (mut w, mut f) = shown(tag);
        let (key, _, _, laid, max) = talk(&f.viewed(&mut w, 16, &[]));
        assert!(!w.app.scroll.stick && max - laid > 100.0, "scrolled back from the bottom: laid {laid}, max {max}");
        (w, f, key, laid, max)
    }

    /// (1) The answer streams while the viewer scrolls down to the bottom
    /// of the last hint: the offset it sends is short of the new bottom,
    /// and the transcript sticks to it there all the same.
    #[test]
    fn the_viewer_at_the_hint_s_bottom_sticks_while_the_answer_streams() {
        for (tag, short) in [("stick-at-max", 0.0), ("stick-within-a-px", 0.5)] {
            let (mut w, mut f, key, _, old) = viewed(tag);
            stream(&mut w, 0, 3);
            let drawn = f.viewed(&mut w, 16, &[(key.as_str(), old - short)]);
            let (_, _, _, laid, max) = talk(&drawn);
            assert!(max > old + 1.0, "{tag}: the answer grew the transcript: max {old} → {max}");
            assert!(w.app.scroll.stick, "{tag}: the viewer at {} (the last hint's bottom {old} less {short}) keeps the transcript at the bottom", old - short);
            assert!((laid - max).abs() < 1.0, "{tag}: laid out at the new bottom {max}, not at {laid}");
            // It goes on streaming: each next frame stands on the next bottom.
            let mut bottom = max;
            for n in 1..=2u64 {
                stream(&mut w, 10 * n, 2);
                let drawn = f.viewed(&mut w, 16, &[(key.as_str(), bottom)]);
                let (_, _, _, laid, max) = talk(&drawn);
                assert!(max > bottom + 1.0, "{tag}: grew again: {bottom} → {max}");
                assert!(w.app.scroll.stick && (laid - max).abs() < 1.0, "{tag}: frame {n} at the bottom {max}, laid {laid}");
                bottom = max;
            }
        }
    }

    /// The viewer short of the last hint's bottom by more than a pixel
    /// has scrolled back from it: the transcript stays where it put it.
    #[test]
    fn the_viewer_short_of_the_bottom_leaves_it() {
        let (mut w, mut f, key, _, old) = viewed("stick-short");
        stream(&mut w, 0, 3);
        let drawn = f.viewed(&mut w, 16, &[(key.as_str(), old - 3.0)]);
        let (_, _, _, laid, _) = talk(&drawn);
        assert!(!w.app.scroll.stick, "3 px short of the bottom is not at it");
        assert!((laid - (old - 3.0)).abs() < 1.0, "laid out where the viewer put it, {}: {laid}", old - 3.0);
    }

    /// (2) The viewer still coasts on a flick when «вниз» is pressed: the
    /// transcript goes to its bottom, the program's move wins over the
    /// viewer's offset from before the press (`moved`: the scene drops the
    /// viewer's offsets counted from older frames by it).
    #[test]
    fn to_bottom_wins_over_the_viewer_coasting() {
        let (mut w, mut f, key, laid, _) = viewed("stick-button");
        let coast = laid - 100.0;
        f.viewed(&mut w, 16, &[(key.as_str(), coast)]);
        assert!(!w.app.scroll.stick, "the viewer flicked it up");
        let button = w.hits.iter().find(|h| h.action == BrainAction::ToBottom).map(|h| (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0));
        assert!(button.is_some(), "«вниз» is drawn, scrolled back");
        f.click(&mut w, button.unwrap_or_default());
        assert!(w.app.scroll.stick, "«вниз» pressed: it is to stick");
        // The viewer's copy coasts on: an offset of before the press comes.
        let drawn = f.viewed(&mut w, 16, &[(key.as_str(), coast - 20.0)]);
        let (_, _, _, laid, max) = talk(&drawn);
        assert!(w.app.scroll.stick, "«вниз» sticks to the bottom over the viewer's coasting offset {}", coast - 20.0);
        assert!((laid - max).abs() < 1.0, "laid out at the bottom {max}, not at the viewer's {laid}");
        assert!(drawn.moved.contains(&key), "the program moved «{key}» itself: the viewer's older offsets are dropped, moved {:?}", drawn.moved);
        // Then it stays there as the answer streams.
        stream(&mut w, 0, 2);
        let drawn = f.viewed(&mut w, 16, &[(key.as_str(), max)]);
        let (_, _, _, laid, grown) = talk(&drawn);
        assert!(w.app.scroll.stick && grown > max + 1.0 && (laid - grown).abs() < 1.0, "on at the bottom {grown}: laid {laid}");
    }

    /// Locally the window scrolls itself: at the bottom it stays there as
    /// the answer streams; «вниз» goes there, a glide under way or not.
    #[test]
    fn locally_the_bottom_sticks_and_to_bottom_goes_there() {
        let (mut w, mut f) = shown("stick-local");
        let to_bottom = |w: &BrainWindow| w.hits.iter().find(|h| h.action == BrainAction::ToBottom).map(|h| (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0));
        assert!(!w.app.scroll.stick, "the wheel left the bottom");
        let button = to_bottom(&w);
        assert!(button.is_some(), "«вниз» is drawn, scrolled back");
        f.click(&mut w, button.unwrap_or_default());
        f.settled(&mut w);
        assert!(w.app.scroll.stick, "«вниз» goes to the bottom");
        let at = w.app.scroll.transcript;
        stream(&mut w, 0, 3);
        f.settled(&mut w);
        assert!(w.app.scroll.stick && w.app.scroll.transcript > at + 1.0, "at the bottom it follows the answer: {at} → {}", w.app.scroll.transcript);
        // A flick up, still gliding when «вниз» is pressed.
        f.wheel(&mut w, (700.0, 300.0), 0.0, -80.0);
        f.wheel(&mut w, (700.0, 300.0), 0.0, -80.0);
        f.frame(&mut w, 16);
        f.frame(&mut w, 16);
        assert!(!w.app.scroll.stick && w.talk_scroll.moving(), "gliding up");
        let button = to_bottom(&w);
        assert!(button.is_some(), "«вниз» is drawn while gliding");
        f.click(&mut w, button.unwrap_or_default());
        f.settled(&mut w);
        assert!(w.app.scroll.stick, "«вниз» wins over the glide");
    }
}

/// T47b: the sidebar and the panes scrolled by the viewer.
#[cfg(test)]
mod t47b;

/// #781: fingers over a chosen file's diff in «Изменения».
#[cfg(test)]
mod swipe;

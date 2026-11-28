// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T47b: Brain's scrollers the window's viewer (Remote Navision's Mac)
//! could not scroll yet — the sidebar and the panes (they have keys, and
//! move themselves) — say it may (`Hint::Scroll` under the scroller's own
//! key), take its offset, and lay their rows out over
//! `nova_app::reach(view)`, clipped to the view: the viewer moves the
//! prims by up to a window's height before the next frame and shows what
//! that frame will.
//!
//! A pane says so as soon as it is open and its body scrolls, before any
//! wheel turned over it here: the viewer scrolls only a part whose hint it
//! has, so a pane whose scroller is made by the first local wheel could
//! never be scrolled from the Mac.

use crate::ui::BrainAction;
use crate::window::tests::window_in;
use crate::window::{BrainWindow, Launch};
use nova_agent::wire::{Role, SessionInfo, State};
use nova_app::prints::{assert_seen_alike, beyond, seen, Frames};
use nova_app::{Prim, RectF};
use nova_brain::changes::{Ask, ChangesSource, Changes, Origin, Place, SessionChanges, Unavailable};
use nova_brain::layout::PaneId;
use nova_brain::{ChangeKind, FileDiff};
use nova_paint::hint::Hint;
use std::sync::Arc;

const SIZE: (f32, f32) = (1040.0, 680.0);
/// Wide enough for the panes beside the transcript (`g::WITH_PANES`).
const WIDE: (f32, f32) = (1440.0, 900.0);

/// A `Scroll` hint: key, range, view, laid, max.
type Scroll = (String, (u32, u32), RectF, f32, f32);

fn scrolls(hints: &[Hint]) -> Vec<Scroll> {
    hints
        .iter()
        .filter_map(|h| match h {
            Hint::Scroll { key, range, view, laid, max, .. } => Some((key.clone(), *range, *view, *laid, *max)),
            _ => None,
        })
        .collect()
}

/// A chat in one of a few folders, its title its number.
fn chat(id: u64) -> SessionInfo {
    let cwd = format!("/home/u/projects/p{}", id % 6);
    SessionInfo { goal: None, talk: false,
        remote: None,
        account: None,
        id,
        provider: nova_agent::Provider::CLAUDE,
        cwd,
        model: None,
        autonomy: nova_agent::Autonomy::Ask,
        effort: None,
        profile: None,
        title: format!("Чат {id}"),
        state: State::Idle,
        agent_session: None,
        created: 0,
        updated: id as i64,
        plan: None,
        role: Role::Chat,
        parent: None, voice_of: None,
        project: None,
        rest: false,
        repeat: None,
        resume_at: None,
        queued: Vec::new(),
        queue_held: false, judging: 0,
        snoozed: None, person_at: None,
        legs: Vec::new(),
        handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
    }
}

/// `r` lies inside `outer` (to half a pixel).
fn inside(r: RectF, outer: RectF) -> bool {
    r.x >= outer.x - 0.5 && r.y >= outer.y - 0.5 && r.x + r.w <= outer.x + outer.w + 0.5 && r.y + r.h <= outer.y + outer.h + 0.5
}

/// Drawn with the viewer putting `key` at `to`: the prims, the hits and
/// the hint.
fn laid(f: &mut Frames, w: &mut BrainWindow, key: &str, to: f32, what: &str) -> (Vec<Prim>, Vec<RectF>, Scroll) {
    let drawn = f.viewed(w, 0, &[(key, to)]);
    let hint = scrolls(&drawn.hints).into_iter().find(|s| s.0 == key);
    assert!(hint.is_some(), "{what}: the hint keyed «{key}» at {to}");
    let hint = hint.unwrap_or_default();
    assert!(drawn.taken.contains(key) && drawn.moved.is_empty(), "{what} took the viewer's offset {to}: taken {:?}, moved {:?}", drawn.taken, drawn.moved);
    assert!((hint.3 - to).abs() < 1.0, "{what}: laid out where the viewer put it, {to}: {}", hint.3);
    (drawn.prims, w.hits.iter().map(|h| h.rect).collect(), hint)
}

/// The part keyed `key`, laid out at `at` and moved by each of `dys`, is
/// what the window lays out at `at` plus that, to 1/256 px; rows past the
/// view are laid out (the reach) and none is clicked outside the view.
fn shifts_alike(f: &mut Frames, w: &mut BrainWindow, key: &str, at: f32, dys: &[f32], what: &str) {
    let (prims, _, (_, range, view, from, _)) = laid(f, w, key, at, what);
    assert!(prims.contains(&Prim::Clip(Some(view))), "{what}: clipped to the view {view:?}, not to the reach");
    assert!(beyond(&prims, range, view) > 0, "{what}: rows past the view are laid out (the reach), at {at} in {view:?}");
    for &dy in dys {
        let (moved, _, (_, moved_range, moved_view, to, _)) = laid(f, w, key, at + dy, what);
        // What the viewer moves the prims by: from one laid offset to the other.
        let dy = to - from;
        assert_eq!(moved_view, view, "{what}: the view stays");
        let shifted = seen(&prims, range, view, -dy);
        let wanted = seen(&moved, moved_range, view, 0.0);
        assert!(!wanted.is_empty(), "{what}: something shows at {}", at + dy);
        assert_seen_alike(&shifted, &wanted, &format!("{what} at {at} moved by {dy}"));
    }
}

/// Offsets inside `[0, max]` a window's height `far` apart at most: the
/// middle, and moves from it either way.
fn within(max: f32, far: f32) -> (f32, Vec<f32>) {
    let at = max / 2.0;
    let step = |k: f32| (k * max).min(0.99 * far);
    (at, vec![step(0.37), step(0.45), -step(0.41)])
}

/// The sidebar over 150 chats: the viewer scrolls it, its rows laid out
/// over the reach.
#[test]
fn t47b_the_sidebar_says_the_viewer_may_scroll_it_and_lays_its_rows_over_the_reach() {
    let (mut w, mut f) = window_in("t47b-side", &Launch::default(), SIZE);
    w.app.sessions = (1..=150).map(chat).collect();
    f.settled(&mut w);
    // The setup itself: 150 chats scroll farther than the window.
    w.app.scroll.sidebar = 1e6;
    f.frame(&mut w, 16);
    let most = w.app.scroll.sidebar;
    assert!(most > SIZE.1, "150 chats scroll farther than a window: {most}");
    w.app.scroll.sidebar = 0.0;
    f.settled(&mut w);

    let key = w.side_scroll.key().map(str::to_owned).unwrap_or_default();
    let first = f.viewed(&mut w, 16, &[]);
    let hint = scrolls(&first.hints).into_iter().find(|s| s.0 == key);
    let put: Vec<_> = scrolls(&first.hints).into_iter().map(|s| s.0).collect();
    assert!(hint.is_some(), "the sidebar says the viewer may scroll it (Hint::Scroll keyed «{key}»); the scroll hints put: {put:?}");
    let (_, _, view, _, max) = hint.unwrap_or_default();
    let panel = w.hits.iter().find(|h| h.action == BrainAction::Sidebar).map(|h| h.rect);
    assert!(panel.is_some_and(|p| inside(view, p)), "the hint's view {view:?} is the sidebar's list, in its panel {panel:?}");
    assert!((max - most).abs() < 1.0, "the most it scrolls is the layout's: {max} vs {most}");
    let (at, dys) = within(max, SIZE.1);
    shifts_alike(&mut f, &mut w, &key, at, &dys, "the sidebar");
    let (_, hits, _) = laid(&mut f, &mut w, &key, at, "the sidebar");
    let rows: Vec<_> = w.hits.iter().filter(|h| matches!(h.action, BrainAction::Select(_))).map(|h| h.rect).collect();
    assert!(!rows.is_empty() && hits.len() >= rows.len(), "the chats' rows are clickable");
    for r in rows {
        assert!(inside(r, view), "a chat's row of the reach is clicked only inside the list: {r:?} in {view:?}");
    }
}

/// The changes of a session: 150 files, read at once.
struct Many;

impl ChangesSource for Many {
    fn read(&self, _: &Ask) -> Result<SessionChanges, Unavailable> {
        let files = (0..150).map(|i| FileDiff::unified(&format!("src/m{i:03}.rs"), ChangeKind::Update, "@@ -1 +1 @@\n-a\n+b\n", 1024)).collect();
        Ok(SessionChanges { place: Place::Folder("/home/u/projects/p1".into()), files, hunks_of: None, from: Origin::Journal })
    }
}

/// «Изменения» open over a session that changed 150 files, read.
fn changes_shown(tag: &str) -> (BrainWindow, Frames) {
    let (mut w, mut f) = window_in(tag, &Launch::default(), WIDE);
    w.app.sessions = vec![chat(1)];
    w.app.current = Some(1);
    w.app.changes = Changes::over(Arc::new(Many));
    let id = PaneId("changes");
    w.app.layout.toggle(id);
    w.pane_toggled(id);
    // The read runs on a thread of its own, a job of the window.
    f.quiet(&mut w);
    assert!(w.app.changes.shown().is_some(), "the changes are read");
    (w, f)
}

/// «Изменения» over 150 files: open, its body scrolls, and before any
/// wheel turned over it the viewer may scroll it under its own key; its
/// rows are laid out over the reach.
#[test]
fn t47b_an_open_pane_says_the_viewer_may_scroll_it_and_lays_its_rows_over_the_reach() {
    let (mut w, mut f) = changes_shown("t47b-pane");
    let id = PaneId("changes");
    // The setup itself: the list scrolls farther than the window.
    w.app.changes.scroll = 1e6;
    f.frame(&mut w, 16);
    let most = w.app.changes.scroll;
    assert!(most > WIDE.1, "150 files scroll farther than a window: {most}");
    w.app.changes.scroll = 0.0;
    f.settled(&mut w);

    let pane = w.hits.iter().find(|h| h.action == BrainAction::Pane(id, String::new())).map(|h| h.rect);
    assert!(pane.is_some(), "«Изменения» are drawn");
    let pane = pane.unwrap_or_default();
    let first = f.viewed(&mut w, 16, &[]);
    let all: Vec<_> = scrolls(&first.hints).into_iter().map(|s| (s.0, s.2)).collect();
    let hint = scrolls(&first.hints).into_iter().find(|s| inside(s.2, pane));
    let said = "the open pane says the viewer may scroll it, no wheel turned over it";
    assert!(hint.is_some(), "{said} (Hint::Scroll with its view in the pane {pane:?}); the scroll hints put: {all:?}");
    let (key, _, _, _, max) = hint.unwrap_or_default();
    let mine = w.pane_scroll.iter().find(|(p, _)| *p == id).and_then(|(_, s)| s.key().map(str::to_owned));
    assert_eq!(mine.as_deref(), Some(key.as_str()), "the hint is under the key of the pane's own scroller");
    assert!(!["transcript", "sidebar"].contains(&key.as_str()), "a key of its own: {key}");
    assert!((max - most).abs() < 1.0, "the most it scrolls is the layout's: {max} vs {most}");
    let far = WIDE.1;
    let at = (2.0 * far).min(max / 2.0);
    let dys: Vec<f32> = [0.37, 0.99, -0.71].iter().map(|k| k * far.min(max - at).min(at)).collect();
    shifts_alike(&mut f, &mut w, &key, at, &dys, "«Изменения»");
}

/// Locally (no viewer) the pane still moves itself: a wheel over it
/// scrolls it, and no hint is recorded.
#[test]
fn t47b_guard_locally_the_pane_scrolls_itself() {
    let (mut w, mut f) = changes_shown("t47b-pane-local");
    let id = PaneId("changes");
    let pane = w.hits.iter().find(|h| h.action == BrainAction::Pane(id, String::new())).map(|h| h.rect).unwrap_or_default();
    f.wheel(&mut w, (pane.x + pane.w / 2.0, pane.y + pane.h / 2.0), 0.0, 120.0);
    f.settled(&mut w);
    assert!(w.app.changes.scroll > 0.0, "the wheel scrolled the pane: {}", w.app.changes.scroll);
}

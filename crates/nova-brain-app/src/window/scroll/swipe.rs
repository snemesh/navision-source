// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! #781: «Изменения» over a long branch, a chosen file's card under the
//! list. Two fingers on the touchpad move the pane one to one, frame by
//! frame, and never throw it to the card's end; a file chosen whose hunks
//! git reads alone has its diff brought into view once they came, not
//! clamped to the card's head while they were read.

use crate::ui::BrainAction;
use crate::window::tests::window_in;
use crate::window::{BrainWindow, Launch};
use nova_agent::wire::{Role, SessionInfo, State};
use nova_app::prints::Frames;
use nova_app::{App, Cx, Event, Mods, ScrollSource};
use nova_brain::changes::{Ask, ChangesSource, Changes, Origin, Place, SessionChanges, Unavailable};
use nova_brain::layout::PaneId;
use nova_brain::{ChangeKind, FileDiff};
use std::sync::Arc;

const WIDE: (f32, f32) = (1440.0, 900.0);
const ID: PaneId = PaneId("changes");

/// A branch of 40 files, each changed in a long hunk; as git gives them,
/// only the asked file's hunks (the first file's when none is asked).
struct Branch;

impl ChangesSource for Branch {
    fn read(&self, ask: &Ask) -> Result<SessionChanges, Unavailable> {
        let hunk: String = std::iter::once("@@ -1,200 +1,200 @@\n".to_string()).chain((0..200).map(|i| format!("-old {i}\n+new {i}\n"))).collect();
        let focus = ask.focus.clone().unwrap_or_else(|| "src/f00.rs".into());
        let files = (0..40)
            .map(|i| {
                let path = format!("src/f{i:02}.rs");
                let diff = if path == focus { hunk.as_str() } else { "" };
                FileDiff::unified(&path, ChangeKind::Update, diff, 1 << 20)
            })
            .collect();
        Ok(SessionChanges { place: Place::Folder("/home/u/projects/p".into()), files, hunks_of: Some(focus), from: Origin::Git })
    }
}

fn chat() -> SessionInfo {
    SessionInfo { goal: None, talk: false,
        remote: None,
        id: 1,
        provider: nova_agent::Provider::CLAUDE,
        cwd: "/home/u/projects/p".into(),
        model: None,
        autonomy: nova_agent::Autonomy::Ask,
        effort: None,
        profile: None,
        title: "Чат".into(),
        state: State::Idle,
        agent_session: None,
        created: 0,
        updated: 1,
        plan: None,
        role: Role::Chat,
        parent: None, voice_of: None,
        project: None,
        rest: false,
        repeat: None,
        queued: Vec::new(),
        queue_held: false, judging: 0,
        snoozed: None, person_at: None,
        account: None,
        resume_at: None,
        legs: Vec::new(),
        handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
    }
}

/// Frames until the read in flight (a job of the window) lands.
fn read(w: &mut BrainWindow, f: &mut Frames) {
    f.quiet(w);
    assert!(w.app.changes.shown().is_some() && !w.app.changes.reading(), "the changes are read");
}

fn fingers(w: &mut BrainWindow, pos: (f32, f32), dy: f32, time: u32, stop: bool) {
    w.event(&mut Cx::default(), Event::Scroll { pos, dx: 0.0, dy, mods: Mods::default(), source: ScrollSource::Finger, time, stop });
}

/// «Изменения» open over the branch, the file in the middle of its list
/// chosen by its row and its hunks read; the pane's area.
fn chosen(tag: &str) -> (BrainWindow, Frames, nova_app::RectF) {
    let (mut w, mut f) = window_in(tag, &Launch::default(), WIDE);
    w.app.sessions = vec![chat()];
    w.app.current = Some(1);
    w.app.changes = Changes::over(Arc::new(Branch));
    w.app.layout.toggle(ID);
    w.pane_toggled(ID);
    read(&mut w, &mut f);
    let row = w.hits.iter().find(|h| h.action == BrainAction::Pane(ID, "file:src/f20.rs".into())).map(|h| h.rect);
    let row = row.expect("the file's row is drawn");
    f.click(&mut w, (row.x + row.w / 2.0, row.y + row.h / 2.0));
    read(&mut w, &mut f);
    let pane = w.hits.iter().find(|h| h.action == BrainAction::Pane(ID, String::new())).map(|h| h.rect).unwrap_or_default();
    (w, f, pane)
}

/// The list's 40 rows and the gap under them: where the chosen file's card starts.
const CARD_TOP: f32 = 4.0 + 40.0 * 30.0 + 10.0;

#[test]
fn a_chosen_file_s_diff_comes_into_view_once_its_hunks_are_read() {
    let (w, _, pane) = chosen("swipe-reveal");
    let at = w.app.changes.scroll;
    let top = CARD_TOP - at;
    assert!(top < pane.h / 2.0, "the card starts in the pane's upper half: {top} px down a pane {} px high (offset {at})", pane.h);
}

#[test]
fn fingers_over_a_chosen_file_s_diff_move_the_pane_one_to_one() {
    let (mut w, mut f, pane) = chosen("swipe-changes");
    let start = w.app.changes.scroll;
    let pos = (pane.x + pane.w / 2.0, pane.y + pane.h * 0.7);
    let mut time = 5000;
    let mut was = start;
    let mut seen = vec![start];
    for _ in 0..30 {
        fingers(&mut w, pos, 8.0, time, false);
        f.frame(&mut w, 16);
        time += 16;
        let at = w.app.changes.scroll;
        seen.push(at);
        assert!((at - was - 8.0).abs() < 0.5, "a finger's 8 px move the pane 8 px: {was} → {at}; so far {seen:?}");
        was = at;
    }
    // The fingers rest, then lift: it stays.
    fingers(&mut w, pos, 0.0, time + 200, true);
    f.settled(&mut w);
    assert!((w.app.changes.scroll - was).abs() < 0.5, "lifting at rest keeps it: {was} → {}", w.app.changes.scroll);
}


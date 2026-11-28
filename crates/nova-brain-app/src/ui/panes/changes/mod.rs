// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Изменения»: what the session changed in its files, as Claude Code's
//! diff pane — its head names the branch over its base (or the folder),
//! the files are listed with +N −M, and the chosen one's hunks are under
//! them as red and green monospace lines with their numbers, the unchanged
//! stretches between them folded. The pane scrolls as one. What it shows
//! is the model's ([`nova_brain::changes`]); drawing it asks the model to
//! read again when what it has is old, so nothing is read while it is closed.
//! Over the list, the branch's actions — commit, pull request, preview —
//! are `bar`. A line's comment for the agent is `notes`.

mod author;
mod bar;
mod notes;
mod rows;

use crate::words::forge as w;
use super::super::diff::{self, Kind};
use super::{BrainAction, Pane, Part, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::changes::{Origin, SessionChanges};
use nova_brain::layout::PaneId;
use nova_brain::{BrainApp, ChangeKind, FileDiff};
use nova_paint::{Icon, PlateStyle};

pub(super) struct Changes;

pub(crate) const ID: PaneId = PaneId("changes");

/// A file's row in the list.
const ROW: f32 = 30.0;
/// A line of the diff.
const LINE: f32 = 20.0;
/// The diff card's head: the file and its counts.
const CARD_HEAD: f32 = 34.0;
/// Where the numbers of the lines go.
const GUTTER: f32 = 52.0;
const TOP: f32 = 4.0;
const GAP: f32 = 10.0;
const BOTTOM: f32 = 16.0;

impl Pane for Changes {
    fn id(&self) -> PaneId {
        ID
    }
    fn title(&self) -> &'static str {
        w::changes()
    }
    fn label(&self, app: &BrainApp) -> String {
        app.changes.shown().map_or_else(|| self.title().to_string(), |c| c.place.label())
    }
    fn icon(&self) -> Icon {
        Icon::Edit
    }
    /// The author's form as a person hears it: fields and choices by name.
    fn name(&self, _app: &BrainApp, what: &str) -> String {
        match what {
            "author" => w::set_author().into(),
            "author-save" => w::save_commit().into(),
            "author-cancel" => w::cancel().into(),
            "author-repo" => w::author_repo().into(),
            "author-global" => w::author_all().into(),
            "review" => w::review_it().into(),
            "note-text" => nova_brain::words::forge::note_hint().into(),
            "note-save" => nova_brain::words::forge::note_add().into(),
            "note-cancel" => nova_brain::words::forge::note_cancel().into(),
            "notes-send" => nova_brain::words::forge::notes_send().into(),
            "notes-clear" => nova_brain::words::forge::notes_clear().into(),
            _ => match author::fields().iter().find(|f| f.1 == what) {
                Some(f) => w::author_field(f.2),
                None => format!("{}: {what}", self.title()),
            },
        }
    }
    fn offset<'a>(&self, app: &'a mut BrainApp) -> Option<&'a mut f32> {
        Some(&mut app.changes.scroll)
    }
    fn act(&self, app: &mut BrainApp, what: &str) {
        match what {
            "" => {}
            "commit" => app.forge_commit(),
            "review" => app.review_ask(),
            "publish" => app.forge_publish(),
            "push" => app.forge_push(),
            "retry" => {
                app.changes.retry();
                app.forge_retry();
            }
            "cancel" => app.forge_cancel(),
            "author" => app.forge_author(),
            "author-save" => app.forge_author_save(),
            "author-cancel" => app.forge_author_cancel(),
            "author-repo" => app.forge_author_scope(nova_brain::forge::author::Scope::Repo),
            "author-global" => app.forge_author_scope(nova_brain::forge::author::Scope::Global),
            "author-name" | "author-email" => {
                if let Some(form) = &mut app.forge.author {
                    form.focus = author::fields().iter().find(|f| f.1 == what).map_or(form.focus, |f| f.0);
                    form.typing = true;
                    let field = form.field_mut(form.focus);
                    let end = field.text().len();
                    field.place(end, false);
                }
            }
            "confirm" if app.commit_message().is_some() => app.forge_commit(),
            "confirm" => app.forge_publish(),
            "pr" if !app.layout.is_open(super::pr::ID) => app.layout.toggle(super::pr::ID),
            "pr" => {}
            "note-text" => {
                if let Some(e) = &mut app.changes.notes.editing {
                    e.typing = true;
                }
            }
            "note-save" => app.changes.notes.save(),
            "note-cancel" => app.changes.notes.cancel(),
            "notes-send" => app.send_notes(),
            "notes-clear" => app.notes_cleared(),
            _ => {
                if let Some(k) = what.strip_prefix("note:").and_then(|k| k.parse::<usize>().ok()) {
                    begin_note(app, k);
                    return;
                }
                if let Some(i) = what.strip_prefix("note-del:").and_then(|k| k.parse::<usize>().ok()) {
                    app.changes.notes.remove(i);
                    return;
                }
                if let Some(i) = what.strip_prefix("note-edit:").and_then(|k| k.parse::<usize>().ok()) {
                    if let Some(n) = app.changes.notes.list.get(i).cloned() {
                        app.changes.notes.begin(&n.path, n.line, &n.quote);
                    }
                    return;
                }
                if let Some(url) = what.strip_prefix("preview:") {
                    app.open_preview(url);
                } else if let Some(path) = what.strip_prefix("file:") {
                    app.select_change(path);
                }
            }
        }
    }
    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
        app.want_changes();
        // The pane's own area: the wheel over it scrolls it.
        b.hit(r, BrainAction::Pane(ID, String::new()));
        let bar = bar::Bar::of(app);
        let top = bar.height(b, r.w, m);
        bar.draw(b, r, m);
        let foot = if app.changes.notes.list.is_empty() { 0.0 } else { notes::FOOT };
        if foot > 0.0 {
            notes::foot(b, app, r, m);
        }
        let r = RectF::new(r.x, r.y + top, r.w, (r.h - top - foot).max(0.0));
        let shown = match app.changes.shown() {
            Some(c) if !c.files.is_empty() => c,
            _ if app.changes.failed().is_some() => return quiet(b, r, w::changes_failed(), m),
            _ => return quiet(b, r, if app.changes.reading() && app.changes.shown().is_none() { w::reading_changes() } else { w::no_changes() }, m),
        };
        let chosen = app.changes.selected.as_deref().and_then(|p| shown.file(p));
        let lines = chosen.map(|f| lines_of(shown, f)).unwrap_or_default();
        let path = chosen.map(|f| f.path.clone()).unwrap_or_default();
        let card_w = r.w - 32.0;
        let under: Vec<f32> = lines.iter().map(|row| notes::under_height(b, app, &path, row, card_w - GUTTER, m)).collect();
        // Comments (a review's findings) on lines the diff does not show stand under the card's head.
        let loose: Vec<usize> = (0..app.changes.notes.list.len())
            .filter(|&i| {
                let n = &app.changes.notes.list[i];
                n.path == path && !lines.iter().any(|r| r.number == Some(n.line) && (r.kind == Kind::Removed) == n.old())
            })
            .collect();
        let loose_h: Vec<f32> = loose.iter().map(|&i| notes::note_height(b, &app.changes.notes.list[i], true, card_w - 24.0, m)).collect();
        let card = CARD_HEAD + loose_h.iter().sum::<f32>() + lines.len().max(1) as f32 * LINE + under.iter().sum::<f32>() + 6.0;
        let total = TOP + shown.files.len() as f32 * ROW + GAP + if chosen.is_some() { card } else { 0.0 } + BOTTOM;
        // A file just chosen: its diff in view if it starts in the pane's lower half or under it.
        // Not while its hunks are still being read (git reads the chosen file's
        // alone): the card is only its head till then, and the offset clamped
        // to that short pane would leave the diff at the pane's bottom edge.
        let (card_top, has_card) = (TOP + shown.files.len() as f32 * ROW + GAP, chosen.is_some());
        let hunks_coming = chosen.is_some_and(|f| !shown.has_hunks(&f.path)) && app.changes.reading();
        if !hunks_coming && std::mem::take(&mut app.changes.reveal) && has_card && card_top > app.changes.scroll + r.h / 2.0 {
            app.changes.scroll = card_top - GAP;
        }
        // The rows are counted; what is drawn is cut to the pane.
        let scroll = app.changes.scroll.clamp(0.0, (total - r.h).max(0.0));
        app.changes.scroll = scroll;
        let (Some(shown), selected) = (app.changes.shown(), app.changes.selected.as_deref()) else { return };
        // What the window's viewer may scroll into sight is drawn too.
        let reach = nova_app::reach(r);
        let visible = |y: f32, h: f32| y + h > reach.y && y < reach.y + reach.h;
        b.clip(Some(r));
        let from = b.out.len();
        let mut y = r.y + TOP - scroll;
        for f in &shown.files {
            let row = RectF::new(r.x + 8.0, y, r.w - 16.0, ROW);
            if visible(y, ROW) {
                file_row(b, f, selected == Some(f.path.as_str()), app.changes.notes.count(&f.path), row, m);
            }
            y += ROW;
        }
        y += GAP;
        if let Some(f) = selected.and_then(|p| shown.file(p)) {
            let c = RectF::new(r.x + 16.0, y, r.w - 32.0, card);
            b.frost("changes-card", c, 12.0);
            card_head(b, f, RectF::new(c.x, c.y, c.w, CARD_HEAD), m);
            let mut ly = c.y + CARD_HEAD;
            for (&i, &h) in loose.iter().zip(&loose_h) {
                if visible(ly, h) {
                    let n = &app.changes.notes.list[i];
                    notes::kept(b, i, n, Some(n.line), RectF::new(c.x + 12.0, ly, c.w - 24.0, h), m);
                }
                ly += h;
            }
            let rows: &[rows::Row] = &lines;
            let gutter = if rows.iter().any(|r| r.number.is_some()) { GUTTER } else { 0.0 };
            let waiting = [rows::Row { kind: Kind::Gap, number: None, text: if shown.has_hunks(&f.path) { w::no_lines().into() } else { "…".into() } }];
            let mut spots = super::super::field::FieldSpots::default();
            for (k, row) in if rows.is_empty() { &waiting[..] } else { rows }.iter().enumerate() {
                let lr = RectF::new(c.x, ly, c.w, LINE);
                if visible(ly, LINE) {
                    line(b, row, gutter, lr, m);
                    if row.number.is_some() {
                        notes::plus(b, k, lr);
                    }
                }
                ly += LINE;
                let h = under.get(k).copied().unwrap_or(0.0);
                if h > 0.0 {
                    if visible(ly, h) {
                        notes::under(b, app, &mut spots, &f.path, row, RectF::new(c.x + gutter, ly, c.w - gutter - 8.0, h), m);
                    }
                    ly += h;
                }
            }
        }
        b.scrolled(Part::Pane(ID), from, r, (total - r.h).max(0.0));
        b.clip(None);
    }
}

/// Start a comment on the `k`-th line of the chosen file's diff.
fn begin_note(app: &mut BrainApp, k: usize) {
    let (Some(shown), Some(path)) = (app.changes.shown(), app.changes.selected.clone()) else { return };
    let Some(row) = shown.file(&path).and_then(|f| lines_of(shown, f).into_iter().nth(k)) else { return };
    let Some(line) = row.number else { return };
    let sign = match row.kind {
        Kind::Added => "+",
        Kind::Removed => "-",
        _ => " ",
    };
    app.changes.notes.begin(&path, line, &format!("{sign}{}", row.text));
}

/// The rows of `file`'s hunks: numbered when git gave them.
fn lines_of(shown: &SessionChanges, file: &FileDiff) -> Vec<rows::Row> {
    rows::rows(file, shown.from == Origin::Git)
}

/// A word in the middle of the pane.
fn quiet(b: &mut B, r: RectF, text: &str, m: &mut dyn Measure) {
    let st = b.ts(13.0, 400, b.text2());
    let w = m.text_width(text, &st);
    b.line(r.x + (r.w - w) / 2.0, r.y + r.h * 0.35, 20.0, text, st);
}

/// A file in the list: its folder quiet, its name, +N −M on the right, and
/// before them how many comments it has.
fn file_row(b: &mut B, f: &FileDiff, on: bool, noted: usize, row: RectF, m: &mut dyn Measure) {
    if on {
        b.selfrost("changes-on", row, 7.0);
    }
    b.hit(row, BrainAction::Pane(ID, format!("file:{}", f.path)));
    let mut right = diff::counts(b, f, row.x + row.w - 8.0, row, m);
    if noted > 0 {
        let st = b.ts(11.5, 600, nova_theme::Color::WHITE);
        let text = noted.to_string();
        let pw = m.text_width(&text, &st) + 12.0;
        let pill = RectF::new(right - 10.0 - pw, row.y + (row.h - 18.0) / 2.0, pw, 18.0);
        let accent = b.theme.accent.nova;
        b.plate("changes-noted", pill, PlateStyle::fill(9.0, accent, accent));
        b.line(pill.x + 6.0, pill.y, pill.h, text, st);
        right = pill.x;
    }
    let x = row.x + 8.0;
    let room = right - x - 10.0;
    let (dir, name) = f.path.rsplit_once('/').map_or(("", f.path.as_str()), |(d, n)| (d, n));
    let (dim, st) = (b.ts(13.0, 400, b.text2()), b.ts(13.0, if on { 500 } else { 400 }, b.text1()));
    let dir = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let dw = m.text_width(&dir, &dim);
    if dw + m.text_width(name, &st) <= room {
        b.line(x, row.y, row.h, dir, dim);
        b.line(x + dw, row.y, row.h, name, st);
    } else {
        // Too long: the name stays whole as long as it can.
        let nw = m.text_width(name, &st).min(room);
        let dir = m.ellipsize(&dir, room - nw, &dim);
        let dw = m.text_width(&dir, &dim);
        b.line(x, row.y, row.h, dir, dim);
        b.line(x + dw, row.y, row.h, m.ellipsize(name, room - dw, &st), st);
    }
}

/// The diff card's head: what happens to the file, its path, its counts.
fn card_head(b: &mut B, f: &FileDiff, r: RectF, m: &mut dyn Measure) {
    let ic = RectF::new(r.x + 12.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0);
    b.icon(ic, if f.kind == ChangeKind::Add { Icon::File } else { Icon::Edit }, b.text2());
    let right = diff::counts(b, f, r.x + r.w - 12.0, r, m);
    let st = b.ts(13.0, 500, b.text1());
    let label = match f.kind {
        ChangeKind::Update => f.path.clone(),
        kind => format!("{} · {}", diff::verb(kind), f.path),
    };
    b.line(ic.x + 22.0, r.y, r.h, m.ellipsize(&label, right - ic.x - 32.0, &st), st);
    let hair = b.p.line;
    b.plate("changes-card-line", RectF::new(r.x, r.y + r.h - 1.0, r.w, 1.0), PlateStyle::fill(0.0, hair, hair));
}

/// A line of the diff: its number in the `gutter` (none when no line has
/// one), the line as the transcript draws one.
fn line(b: &mut B, row: &rows::Row, gutter: f32, r: RectF, m: &mut dyn Measure) {
    if let Some(n) = row.number {
        let st = b.mono(11.5, b.text2());
        let label = n.to_string();
        let w = m.text_width(&label, &st);
        b.line(r.x + gutter - 8.0 - w, r.y, r.h, label, st);
    }
    diff::line(b, row.kind, &row.text, RectF::new(r.x + gutter, r.y, r.w - gutter, r.h), m);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::changes::Place;

    #[test]
    fn git_lines_are_numbered_and_an_agent_s_are_not() {
        let found = SessionChanges { place: Place::Folder("/p".into()), files: vec![], hunks_of: None, from: Origin::Journal };
        let git = SessionChanges { from: Origin::Git, ..found.clone() };
        let f = FileDiff::unified("a", ChangeKind::Update, "@@ -3 +3 @@\n-a\n+b\n", 1024);
        assert!(lines_of(&found, &f).iter().all(|r| r.number.is_none()), "an agent's edits have no numbers");
        assert_eq!(lines_of(&git, &f)[1].number, Some(3), "git's have");
    }

    #[test]
    fn a_file_s_row_chooses_it() {
        let chat = nova_brain::NewChat { provider: nova_brain::Provider::CLAUDE, model: None, autonomy: nova_brain::Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut app = BrainApp::new("/nonexistent/nova-brain-changes-pane.sock".into(), chat, std::sync::Arc::new(|| {}));
        Changes.act(&mut app, "file:src/b.rs");
        assert_eq!(app.changes.selected.as_deref(), Some("src/b.rs"));
        Changes.act(&mut app, "");
        assert_eq!(app.changes.selected.as_deref(), Some("src/b.rs"), "the pane's own area chooses nothing");
        assert_eq!(Changes.label(&app), w::changes(), "nothing read yet: the pane's name");
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The row of actions over «Изменения», as Claude Code's over its diff:
//! «Коммит», «Создать PR» (or the pull request's number and state once
//! there is one, and «Отправить» for commits it lacks), «Превью»; under
//! it what is being done or what failed with «Повторить»; and the commit
//! message or the pull request the agent wrote, with the button that uses
//! it. What each does is the model's ([`nova_brain::forge`]): a press here
//! commits, pushes or opens nothing by itself but through it. A commit git
//! refused for want of an author offers «Задать автора» instead of
//! «Повторить», and its form ([`super::author`]) takes the draft's place.

use crate::words::forge as w;
use super::super::{BrainAction, B};
use super::{author, ID};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::forge::{author::AuthorForm, Asked, Op};
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Tint};

/// The row of buttons.
const ROW: f32 = 44.0;
/// A line of the status or of the draft.
const LINE: f32 = 20.0;
/// The most lines of the agent's text the card shows: the pane is a third
/// of a window at worst; the whole text is in the transcript above.
const DRAFT_LINES: usize = 10;

/// A button of the row: its label, its word for [`super::Changes`]'s
/// `act`, whether it is the main one and whether it is dead.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Act {
    pub label: String,
    pub what: String,
    pub main: bool,
    pub dead: bool,
}

/// What the line under the buttons says.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Status {
    Busy(&'static str),
    Failed(String),
    Note(String),
}

/// The agent's text awaiting its button.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Draft {
    pub head: String,
    pub title: Option<String>,
    pub body: String,
    pub confirm: &'static str,
}

/// What the row shows now.
#[derive(Debug, Clone, Default)]
pub(super) struct Bar {
    pub acts: Vec<Act>,
    pub status: Option<Status>,
    pub draft: Option<Draft>,
    /// The commit failed for want of an author: the status offers to set one.
    pub wants_author: bool,
    /// The author's form, open.
    pub author: Option<AuthorForm>,
    /// A job runs: the form's button waits.
    pub busy: bool,
}

fn act(label: impl Into<String>, what: impl Into<String>, main: bool, dead: bool) -> Act {
    Act { label: label.into(), what: what.into(), main, dead }
}

impl Bar {
    /// The row for the shown session (asks the model to read the branch
    /// if what it has is old).
    pub(super) fn of(app: &mut BrainApp) -> Bar {
        app.want_forge();
        let mut bar = Bar::default();
        let busy = app.forge.busy.is_some() || app.working();
        let asked = app.forge.asked(app.current);
        // The agent's blocks, read once per frame.
        let message = app.commit_message();
        let pr_text = app.pr_text();
        if let Some(shown) = app.forge.shown(app.current) {
            let repo = &shown.repo;
            let pr = shown.pr.as_ref().ok().and_then(Option::as_ref);
            // Asked and not answered yet; once its block is here, the card has the button.
            let writing_commit = asked == Some(Asked::Commit) && message.is_none();
            let commit_drafted = asked == Some(Asked::Commit) && !writing_commit;
            bar.acts.push(act(if writing_commit { w::agent_writes() } else { w::commit() }, "commit", repo.dirty > 0 && !commit_drafted, busy || repo.dirty == 0 || writing_commit || commit_drafted));
            match pr {
                Some(pr) => {
                    bar.acts.push(act(format!("PR #{} · {}", pr.number, pr.state.word()), "pr", false, false));
                    if repo.unpushed.is_some_and(|n| n > 0) {
                        bar.acts.push(act(w::push(), "push", true, busy));
                    }
                }
                None if repo.remote => {
                    let drafted = asked == Some(Asked::Pr) && pr_text.is_some();
                    let writing = asked == Some(Asked::Pr) && !drafted;
                    // A branch with nothing committed over its base has nothing to
                    // propose; with no base known, the forge is the judge.
                    let nothing = repo.base.is_some() && repo.ahead == 0 && !repo.on_base() || repo.on_base() && repo.dirty == 0 && repo.ahead == 0 && repo.unpushed.is_none_or(|n| n == 0);
                    bar.acts.push(act(if writing { w::agent_writes() } else { w::create_pr() }, "publish", repo.dirty == 0 && !nothing && !drafted, busy || writing || drafted || repo.dirty > 0 || nothing));
                }
                None => {}
            }
        }
        if app.changes.shown().is_some_and(|c| !c.files.is_empty()) {
            let reviewing = app.reviewing();
            bar.acts.push(act(if reviewing { w::reviewing() } else { w::review_it() }, "review", false, busy || reviewing));
        }
        if let Some(t) = app.preview_targets().into_iter().next() {
            bar.acts.push(act(w::preview(&t.label), format!("preview:{}", t.url), false, false));
        }
        bar.status = if let Some(op) = &app.forge.busy {
            Some(Status::Busy(op.doing()))
        } else if let Some((op, why)) = &app.forge.error {
            Some(Status::Failed(match op {
                Op::Read => why.clone(),
                _ => format!("{} — {why}", failed(op)),
            }))
        } else if let Some(why) = app.changes.failed() {
            Some(Status::Failed(why.to_string()))
        } else {
            app.forge.note.clone().map(Status::Note)
        };
        bar.busy = app.forge.busy.is_some();
        bar.author = app.forge.author.clone();
        bar.wants_author = bar.author.is_none() && app.forge_wants_author();
        if bar.author.is_some() {
            // The form says what is wrong and has its own button: the
            // failure's line and «Коммит» wait for it.
            if matches!(bar.status, Some(Status::Failed(_))) {
                bar.status = None;
            }
            if let Some(commit) = bar.acts.iter_mut().find(|a| a.what == "commit") {
                commit.dead = true;
                commit.main = false;
            }
            return bar;
        }
        if let Some(message) = message {
            let (title, body) = message.split_once('\n').map_or((message.as_str(), ""), |(t, b)| (t, b));
            bar.draft = Some(Draft { head: w::commit_draft().into(), title: Some(title.trim().into()), body: body.trim().into(), confirm: w::commit_confirm() });
        } else if let Some(t) = pr_text {
            let repo = app.forge.shown(app.current).map(|s| s.repo.clone()).unwrap_or_default();
            let base = repo.base.clone().unwrap_or_else(|| "main".into());
            let branch = if repo.on_base() { t.branch.clone().unwrap_or_else(|| nova_brain::forge::ask::branch_for(&t.title)) } else { repo.branch.clone() };
            bar.draft = Some(Draft { head: w::pr_draft(&base, &branch), title: Some(t.title), body: t.body, confirm: w::create_pr() });
        }
        bar
    }

    /// How tall it is at width `w`.
    pub(super) fn height(&self, b: &B, w: f32, m: &mut dyn Measure) -> f32 {
        let mut h = self.places(w, m).last().map_or(0.0, |&(row, _)| (row + 1) as f32 * ROW);
        if let Some(st) = &self.status {
            h += status_lines(b, st, w, m).len() as f32 * LINE + 4.0;
        }
        if let Some(d) = &self.draft {
            h += card_height(b, d, w - 32.0, m) + 10.0;
        }
        h += self.height_of_author() + if self.author.is_some() { 10.0 } else { 0.0 };
        h
    }

    /// Where each button goes in a bar `w` wide: its row and its place in
    /// it from the bar's left edge. Buttons with no room left in a row go
    /// on the next one: with a pull request open «Превью · localhost:5173»
    /// no longer fitted beside the others and was not drawn at all (#959).
    fn places(&self, w: f32, m: &mut dyn Measure) -> Vec<(usize, f32)> {
        let (mut row, mut x) = (0, 16.0);
        self.acts.iter().map(|a| {
            let width = Button::new(&a.label, Size::S).width(m);
            if x > 16.0 && x + width > w - 8.0 {
                (row, x) = (row + 1, 16.0);
            }
            let at = (row, x);
            x += width + 8.0;
            at
        }).collect()
    }

    /// The author's card, when open.
    fn height_of_author(&self) -> f32 {
        self.author.as_ref().map_or(0.0, author::height)
    }

    /// Draw it at the top of `r`; returns the height it took.
    pub(super) fn draw(&self, b: &mut B, r: RectF, m: &mut dyn Measure) -> f32 {
        let mut y = r.y;
        let places = self.places(r.w, m);
        for (a, &(row, x)) in self.acts.iter().zip(&places) {
            let mut button = Button::new(&a.label, Size::S).disabled(a.dead);
            if a.main && !a.dead {
                button = button.tint(Tint::Accent(b.theme.accent.chosen[1]));
            }
            let by = y + row as f32 * ROW + (ROW - Size::S.height()) / 2.0;
            b.button(&format!("forge-{}", a.what), r.x + x, by, button, BrainAction::Pane(ID, a.what.clone()), m);
        }
        y += places.last().map_or(0.0, |&(row, _)| (row + 1) as f32 * ROW);
        if let Some(s) = &self.status {
            let color = if matches!(s, Status::Failed(_)) { b.theme.accent.danger } else { b.text2() };
            let st = b.ts(12.5, 400, color);
            let retry = matches!(s, Status::Failed(_));
            let lines = status_lines(b, s, r.w, m);
            for (i, l) in lines.iter().enumerate() {
                b.line(r.x + 16.0, y + i as f32 * LINE, LINE, l.clone(), st);
            }
            if retry {
                // Repeating cannot help a commit without an author: set one.
                let (label, what) = if self.wants_author { (w::set_author(), "author") } else { (w::retry(), "retry") };
                let mut button = Button::new(label, Size::S);
                if self.wants_author {
                    button = button.tint(Tint::Accent(b.theme.accent.chosen[1]));
                }
                let bx = r.x + r.w - 16.0 - button.width(m);
                b.button(&format!("forge-{what}"), bx, y + (LINE - Size::S.height()) / 2.0, button, BrainAction::Pane(ID, what.into()), m);
            }
            y += lines.len() as f32 * LINE + 4.0;
        }
        if let Some(d) = &self.draft {
            let c = RectF::new(r.x + 16.0, y + 4.0, r.w - 32.0, card_height(b, d, r.w - 32.0, m));
            card(b, d, c, m);
            y = c.y + c.h + 6.0;
        }
        if let Some(form) = &self.author {
            let c = RectF::new(r.x + 16.0, y + 4.0, r.w - 32.0, author::height(form));
            author::card(b, form, self.busy, c, m);
            y = c.y + c.h + 6.0;
        }
        y - r.y
    }
}

/// The most lines a status takes: an error of git or gh says what to do
/// in a sentence or two; past that it is a log, which is in the transcript.
const STATUS_LINES: usize = 3;

/// The status wrapped to the width left by «Повторить».
fn status_lines(b: &B, s: &Status, w: f32, m: &mut dyn Measure) -> Vec<String> {
    let (text, room) = match s {
        Status::Busy(t) => (t.to_string(), w - 32.0),
        // Room for «Повторить», or the wider «Задать автора».
        Status::Failed(t) => (t.clone(), w - 32.0 - 128.0),
        Status::Note(t) => (t.clone(), w - 32.0),
    };
    nova_paint::wrap::lines(&text, room, STATUS_LINES, &b.ts(12.5, 400, b.text2()), m).lines
}

/// What a failed op is called in the line under the buttons.
fn failed(op: &Op) -> &'static str {
    match op {
        Op::Read => w::not_read(),
        Op::Commit => w::not_committed(),
        Op::Publish => w::pr_not_created(),
        Op::Push => w::not_pushed(),
        Op::Fix(_) => w::log_not_read(),
        Op::Author => w::author_not_set(),
        Op::Merge => w::not_merged(),
        Op::Ready => w::not_ready(),
    }
}

fn body_lines(b: &B, d: &Draft, w: f32, m: &mut dyn Measure) -> Vec<String> {
    if d.body.is_empty() {
        return Vec::new();
    }
    let st = b.ts(12.5, 400, b.text2());
    nova_paint::wrap::lines(&d.body, w - 24.0, DRAFT_LINES, &st, m).lines
}

fn card_height(b: &B, d: &Draft, w: f32, m: &mut dyn Measure) -> f32 {
    let lines = body_lines(b, d, w, m).len() + usize::from(d.title.is_some());
    28.0 + lines as f32 * LINE + ROW
}

/// The agent's text in a frosted card, its button and «Отмена» under it.
fn card(b: &mut B, d: &Draft, c: RectF, m: &mut dyn Measure) {
    b.frost("forge-draft", c, 12.0);
    let head = b.ts(11.5, 600, b.text2());
    b.line(c.x + 12.0, c.y + 4.0, 24.0, m.ellipsize(&d.head, c.w - 24.0, &head), head);
    let mut y = c.y + 28.0;
    if let Some(t) = &d.title {
        let st = b.ts(13.0, 600, b.text1());
        b.line(c.x + 12.0, y, LINE, m.ellipsize(t, c.w - 24.0, &st), st);
        y += LINE;
    }
    let st = b.ts(12.5, 400, b.text2());
    for l in body_lines(b, d, c.w, m) {
        b.line(c.x + 12.0, y, LINE, l, st);
        y += LINE;
    }
    let by = y + (ROW - Size::S.height()) / 2.0;
    let ok = Button::new(d.confirm, Size::S).tint(Tint::Accent(b.theme.accent.chosen[1]));
    let x = c.x + 12.0;
    let w = b.button("forge-confirm", x, by, ok, BrainAction::Pane(ID, "confirm".into()), m);
    b.button("forge-cancel", x + w + 8.0, by, Button::new(w::cancel(), Size::S), BrainAction::Pane(ID, "cancel".into()), m);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::forge::{ForgeProvider, Repo, Tools, Vcs};
    use nova_brain::{Autonomy, NewChat, Provider, Role, SessionInfo, State};

    /// A work tree that is what it is told and a forge with no PR.
    struct Still(Repo);
    impl Vcs for Still {
        fn repo(&self, _: &std::path::Path) -> Result<Repo, nova_brain::forge::Fault> {
            Ok(self.0.clone())
        }
        fn commit(&self, _: &std::path::Path, _: &str) -> Result<String, nova_brain::forge::Fault> {
            Ok("1".into())
        }
        fn branch(&self, _: &std::path::Path, _: &str) -> Result<(), nova_brain::forge::Fault> {
            Ok(())
        }
        fn push(&self, _: &std::path::Path, _: &str) -> Result<(), nova_brain::forge::Fault> {
            Ok(())
        }
    }
    impl ForgeProvider for Still {
        fn name(&self) -> &'static str {
            "Still"
        }
        fn find(&self, _: &std::path::Path, _: &str) -> Result<Option<nova_brain::forge::PullRequest>, nova_brain::forge::Fault> {
            Ok(None)
        }
        fn create(&self, _: &std::path::Path, _: &nova_brain::forge::PrDraft) -> Result<(), nova_brain::forge::Fault> {
            Ok(())
        }
        fn failed_log(&self, _: &std::path::Path, _: &nova_brain::forge::Check) -> Result<String, nova_brain::forge::Fault> {
            Ok(String::new())
        }
        fn log_command(&self, _: &nova_brain::forge::Check) -> Option<String> {
            None
        }
        fn watch(&self, _: &std::path::Path, _: u64) -> Option<std::process::Command> {
            None
        }
    }

    fn bar_for(repo: Repo) -> Bar {
        Bar::of(&mut app_for(repo))
    }

    fn app_for(repo: Repo) -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut app = BrainApp::new("/nonexistent/nova-brain-bar.sock".into(), chat, std::sync::Arc::new(|| {}));
        let tools = Tools { vcs: std::sync::Arc::new(Still(repo.clone())), forge: std::sync::Arc::new(Still(repo)) };
        app.forge = nova_brain::forge::Forge::over(tools);
        app.sessions.push(SessionInfo { goal: None, talk: false, remote: None, account: None, id: 1, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false });
        app.current = Some(1);
        // The fake's read, on a thread of its own, a job of the window.
        app.want_forge();
        app.rest();
        assert!(app.forge.shown(Some(1)).is_some(), "the branch is read");
        app
    }

    fn states(bar: &Bar) -> Vec<(&str, bool, bool)> {
        bar.acts.iter().map(|a| (a.label.as_str(), a.main, a.dead)).collect()
    }

    #[test]
    fn buttons_follow_the_branch() {
        let base = Repo { root: "/p".into(), branch: "sn/x".into(), base: Some("main".into()), remote: true, ..Repo::default() };
        let dirty = bar_for(Repo { dirty: 3, ahead: 0, ..base.clone() });
        assert_eq!(states(&dirty), [(w::commit(), true, false), (w::create_pr(), false, true)], "commit first");
        let committed = bar_for(Repo { ahead: 2, ..base.clone() });
        assert_eq!(states(&committed), [(w::commit(), false, true), (w::create_pr(), true, false)], "nothing to commit, a PR to open");
        let clean_main = bar_for(Repo { branch: "main".into(), unpushed: Some(0), ..base.clone() });
        assert_eq!(states(&clean_main), [(w::commit(), false, true), (w::create_pr(), false, true)], "nothing on main to propose");
        let local = bar_for(Repo { remote: false, dirty: 1, ..base });
        assert_eq!(states(&local), [(w::commit(), true, false)], "no remote: no PR");
    }

    /// #959: beside «PR #12 · открыт» the preview's button had no room and was not drawn.
    #[test]
    fn buttons_with_no_room_go_on_a_second_row() {
        use crate::ui::tests::Mono;
        let mut bar = Bar::default();
        for (label, what) in [(w::commit(), "commit"), ("PR #12 · открыт", "pr"), (w::review_it(), "review"), ("Превью · localhost:34491", "preview:x")] {
            bar.acts.push(act(label, what, false, false));
        }
        let wide = bar.places(2000.0, &mut Mono);
        assert!(wide.iter().all(|&(row, _)| row == 0) && wide.windows(2).all(|p| p[0].1 < p[1].1), "room for all: one row, in order: {wide:?}");
        let last = wide[3].1 + Button::new(&bar.acts[3].label, Size::S).width(&mut Mono);
        // A bar the last button overhangs by a pixel.
        let narrow = bar.places(last + 7.0, &mut Mono);
        assert_eq!(narrow.len(), 4, "every button has a place");
        assert_eq!((narrow[2].0, narrow[3]), (0, (1, 16.0)), "the last one starts the second row: {narrow:?}");
        // One too wide for the bar still has its row.
        let tiny = bar.places(40.0, &mut Mono);
        assert_eq!(tiny.iter().map(|&(row, _)| row).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(Bar::default().places(400.0, &mut Mono), []);
    }

    #[test]
    fn a_commit_without_an_author_offers_the_form_in_place_of_a_retry() {
        use nova_brain::forge::author::{AuthorField, AuthorForm, Author};
        use nova_brain::forge::Fault;
        let mut app = app_for(Repo { root: "/p".into(), branch: "sn/x".into(), dirty: 1, ..Repo::default() });
        app.forge.error = Some((Op::Commit, "rejected".into()));
        assert!(!Bar::of(&mut app).wants_author, "another failure: «Повторить»");
        app.forge.error = Some((Op::Commit, Fault::NoAuthor.to_string()));
        let bar = Bar::of(&mut app);
        assert!(bar.wants_author && bar.author.is_none());
        assert!(matches!(&bar.status, Some(Status::Failed(t)) if t.starts_with("Коммит не сделан — git не знает автора")));
        app.forge.author = Some(AuthorForm::new(Author { name: "владелец".into(), email: String::new() }));
        let bar = Bar::of(&mut app);
        assert!(!bar.wants_author && bar.author.is_some(), "the form instead of the offer");
        assert!(bar.status.is_none(), "the form says what is wrong, not the line over it");
        assert_eq!(states(&bar)[0], (w::commit(), false, true), "«Коммит» waits for the form");
        assert_eq!(super::super::author::height(bar.author.as_ref().unwrap()), bar.height_of_author());
        app.forge.author.as_mut().unwrap().typing = false;
        super::super::Changes.act(&mut app, "author-name");
        let form = app.forge.author.as_ref().unwrap();
        assert_eq!((form.focus, form.typing, form.name.caret()), (AuthorField::Name, true, "владелец".len()), "a click gives the field the keys, the caret at its end");
        super::super::Changes.act(&mut app, "author-global");
        assert_eq!(app.forge.author.as_ref().unwrap().scope, nova_brain::forge::author::Scope::Global);
        super::super::Changes.act(&mut app, "author-cancel");
        assert!(app.forge.author.is_none(), "nothing written, the form gone");
        use super::super::super::Pane;
        assert_eq!(super::super::Changes.name(&app, "author-email"), "Автор: Почта");
    }
}

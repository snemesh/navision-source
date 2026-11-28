// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «PR»: the pull request of the session's branch, as Claude Code's PR
//! card — its number, title and state, its checks with their status (a
//! press on one opens its page; a failed one has «Починить», which gives
//! the agent the log of its failed steps), and the words of its review.
//! What it shows is the model's ([`nova_brain::forge`]); drawing asks it
//! to read when what it has is old, so a closed pane reads nothing, and a
//! wait for running checks is the forge's own process, not a clock here.

mod auto;

use crate::words::forge as w;
use super::{BrainAction, Pane, Part, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::forge::{Bucket, Check, Comment, PullRequest};
use nova_brain::layout::PaneId;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};

pub(super) struct Pr;

pub(crate) const ID: PaneId = PaneId("pr");

const LINE: f32 = 20.0;
const ROW: f32 = 32.0;
const PAD: f32 = 16.0;
/// The most lines of one comment shown: a review can be pages; the rest
/// is a press away on the forge.
const COMMENT_LINES: usize = 6;

impl Pane for Pr {
    fn id(&self) -> PaneId {
        ID
    }
    fn title(&self) -> &'static str {
        "PR"
    }
    fn label(&self, app: &BrainApp) -> String {
        match pr_of(app) {
            Some(pr) => format!("PR #{} · {}", pr.number, pr.state.word()),
            None => self.title().to_string(),
        }
    }
    fn icon(&self) -> Icon {
        Icon::Pulse
    }
    /// The buttons and switches as a person hears them.
    fn name(&self, app: &BrainApp, what: &str) -> String {
        let state = |on: bool| if on { "✓" } else { "○" };
        match what {
            "merge" => w::merge().into(),
            "ready" => w::ready().into(),
            "archive" => w::to_archive().into(),
            "review-agent" => w::review_to_agent().into(),
            "refresh" => w::refresh().into(),
            "auto-merge:on" | "auto-merge:off" => format!("{} {}", w::auto_merge(), state(app.forge.autopilot.merges(app.current))),
            "auto-fix:on" | "auto-fix:off" => format!("{} {}", w::auto_fix(), state(app.forge.autopilot.fixes(app.current))),
            _ => format!("{}: {what}", self.title()),
        }
    }
    fn offset<'a>(&self, app: &'a mut BrainApp) -> Option<&'a mut f32> {
        Some(&mut app.forge.scroll)
    }
    fn act(&self, app: &mut BrainApp, what: &str) {
        match what {
            "refresh" => app.forge_refresh(),
            "retry" => app.forge_retry(),
            "merge" => app.forge_merge(),
            "ready" => app.forge_ready(),
            "review-agent" => app.review_to_agent(),
            "auto-merge:on" | "auto-merge:off" => app.autopilot_merge(what.ends_with(":on")),
            "auto-fix:on" | "auto-fix:off" => app.autopilot_fix(what.ends_with(":on")),
            "archive" => {
                if let Some(id) = app.current {
                    app.close(id);
                }
            }
            _ => {
                if let Some(name) = what.strip_prefix("fix:") {
                    app.forge_fix(name);
                } else if let Some(url) = what.strip_prefix("open:") {
                    open(url);
                }
            }
        }
    }
    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
        app.want_forge();
        b.hit(r, BrainAction::Pane(ID, String::new()));
        let busy = app.forge.busy.is_some() || app.working();
        // A new chat has no session yet: there is no branch to read, and
        // «not a repository» would be wrong for a folder that is one.
        if app.current.is_none() {
            return quiet(b, r, w::pr_no_chat(), m);
        }
        if nova_brain::remote::of(app.folder()).is_some() {
            return quiet(b, r, nova_brain::words::forge::on_host(), m);
        }
        let Some(shown) = app.forge.shown(app.current) else {
            let why = app.forge.error.as_ref().map_or(if app.forge.busy.is_some() { nova_brain::words::forge::reading() } else { nova_brain::words::forge::not_a_repo() }, |(_, w)| w.as_str());
            return quiet(b, r, why, m);
        };
        let pr = match &shown.pr {
            Ok(Some(pr)) => pr.clone(),
            Ok(None) => return quiet(b, r, &no_pr(&shown.repo), m),
            Err(f) => {
                let said = f.to_string();
                quiet(b, r, &said, m);
                let button = Button::new(w::refresh(), Size::S);
                let x = r.x + (r.w - button.width(m)) / 2.0;
                b.button("pr-refresh", x, r.y + r.h * 0.35 + 28.0, button, BrainAction::Pane(ID, "refresh".into()), m);
                return;
            }
        };
        let note = status(app);
        let forge = app.forge.name();
        let watching = app.forge.watching();
        let lines = Lines::of(b, &pr, r.w, m);
        let total = lines.height() + if note.is_some() { LINE } else { 0.0 } + PAD * 2.0 + ROW + auto::height(&pr);
        let scroll = app.forge.scroll.clamp(0.0, (total - r.h).max(0.0));
        app.forge.scroll = scroll;
        b.clip(Some(r));
        let from = b.out.len();
        let mut y = r.y + 8.0 - scroll;
        let x = r.x + PAD;
        let w = r.w - 2.0 * PAD;
        // The title, then what it is.
        let st = b.ts(14.0, 600, b.text1());
        for l in &lines.title {
            b.line(x, y, LINE + 2.0, l.clone(), st);
            y += LINE + 2.0;
        }
        let dim = b.ts(12.5, 400, b.text2());
        let mut about = format!("#{} · {} · {} → {}", pr.number, pr.state.word(), pr.head, pr.base);
        if let Some(r) = review_word(&pr.review) {
            about += &format!(" · {r}");
        }
        if pr.mergeable == "CONFLICTING" {
            about += &format!(" · {}", w::conflict());
        }
        b.line(x, y, LINE, m.ellipsize(&about, w, &dim), dim);
        y += LINE + 6.0;
        let open = Button::new(if forge == "GitHub" { w::open_github() } else { w::open() }, Size::S).icon(Icon::Globe);
        let mut bx = x;
        // The step it waits for leads: «Влить» once it can go, «Готов к ревью» for a draft.
        let lead = match pr.state {
            nova_brain::forge::PrState::Open => Some((w::merge(), "merge", pr.can_merge())),
            nova_brain::forge::PrState::Draft => Some((w::ready(), "ready", true)),
            _ => None,
        };
        if let Some((label, what, can)) = lead {
            let button = Button::new(label, Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(busy || !can);
            bx += b.button(&format!("pr-{what}"), bx, y, button, BrainAction::Pane(ID, what.into()), m) + 8.0;
        }
        bx += b.button("pr-open", bx, y, open, BrainAction::Pane(ID, format!("open:{}", pr.url)), m) + 8.0;
        b.button("pr-refresh", bx, y, Button::new(w::refresh(), Size::S).disabled(app.forge.busy.is_some()), BrainAction::Pane(ID, "refresh".into()), m);
        y += ROW + 4.0;
        if let Some((text, bad)) = &note {
            let st = b.ts(12.5, 400, if *bad { b.theme.accent.danger } else { b.text2() });
            b.line(x, y, LINE, m.ellipsize(text, w, &st), st);
            y += LINE;
        }
        y = auto::draw(b, app, &pr, x, y, w, m);
        // The checks.
        y = section(b, x, y, w, &checks_summary(&pr, watching), m);
        for c in &pr.checks {
            check_row(b, c, RectF::new(r.x + 8.0, y, r.w - 16.0, ROW), busy, m);
            y += ROW;
        }
        // The review.
        if !pr.comments.is_empty() {
            y = section(b, x, y + 6.0, w, &w::review(&w::WORDS.count(pr.comments.len())), m);
            // The review's words to the agent, as «Починить» gives a check's log; a merged one's are history.
            if matches!(pr.state, nova_brain::forge::PrState::Open | nova_brain::forge::PrState::Draft) {
                let give = Button::new(w::review_to_agent(), Size::S).disabled(busy);
                let gw = give.width(m);
                b.button("pr-review-agent", x + w - gw, y - ROW + (ROW - Size::S.height()) / 2.0, give, BrainAction::Pane(ID, "review-agent".into()), m);
            }
            for (c, body) in pr.comments.iter().zip(&lines.comments) {
                y = comment(b, c, body, x, y, w, m);
            }
        }
        b.scrolled(Part::Pane(ID), from, r, (total - r.h).max(0.0));
        b.clip(None);
    }
}

/// The shown session's pull request.
fn pr_of(app: &BrainApp) -> Option<&PullRequest> {
    app.forge.shown(app.current)?.pr.as_ref().ok()?.as_ref()
}

/// What is being done, or what failed («true»).
fn status(app: &BrainApp) -> Option<(String, bool)> {
    if let Some(op) = &app.forge.busy {
        return Some((op.doing().to_string(), false));
    }
    if let Some((_, why)) = &app.forge.error {
        return Some((why.clone(), true));
    }
    app.forge.note.clone().map(|n| (n, false))
}

/// The pane's wrapped texts, laid out once per frame.
struct Lines {
    title: Vec<String>,
    comments: Vec<Vec<String>>,
}

impl Lines {
    fn of(b: &B, pr: &PullRequest, w: f32, m: &mut dyn Measure) -> Lines {
        let st = b.ts(14.0, 600, b.text1());
        let title = nova_paint::wrap::lines(&pr.title, w - 2.0 * PAD, 2, &st, m).lines;
        let body = b.ts(12.5, 400, b.text1());
        let comments = pr.comments.iter().map(|c| nova_paint::wrap::lines(c.body.trim(), w - 2.0 * PAD, COMMENT_LINES, &body, m).lines).collect();
        Lines { title, comments }
    }

    fn height(&self) -> f32 {
        self.title.len() as f32 * (LINE + 2.0) + LINE + 6.0 + ROW + 4.0 + ROW + self.comments.iter().map(|c| LINE + c.len() as f32 * LINE + 8.0).sum::<f32>() + if self.comments.is_empty() { 0.0 } else { ROW + 6.0 }
    }
}

/// «Проверки · 2 прошли, 1 упала, ждём 1».
fn checks_summary(pr: &PullRequest, watching: bool) -> String {
    if pr.checks.is_empty() {
        return w::no_checks().into();
    }
    let mut parts = Vec::new();
    for (bucket, words) in [(Bucket::Pass, w::PASSED), (Bucket::Fail, w::FAILED), (Bucket::Pending, w::PENDING)] {
        let n = pr.count(bucket);
        if n > 0 {
            parts.push(format!("{n} {}", words.of(n)));
        }
    }
    let mut s = w::checks(&parts.join(", "));
    if watching {
        s += w::waiting_end();
    }
    s
}

fn review_word(decision: &str) -> Option<&'static str> {
    match decision {
        "APPROVED" => Some(w::approved()),
        "CHANGES_REQUESTED" => Some(w::changes_asked()),
        "REVIEW_REQUIRED" => Some(w::review_waits()),
        _ => None,
    }
}

/// A section's head with a hairline over it; returns where its rows begin.
fn section(b: &mut B, x: f32, y: f32, w: f32, text: &str, m: &mut dyn Measure) -> f32 {
    let hair = b.p.line;
    b.plate("pr-hair", RectF::new(x, y + 4.0, w, 1.0), PlateStyle::fill(0.0, hair, hair));
    let st = b.ts(12.0, 600, b.text2());
    b.line(x, y + 6.0, ROW - 6.0, m.ellipsize(text, w, &st), st);
    y + ROW
}

/// A check: its mark, name and workflow; a press opens its page, a failed
/// one has «Починить».
fn check_row(b: &mut B, c: &Check, row: RectF, busy: bool, m: &mut dyn Measure) {
    if !c.link.is_empty() {
        b.hit(row, BrainAction::Pane(ID, format!("open:{}", c.link)));
    }
    let (icon, color) = match c.bucket {
        Bucket::Pass => (Icon::Check, b.theme.accent.success),
        Bucket::Fail => (Icon::Close, b.theme.accent.danger),
        Bucket::Pending => (Icon::Clock, b.theme.accent.warning),
        Bucket::Skipping | Bucket::Cancel => (Icon::Min, b.text2()),
    };
    b.icon(RectF::new(row.x + 8.0, row.y + (row.h - 14.0) / 2.0, 14.0, 14.0), icon, color);
    let mut right = row.x + row.w - 8.0;
    if c.bucket == Bucket::Fail {
        let fix = Button::new(w::fix(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(busy);
        right -= fix.width(m);
        b.button(&format!("pr-fix-{}", c.name), right, row.y + (row.h - Size::S.height()) / 2.0, fix, BrainAction::Pane(ID, format!("fix:{}", c.name)), m);
        right -= 8.0;
    }
    let x = row.x + 30.0;
    let st = b.ts(13.0, 500, b.text1());
    let name = m.ellipsize(&c.name, right - x, &st);
    let nw = m.text_width(&name, &st);
    b.line(x, row.y, row.h, name, st);
    let what = if c.workflow.is_empty() { &c.description } else { &c.workflow };
    if !what.is_empty() && x + nw + 12.0 < right {
        let dim = b.ts(12.0, 400, b.text2());
        b.line(x + nw + 8.0, row.y, row.h, m.ellipsize(what, right - x - nw - 8.0, &dim), dim);
    }
}

/// A word of review: who, what they decided, on which line; its text.
fn comment(b: &mut B, c: &Comment, body: &[String], x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let mut head = c.author.clone();
    match c.verdict.as_str() {
        "APPROVED" => head += w::approved_by(),
        "CHANGES_REQUESTED" => head += w::asks_changes(),
        _ => {}
    }
    if let Some(p) = &c.path {
        head += &format!(" · {p}{}", c.line.map_or(String::new(), |l| format!(":{l}")));
    }
    if !c.link.is_empty() {
        b.hit(RectF::new(x, y, w, LINE + body.len() as f32 * LINE), BrainAction::Pane(ID, format!("open:{}", c.link)));
    }
    let st = b.ts(12.5, 600, b.text1());
    b.line(x, y, LINE, m.ellipsize(&head, w, &st), st);
    let mut y = y + LINE;
    let text = b.ts(12.5, 400, b.text1());
    for l in body {
        b.line(x, y, LINE, l.clone(), text);
        y += LINE;
    }
    y + 8.0
}

/// A word in the middle of the pane.
fn quiet(b: &mut B, r: RectF, text: &str, m: &mut dyn Measure) {
    let st = b.ts(13.0, 400, b.text2());
    let lines = nova_paint::wrap::lines(text, r.w - 40.0, 3, &st, m).lines;
    let mut y = r.y + r.h * 0.35 - lines.len() as f32 * 10.0;
    for l in lines {
        let w = m.text_width(&l, &st);
        b.line(r.x + (r.w - w) / 2.0, y, 20.0, l, st);
        y += 20.0;
    }
}

/// Open a page of the forge in the browser. Only web addresses: what the
/// forge's answer says is data, never a program or a file to run.
fn open(url: &str) {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return;
    }
    if let Err(err) = nova_launch::spawn_reaped(std::process::Command::new("xdg-open").arg(url)) {
        tracing::warn!(%err, "pr: cannot open the page");
    }
}

/// Why the pane shows no PR, and what to do: «Создать PR» is in
/// «Изменения» only when the branch has somewhere to go (a remote, not
/// detached) — seen live 2026-10-27: a folder with no origin was sent to a
/// button that was not there.
fn no_pr(repo: &nova_brain::forge::Repo) -> String {
    match (repo.remote, repo.detached) {
        (false, _) => w::no_origin().into(),
        (true, true) => w::detached().into(),
        (true, false) => w::no_pr_yet(&repo.branch),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_remote_the_pane_does_not_send_to_a_missing_button() {
        use nova_brain::forge::Repo;
        let repo = |remote, detached| Repo { root: "/p".into(), branch: "nova/s44".into(), remote, detached, ..Repo::default() };
        assert!(no_pr(&repo(false, false)).contains("нет удалённого"));
        assert!(!no_pr(&repo(false, false)).contains("Создать PR"));
        assert!(no_pr(&repo(true, true)).contains("отсоединён"));
        assert!(no_pr(&repo(true, false)).contains("«Создать PR»"));
    }

    #[test]
    fn checks_are_summed_up_in_words() {
        let c = |bucket| Check { bucket, ..Check::default() };
        let pr = PullRequest { checks: vec![c(Bucket::Pass), c(Bucket::Pass), c(Bucket::Fail), c(Bucket::Pending)], ..PullRequest::default() };
        assert_eq!(checks_summary(&pr, true), "Проверки · 2 прошли, 1 упала, 1 идёт · жду конца");
        assert_eq!(checks_summary(&PullRequest::default(), false), w::no_checks());
        assert_eq!(review_word("CHANGES_REQUESTED"), Some(w::changes_asked()));
        assert_eq!(review_word(""), None);
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The transcript's cards: a run of the agent's steps (one line that opens
//! to them), a tool call (its glyph, what it does, how it ended), an
//! approval (how risky it is, what the agent asks to do, its diff, the
//! buttons with their keys, or the answer given) — a plan handed over in
//! plan mode is one too, «Принять план».

use crate::words::cards as w;
use super::super::{diff, g, BrainAction, B};
use super::steps::{self, Run};
use nova_brain::approve::{risk, Risk};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{Approval, BrainApp, Decision, Tool};
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{Button, Icon, PlateStyle, Tint};

/// A tool call's card in `r`; `done`: how it ended (`None` while it runs);
/// `local`: the chat's files are this computer's, so a click opens them.
pub(super) fn tool(b: &mut B, tool: &Tool, done: Option<bool>, local: bool, r: RectF, m: &mut dyn Measure) {
    b.frost("tool", r, 12.0);
    let ic = RectF::new(r.x + 10.0, r.y + (r.h - 22.0) / 2.0, 22.0, 22.0);
    let (icon, mono) = tool_icon(tool);
    b.icon(RectF::new(ic.x + 3.0, ic.y + 3.0, 16.0, 16.0), icon, b.text2());
    let st = if mono { b.mono(12.5, b.text1()) } else { b.ts(13.0, 500, b.text1()) };
    let status_w = 24.0;
    let label = steps::label(tool);
    let label = m.ellipsize(&label, r.w - 30.0 - 22.0 - status_w - 10.0, &st);
    if let Some(action) = opens(tool).filter(|_| local) {
        // The file it read or changed opens, as a link in an answer does:
        // a faint underline, full under the pointer.
        let over = b.hover.is_some_and(|(px, py)| px >= r.x && px < r.x + r.w && py >= r.y && py < r.y + r.h);
        let c = st.color.with_alpha(if over { 0.9 } else { 0.28 });
        let base = r.y + (r.h - st.size * 1.3) / 2.0 + st.size * 1.08;
        b.plate("tool-link", RectF::new(ic.x + 30.0, base + 1.0, m.text_width(&label, &st), 1.0), PlateStyle::fill(0.0, c, c));
        b.hit(r, action);
    }
    b.line(ic.x + 30.0, r.y, r.h, label, st);
    status(b, done, r);
}

/// What a click on a tool call's card opens: the picture it read (in
/// «Разметка» or the viewer, as a thumbnail does), a PDF in its viewer,
/// any other file it read or changed in the editor. Commands, searches
/// and the rest open nothing.
pub(super) fn opens(tool: &Tool) -> Option<BrainAction> {
    let path = match tool {
        Tool::Read { path } => path,
        Tool::Edit { files, .. } if files.len() == 1 => &files[0].path,
        _ => return None,
    };
    let p = std::path::Path::new(path);
    let viewed = nova_brain::attach::Kind::of(p) == nova_brain::attach::Kind::Image || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    Some(if viewed {
        BrainAction::Open(path.clone())
    } else {
        BrainAction::OpenLink(nova_brain::markdown::Link::Path { path: path.clone(), line: Some(1) })
    })
}

/// A run of steps in `r`, as Claude Code's quiet line: what the run did
/// («Выполнено 6 команд · cargo, git»; the step running now while it works,
/// with its dot), ▸ or ▾, how many failed, and for a folded run of several
/// little pages standing for their outputs; a click opens it to the steps'
/// cards or folds it. The pictures it read are a gallery under it ([`super::shots`]).
pub(super) fn steps(b: &mut B, run: &Run, r: RectF, m: &mut dyn Measure) {
    let c2 = b.text2();
    let st = b.ts(14.0, 400, c2);
    let text = if run.running || run.steps == 1 { run.text.clone() } else { w::done(&run.text) };
    // One step's line has nothing to stand for; pictures show whole below.
    let pages = if run.steps > 1 && !run.running && run.pictures.is_empty() { run.steps.min(2) } else { 0 };
    let tail = 6.0 + 12.0 + if run.failed > 0 { 40.0 } else { 0.0 } + pages as f32 * (PAGE.0 + 6.0) + 6.0;
    let mut x = r.x;
    if run.running {
        let c = b.theme.accent.agent_from;
        b.plate("steps-now", RectF::new(x + 2.0, r.y + r.h / 2.0 - 3.5, 7.0, 7.0), PlateStyle::fill(3.5, c, c));
        x += 16.0;
    }
    let text = m.ellipsize(&text, (r.x + r.w - x - tail).max(40.0), &st);
    let w = m.text_width(&text, &st);
    b.line(x, r.y, r.h, text, st);
    x += w + 6.0;
    let chevron = if run.open { Icon::ChevronDown } else { Icon::ChevronRight };
    b.icon(RectF::new(x, r.y + (r.h - 11.0) / 2.0, 11.0, 11.0), chevron, c2);
    x += 12.0;
    if run.failed > 0 {
        let red = b.theme.accent.danger;
        x += 8.0;
        b.icon(RectF::new(x, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0), Icon::Close, red);
        let label = run.failed.to_string();
        let cs = b.ts(12.5, 600, red);
        b.line(x + 15.0, r.y, r.h, label.clone(), cs);
        x += 15.0 + m.text_width(&label, &cs);
    }
    x += 6.0;
    for _ in 0..pages {
        page(b, RectF::new(x, r.y + (r.h - PAGE.1) / 2.0, PAGE.0, PAGE.1));
        x += PAGE.0 + 6.0;
    }
    b.hit(RectF::new(r.x, r.y, (x - r.x).min(r.w), r.h), BrainAction::Expand(run.key.clone()));
}

/// A page beside a folded run of steps (the mockup's `.thumbs i`).
const PAGE: (f32, f32) = (52.0, 30.0);

/// A step's output as a little page: a square and two lines, on a solid
/// tile lifted a little.
fn page(b: &mut B, r: RectF) {
    let drops = [(0.0, 0.0, 0.5, b.p.hair), (1.0, 2.0, 0.0, b.p.shadow_soft)];
    b.drops("steps-thumb", r, 6.0, &drops);
    let style = b.strong(6.0);
    b.plate("steps-thumb", r, style);
    let ink = b.p.track;
    for (x, y, w, h) in [(6.0, 7.0, 18.0, 16.0), (28.0, 8.0, 18.0, 2.0), (28.0, 13.0, 14.0, 2.0)] {
        b.plate("steps-thumb-ink", RectF::new(r.x + x, r.y + y, w, h), PlateStyle::fill(1.0, ink, ink));
    }
}

/// An approval card in `r`: how risky it is (the bar's colour, the
/// head's words), buttons while it waits — ⏎ and Esc named on the one the
/// keys answer — and the answer after.
pub(super) fn approval(
    b: &mut B,
    app: &BrainApp,
    (approval, seq): (&Approval, u64),
    lines: &[String],
    diff: Option<&diff::Shown>,
    r: RectF,
    m: &mut dyn Measure,
) {
    let active = app.waits(&approval.id, seq);
    let keys = active && app.waiting().is_some_and(|w| w.id == approval.id);
    let (risk, why) = risk(&approval.tool);
    let plan = approval.tool.plan().is_some();
    // A dispatcher's ask to archive (#1102): «В архив» or «Оставить», by a click.
    let archive = nova_brain::archive_ask::is(&approval.id);
    // An MCP server's yes-or-no: «Разрешить» or «Отклонить», by a click; nothing for the session.
    let asked = nova_brain::elicit::read(&approval.tool);
    let color = match risk {
        Risk::Low => b.theme.accent.agent_from,
        Risk::Root => b.theme.accent.warning,
        Risk::Danger => b.theme.accent.danger,
    };
    let card = r;
    if active {
        b.raised("approval", card, 16.0);
        if risk == Risk::Danger {
            let wash = color.with_alpha(if b.dark { 0.14 } else { 0.07 });
            b.plate("approval-danger", card, PlateStyle::fill(16.0, wash, wash));
        }
        b.plate("approval-bar", RectF::new(card.x + 1.0, card.y + 14.0, 3.0, card.h - 28.0), PlateStyle::fill(1.5, color, color));
    } else {
        b.frost("approval", card, 16.0);
    }
    let mut y = card.y + 16.0;
    let hs = b.ts(13.5, 600, b.text1());
    let head = match risk {
        _ if archive => w::archive_ask().to_string(),
        _ if asked.is_some() => w::server_asks(asked.as_ref().map_or("", |a| a.server)),
        _ if plan => w::plan_ready().to_string(),
        Risk::Low => w::allow_agent().to_string(),
        Risk::Root => w::allow_agent_why(why),
        Risk::Danger => w::danger(why),
    };
    let hs = if risk == Risk::Low { hs } else { nova_paint::TextStyle { color, ..hs } };
    b.line(card.x + 18.0, y, 22.0, head, hs);
    y += 22.0;
    let ms = if plan || asked.is_some() { b.ts(13.0, 400, b.text1()) } else { b.mono(12.5, b.text1()) };
    for l in lines {
        b.line(card.x + 18.0, y, g::CODE_LINE, l.clone(), ms);
        y += g::CODE_LINE;
    }
    if let (Some(shown), Tool::Edit { files, .. }) = (diff, &approval.tool) {
        y = diff::in_card(b, &approval.id, files, shown, RectF::new(card.x + 18.0, y, card.w - 36.0, 0.0), m);
    }
    if let Some(reason) = &approval.reason {
        let rs = b.ts(12.5, 400, b.text2());
        b.line(card.x + 18.0, y, 20.0, m.ellipsize(reason, card.w - 36.0, &rs), rs);
        y += 20.0;
    }
    y += 12.0;
    if active && (archive || asked.is_some()) {
        let (yes, no) = if archive { (w::to_archive(), w::keep()) } else { (crate::words::access::allow(), w::decline()) };
        let no = if keys { format!("{no}  Esc") } else { no.to_string() };
        let yes = Button::new(yes, Size::M).tint(Tint::Accent(b.theme.accent.chosen[1]));
        let x = card.x + 18.0 + b.button("approve", card.x + 18.0, y, yes, BrainAction::Answer(approval.id.clone(), Decision::Allow), m) + ROW_GAP;
        b.button("deny", x, y, Button::new(&no, Size::M), BrainAction::Answer(approval.id.clone(), Decision::Deny), m);
    } else if active {
        // The main choice on accent glass, then the others: buttons of size M.
        // ⏎ allows only what is safe to; a danger is allowed on red glass.
        let mut x = card.x + 18.0;
        let enter = keys && risk.enter_allows();
        let tint = if risk == Risk::Danger { color } else { b.theme.accent.chosen[1] };
        let [yes, session, no] = if plan { [w::accept_plan(), w::accept_free(), w::rework()] } else { [crate::words::access::allow(), crate::words::access::allow_session(), crate::words::access::deny()] };
        let (yes_key, no_key) = (format!("{yes}  ⏎"), format!("{no}  Esc"));
        let labels = [if enter { yes_key.as_str() } else { yes }, session, if keys { no_key.as_str() } else { no }];
        let (labels, size) = fitting(labels, [yes, session, no], card.w - 36.0, m);
        let allow = Button::new(labels[0], size).tint(Tint::Accent(tint));
        x += b.button("approve", x, y, allow, BrainAction::Answer(approval.id.clone(), Decision::Allow), m) + ROW_GAP;
        x += b.button("approve-session", x, y, Button::new(labels[1], size), BrainAction::Answer(approval.id.clone(), Decision::AllowSession), m) + ROW_GAP;
        b.button("deny", x, y, Button::new(labels[2], size), BrainAction::Answer(approval.id.clone(), Decision::Deny), m);
    } else {
        let (label, color) = match app.answer_of(&approval.id, seq) {
            Some(Decision::Deny) if archive => (w::kept(), b.text2()),
            Some(_) if archive => (w::archived(), b.theme.accent.success),
            Some(Decision::Allow) if plan => (w::plan_accepted(), b.theme.accent.success),
            Some(Decision::AllowSession) if plan => (w::plan_accepted_free(), b.theme.accent.success),
            Some(Decision::Deny) if plan => (w::plan_rework(), b.text2()),
            Some(Decision::Allow) => (w::allowed(), b.theme.accent.success),
            Some(Decision::AllowSession) => (w::allowed_session(), b.theme.accent.success),
            Some(Decision::Deny) => (w::denied(), b.theme.accent.danger),
            None if app.answered_elsewhere(&approval.id, seq) => (w::answered_in_claude(), b.text2()),
            None => (w::unanswered(), b.text2()),
        };
        let st = b.ts(13.0, 500, color);
        // Answered aloud in a talk: the words that did it ([`nova_brain::talk`]).
        let label = match (app.voiced(&approval.id, seq).map(str::trim), app.answer_of(&approval.id, seq)) {
            (Some(heard), Some(Decision::Deny)) => m.ellipsize(&w::declined_aloud(heard), card.w - 36.0, &st),
            (Some(heard), Some(_)) => m.ellipsize(&w::allowed_aloud(heard), card.w - 36.0, &st),
            _ => label.to_string(),
        };
        b.line(card.x + 18.0, y, 32.0, label, st);
    }
}

/// The approval's three buttons for a row `room` wide: as they are, else
/// without the keys' names (`bare`), else smaller (S fits in the row
/// of M the card keeps for them). A narrow window keeps every choice.
pub(in crate::ui) fn fitting<'a>(full: [&'a str; 3], bare: [&'a str; 3], room: f32, m: &mut dyn Measure) -> ([&'a str; 3], Size) {
    let width = |labels: &[&str; 3], size: Size, m: &mut dyn Measure| labels.iter().map(|l| Button::new(l, size).width(m)).sum::<f32>() + 2.0 * ROW_GAP;
    if width(&full, Size::M, m) <= room {
        (full, Size::M)
    } else if width(&bare, Size::M, m) <= room {
        (bare, Size::M)
    } else {
        (bare, Size::S)
    }
}

/// How a tool call ended (`done`, from its layout), at the right of its
/// card `r`: ✓, ✗, or the dot of a call still running.
pub(in crate::ui) fn status(b: &mut B, done: Option<bool>, r: RectF) {
    let sx = r.x + r.w - 26.0;
    match done {
        Some(true) => b.icon(RectF::new(sx, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), Icon::Check, b.theme.accent.success),
        Some(false) => b.icon(RectF::new(sx, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), Icon::Close, b.theme.accent.danger),
        None => {
            let c = b.theme.accent.agent_from;
            b.plate("tool-run", RectF::new(sx + 4.0, r.y + r.h / 2.0 - 4.0, 8.0, 8.0), PlateStyle::fill(4.0, c, c));
        }
    }
}

/// What a tool does, as the user reads it.
pub(in crate::ui) fn tool_text(tool: &Tool) -> String {
    match tool {
        Tool::Command { command, .. } => format!("$ {command}"),
        Tool::Edit { files, .. } if files.len() == 1 => {
            let f = &files[0];
            format!("{} {}  +{} −{}", diff::verb(f.kind), nova_paths::xdg::tilde(&f.path), f.added, f.removed)
        }
        Tool::Edit { path, .. } => crate::words::steps::edit(&nova_paths::xdg::tilde(path)),
        Tool::Read { path } => crate::words::steps::read(&nova_paths::xdg::tilde(path)),
        Tool::Search { query } => crate::words::steps::find(query),
        Tool::Web { query } => crate::words::steps::web(query),
        // A dispatcher's ask to archive: its tasks, a line each.
        Tool::Other { name, .. } if name == nova_brain::archive_ask::TOOL => {
            nova_brain::archive_ask::tasks(tool).iter().map(nova_brain::archive_ask::named).collect::<Vec<_>>().join("\n")
        }
        Tool::Other { name, .. } => name.clone(),
    }
}

fn tool_icon(tool: &Tool) -> (Icon, bool) {
    match tool {
        Tool::Command { .. } => (Icon::Terminal, true),
        Tool::Edit { .. } => (Icon::Edit, false),
        Tool::Read { .. } => (Icon::File, false),
        Tool::Search { .. } => (Icon::Search, false),
        Tool::Web { .. } => (Icon::Globe, false),
        Tool::Other { .. } => (Icon::Spark, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_read_as_what_they_do() {
        assert_eq!(tool_text(&Tool::Command { command: "ls".into(), cwd: None }), "$ ls");
        assert_eq!(tool_text(&Tool::Search { query: "fn main".into() }), "Найти «fn main»");
        assert_eq!(tool_icon(&Tool::Command { command: "ls".into(), cwd: None }), (Icon::Terminal, true));
    }

    #[test]
    fn a_step_opens_the_file_it_read_or_changed() {
        use nova_brain::markdown::Link;
        let read = |p: &str| opens(&Tool::Read { path: p.into() });
        assert_eq!(read("/tmp/shot.PNG"), Some(BrainAction::Open("/tmp/shot.PNG".into())), "a picture: «Разметка»");
        assert_eq!(read("/tmp/doc.pdf"), Some(BrainAction::Open("/tmp/doc.pdf".into())), "a PDF: its viewer");
        assert_eq!(read("src/main.rs"), Some(BrainAction::OpenLink(Link::Path { path: "src/main.rs".into(), line: Some(1) })), "the editor");
        let file = nova_brain::FileDiff::whole("/a.rs", nova_brain::ChangeKind::Add, "x\n", nova_agent::DIFF_LIMIT);
        let edit = Tool::Edit { path: "/a.rs".into(), diff: None, files: vec![file.clone(), file.clone()] };
        assert_eq!(opens(&edit), None, "several files: no one of them");
        let edit = Tool::Edit { path: "/a.rs".into(), diff: None, files: vec![file] };
        assert_eq!(opens(&edit), Some(BrainAction::OpenLink(Link::Path { path: "/a.rs".into(), line: Some(1) })));
        assert_eq!(opens(&Tool::Command { command: "ls".into(), cwd: None }), None);
    }

    struct Chars;
    impl Measure for Chars {
        fn text_width(&mut self, text: &str, _: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * 7.0
        }
    }

    #[test]
    fn approval_buttons_shed_their_keys_then_shrink_to_fit_a_narrow_card() {
        let full = ["Разрешить  ⏎", "Для этой команды", "Запретить  Esc"];
        let bare = [crate::words::access::allow(), crate::words::access::allow_session(), crate::words::access::deny()];
        let m = &mut Chars;
        let width = |l: &[&str; 3], s: Size, m: &mut Chars| l.iter().map(|l| Button::new(l, s).width(m)).sum::<f32>() + 2.0 * ROW_GAP;
        let (wide, mid) = (width(&full, Size::M, m), width(&bare, Size::M, m));
        assert_eq!(fitting(full, bare, wide, m), (full, Size::M));
        assert_eq!(fitting(full, bare, wide - 1.0, m), (bare, Size::M));
        assert_eq!(fitting(full, bare, mid - 1.0, m), (bare, Size::S));
        assert!(width(&bare, Size::S, m) < mid);
    }
}

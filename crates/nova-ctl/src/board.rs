// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl project board ID …`: a project's board
//! (`docs/system-brain/project-board.md`) by hand — its goal, the plan of
//! its works with where each stands, and the notes that stand — and the
//! same changes its dispatcher makes with its tools, for trying the board
//! without a model. It asks `nova-agentd` by the user's door, which lets
//! the user read and write any project's board.

use nova_agent::{
    board::{
        view::{Ask, NoteChange, PlanChange, Told, View, Work},
        Kind, Plan,
    },
    wire::{Message, Request},
};

pub const USAGE: &str = "       nova-ctl project board ID          the project's board: goal, works of the plan, standing notes
       nova-ctl project board ID goal TEXT...
       nova-ctl project board ID plan TITLE [--goal TEXT] [--done-when TEXT] [--owns PATH]... [--after WORK]...
                                          a new work of the plan
       nova-ctl project board ID change WORK [--title TEXT] [--goal TEXT] [--done-when TEXT] [--owns PATH]... [--after WORK]...
                                          change a work (`--after -`: nothing comes before it)
       nova-ctl project board ID drop WORK WHY...
       nova-ctl project board ID start WORK SESSION     the task SESSION does the work from now on
       nova-ctl project board ID note decision|contract|finding TEXT [--for WORK]... [--about PATH]...
       nova-ctl project board ID settle NOTE WHY...     take a note off the board";

pub fn run(project: &str, args: &[&str]) -> Result<(), String> {
    let ask = asked(args)?;
    let (mut client, _) = crate::connect()?;
    match crate::request(&mut client, Request::Board { project: Some(project.to_string()), ask })? {
        Message::Board { board, wrote } => {
            if !wrote.is_empty() {
                println!("wrote {wrote}");
            }
            print!("{}", shown(&board));
            Ok(())
        }
        Message::Error { message } => Err(message),
        other => Err(format!("unexpected reply: {other:?} (an older nova-agentd? restart it: nova-ctl agent restart)")),
    }
}

/// What `args` ask of the board.
fn asked(args: &[&str]) -> Result<Ask, String> {
    let words = |words: &[&str], what: &str| match words.join(" ").trim() {
        "" => Err(format!("{what} is missing")),
        text => Ok(text.to_string()),
    };
    Ok(match args {
        [] => Ask::Read,
        ["goal", text @ ..] => Ask::Plan(PlanChange { goal: Some(words(text, "the goal")?), ..PlanChange::default() }),
        ["plan", title, rest @ ..] => {
            let item = Plan { title: Some(title.to_string()), ..options(rest)? };
            Ask::Plan(PlanChange { item: Some(item), ..PlanChange::default() })
        }
        ["change", work, rest @ ..] => {
            let item = Plan { id: Some(work.to_string()), ..options(rest)? };
            if item == (Plan { id: item.id.clone(), ..Plan::default() }) {
                return Err(format!("say what to change in work {work}: --title, --goal, --done-when, --owns or --after"));
            }
            Ask::Plan(PlanChange { item: Some(item), ..PlanChange::default() })
        }
        ["drop", work, why @ ..] => Ask::Plan(PlanChange { drop: Some(work.to_string()), why: words(why, "why it is dropped")?, ..PlanChange::default() }),
        ["start", work, session] => {
            let id = session.trim_start_matches('#').parse().map_err(|_| format!("{session} is not a session's number"))?;
            Ask::Start { item: work.to_string(), id }
        }
        ["note", kind, text, rest @ ..] => {
            let kind = Kind::named(kind).ok_or_else(|| format!("a note is a decision, a contract or a finding, not {kind}"))?;
            let mut note = NoteChange { kind, text: text.to_string(), ..NoteChange::default() };
            let mut rest = rest.iter();
            while let Some(&option) = rest.next() {
                let value = rest.next().ok_or_else(|| format!("{option} needs a value"))?.to_string();
                match option {
                    "--for" => note.for_items.push(value),
                    "--about" => note.about.push(value),
                    other => return Err(format!("unknown option {other}")),
                }
            }
            Ask::Note(note)
        }
        ["settle", note, why @ ..] => {
            let id = note.trim_start_matches('#').parse().map_err(|_| format!("{note} is not a note's number"))?;
            Ask::Settle { id, why: words(why, "why the note stands no more")?, kept: None }
        }
        _ => return Err(USAGE.trim_start().to_string()),
    })
}

/// A work's options: what is given, the rest left as it is.
fn options(args: &[&str]) -> Result<Plan, String> {
    let mut plan = Plan::default();
    let mut args = args.iter();
    while let Some(&option) = args.next() {
        let value = args.next().ok_or_else(|| format!("{option} needs a value"))?.to_string();
        match option {
            "--title" => plan.title = Some(value),
            "--goal" => plan.goal = Some(value),
            "--done-when" => plan.done_when = Some(value),
            "--owns" => plan.owns.get_or_insert_default().push(value),
            // `-`: an empty list said, so that nothing comes before the work.
            "--after" => plan.after.get_or_insert_default().extend(Some(value).filter(|v| v != "-")),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(plan)
}

/// The board as it is printed.
fn shown(view: &View) -> String {
    let mut out = vec![format!("{} ({}), revision {}", view.name, view.project, view.revision)];
    out.push(format!("goal   {}", if view.goal.is_empty() { "not written yet" } else { view.goal.as_str() }));
    if view.works.is_empty() {
        out.push("works  none planned".into());
    }
    out.extend(view.works.iter().flat_map(work));
    match view.notes.is_empty() {
        true => out.push("notes  none stand".into()),
        false => out.extend(view.notes.iter().flat_map(note)),
    }
    if view.earlier > 0 {
        out.push(format!("       {} settled notes and ended works of earlier are no longer kept", view.earlier));
    }
    out.join("\n") + "\n"
}

const HIDDEN: &str = "(hidden: written on another model server)";

/// A work in a line, and what is known of it under it.
fn work(w: &Work) -> Vec<String> {
    let item = &w.item;
    let title = if w.hidden { HIDDEN } else { item.title.as_str() };
    let mut head = vec![w.stand.english().to_string()];
    head.extend(item.session.map(|s| format!("task {s}")));
    head.extend(Some(w.branch.clone()).filter(|b| !b.is_empty()));
    let mut lines = vec![format!("{:<6} {title} — {}", item.id, head.join(" · "))];
    let mut more = Vec::new();
    for (name, value) in [("goal", &item.goal), ("reached when", &item.done_when), ("folder", &w.folder)] {
        if !value.is_empty() {
            more.push(format!("{name}: {value}"));
        }
    }
    for (name, list) in [("owns", &item.owns), ("after", &item.after)] {
        if !list.is_empty() {
            more.push(format!("{name}: {}", list.join(", ")));
        }
    }
    if let Some(why) = item.end.as_ref().map(|e| &e.why).filter(|why| !why.is_empty()) {
        more.push(format!("why: {why}"));
    }
    lines.extend(more.into_iter().map(|line| format!("       {line}")));
    lines
}

/// A standing note: who wrote it and for what, then its text.
fn note(told: &Told) -> Vec<String> {
    let n = &told.note;
    let mut head = vec![n.kind.word().to_string(), n.author.session.map_or("the user".to_string(), |s| format!("task {s}"))];
    if !n.for_items.is_empty() {
        head.push(format!("for {}", n.for_items.join(", ")));
    }
    if !n.about.is_empty() {
        head.push(format!("about {}", n.about.join(", ")));
    }
    let text = if told.hidden { HIDDEN.to_string() } else { format!("«{}»", n.text) };
    vec![format!("{:<6} {}", format!("#{}", n.id), head.join(" · ")), format!("       {text}")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::board::{
        digest::{Place, Reader},
        stand::Facts,
        Author, Board,
    };

    #[test]
    fn the_words_of_a_command_become_what_is_asked_of_the_board() {
        let list = |l: &[&str]| Some(l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(asked(&[]), Ok(Ask::Read));
        assert_eq!(asked(&["goal", "Быстрый", "сайт"]), Ok(Ask::Plan(PlanChange { goal: Some("Быстрый сайт".into()), ..PlanChange::default() })));
        let new = Plan { title: Some("клиент".into()), goal: Some("читает API".into()), owns: list(&["web", "docs"]), after: list(&["w1"]), ..Plan::default() };
        let planned = asked(&["plan", "клиент", "--goal", "читает API", "--owns", "web", "--owns", "docs", "--after", "w1"]);
        assert_eq!(planned, Ok(Ask::Plan(PlanChange { item: Some(new), ..PlanChange::default() })));
        let first = Plan { id: Some("w2".into()), after: Some(vec![]), ..Plan::default() };
        assert_eq!(asked(&["change", "w2", "--after", "-"]), Ok(Ask::Plan(PlanChange { item: Some(first), ..PlanChange::default() })), "an empty list is said");
        assert!(asked(&["change", "w2"]).unwrap_err().contains("say what to change in work w2"));
        let dropped = PlanChange { drop: Some("w2".into()), why: "не нужно".into(), ..PlanChange::default() };
        assert_eq!(asked(&["drop", "w2", "не", "нужно"]), Ok(Ask::Plan(dropped)));
        assert!(asked(&["drop", "w2"]).unwrap_err().contains("why it is dropped"));
        assert_eq!(asked(&["start", "w2", "#14"]), Ok(Ask::Start { item: "w2".into(), id: 14 }));
        let note = NoteChange { kind: Kind::Finding, text: "тест падает".into(), about: vec!["web".into()], for_items: vec!["w2".into()] };
        assert_eq!(asked(&["note", "finding", "тест падает", "--for", "w2", "--about", "web"]), Ok(Ask::Note(note)));
        assert!(asked(&["note", "idea", "x"]).unwrap_err().contains("not idea"));
        assert_eq!(asked(&["settle", "#3", "учтено"]), Ok(Ask::Settle { id: 3, why: "учтено".into(), kept: None }));
        assert!(asked(&["plan", "клиент", "--colour", "red"]).unwrap_err().contains("unknown option --colour"));
        assert!(asked(&["nothing"]).unwrap_err().starts_with("nova-ctl project board ID"));
    }

    #[test]
    fn the_board_is_printed_with_every_work_where_it_stands_and_the_notes() {
        let mut b = Board::of("p1");
        b.set_goal("Сайт открывается за секунду").unwrap();
        b.plan(Plan { title: Some("контракт".into()), owns: Some(vec!["docs".into()]), ..Plan::default() }, Author::default(), 1).unwrap();
        b.plan(Plan { title: Some("клиент".into()), goal: Some("читает API".into()), after: Some(vec!["w1".into()]), ..Plan::default() }, Author::default(), 2).unwrap();
        b.start("w1", 5).unwrap();
        b.note(Kind::Contract, "ответ — JSON", &[], &["w2".into()], Author { session: Some(5), profile: None }, 3).unwrap();
        let facts = |s: u64| (s == 5).then_some(Facts { at_work: true, ..Facts::default() });
        let place = |s: u64| Some(Place { branch: format!("nova/s{s}"), folder: "/p/site".into() });
        let seen = View::of(&b, "Сайт", Reader { session: None, profile: None }, &facts, &place);
        let said = shown(&seen);
        let want = format!(
            "Сайт (p1), revision {}\n\
             goal   Сайт открывается за секунду\n\
             w1     контракт — at work · task 5 · nova/s5\n       folder: /p/site\n       owns: docs\n\
             w2     клиент — planned, waits for the works before it to be reached or dropped\n       goal: читает API\n       after: w1\n\
             #1     contract · task 5 · for w2\n       «ответ — JSON»\n",
            seen.revision
        );
        assert_eq!(said, want);
        let empty = shown(&View { name: "Пусто".into(), project: "p2".into(), ..View::default() });
        assert_eq!(empty, "Пусто (p2), revision 0\ngoal   not written yet\nworks  none planned\nnotes  none stand\n");
    }
}

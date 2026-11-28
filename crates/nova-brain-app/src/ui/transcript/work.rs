// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's work folded out of the conversation: each run of it between two things said to the user — steps,
//! thoughts, what the service told a dispatcher of its tasks, another session's message (`nova_agent::inner`) — is
//! one quiet line «Ход работы · 3 обновления задач · 2 шага» that opens on a click to the rows it holds, as they
//! show whole. The pictures in it stay in sight under the folded line. «Ход работы: Целиком» in the Помощник's
//! «Внешний вид» shows every run whole, as before.

use super::shots::{self, Tile};
use super::steps;
use crate::words::steps as w;
use super::super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{inner::{self, Part, Tally}, Entry, Event, Item, Tool};
use nova_paint::{Icon, PlateStyle};
use std::collections::{HashMap, HashSet};

/// Where an entry stands in a run of the work.
#[derive(Debug, Clone, PartialEq, Hash)]
pub(super) enum Fold {
    /// The run's first entry: its line, then its own rows while the run is open.
    Head(Work),
    /// A later entry of the run: its rows only while the run is open.
    Member { open: bool },
}

/// A run of the work as its line shows it.
#[derive(Debug, Clone, PartialEq, Hash)]
pub(super) struct Work {
    /// What opens it in `BrainApp::expanded`: by its first entry, which later entries joining it do not change.
    pub key: String,
    pub open: bool,
    pub tally: Tally,
    /// The one step's words when the run is one step and nothing else.
    pub only: Option<String>,
    /// The pictures it holds: a subtask's shots in an update, pictures a step read.
    pub tiles: Vec<Tile>,
    /// Past its last entry, for the rail beside it open.
    pub end: usize,
}

/// The key of the run that begins at entry `seq`.
pub(super) fn key(seq: u64) -> String {
    format!("work:{seq}")
}

/// The runs of the work in `entries` by their entries; `whole`: none folded («Целиком»).
pub(super) fn folds(entries: &[Entry], expanded: &HashSet<String>, whole: bool) -> HashMap<usize, Fold> {
    let mut out = HashMap::new();
    if whole {
        return out;
    }
    // How the steps ended, read once for every run: per run it was the whole journal each time (#2093).
    let ends = inner::ends(entries);
    for run in inner::runs(entries) {
        let key = key(entries[run.start].seq);
        let open = expanded.contains(&key);
        let tally = Tally::of(entries, run.clone(), |id| ends.get(id).copied());
        let work: Vec<&Entry> = entries[run.clone()].iter().filter(|e| inner::part(&e.item) == Part::Work).collect();
        let only = match work.as_slice() {
            [Entry { item: Item::Agent { event: Event::ToolStarted { tool, .. } }, .. }] => Some(steps::label(tool)),
            _ => None,
        };
        let tiles = work.iter().flat_map(|e| pictures(&e.item)).collect();
        for i in run.clone().skip(1) {
            out.insert(i, Fold::Member { open });
        }
        out.insert(run.start, Fold::Head(Work { key, open, tally, only, tiles, end: run.end }));
    }
    out
}

/// The pictures an entry of the work holds: a subtask's shots named in an update, under their line's head; a
/// picture a step read, under its file's name.
fn pictures(item: &Item) -> Vec<Tile> {
    match item {
        Item::User { text, .. } => super::rows::updates_lines(text)
            .flat_map(|line| {
                let (line, paths) = shots::pictures_in(line);
                let head = line.split(": ").next().unwrap_or("").to_string();
                paths.into_iter().map(move |path| Tile { path, caption: head.clone() })
            })
            .collect(),
        Item::Agent { event: Event::ToolStarted { tool: Tool::Read { path }, .. } }
            if nova_brain::attach::Kind::of(std::path::Path::new(path)) == nova_brain::attach::Kind::Image =>
        {
            let caption = std::path::Path::new(path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
            vec![Tile { path: path.clone(), caption }]
        }
        _ => Vec::new(),
    }
}

/// What the line says after «Ход работы»: the one step, or how many of each.
pub(super) fn label(work: &Work) -> String {
    let t = &work.tally;
    let mut parts = vec![w::work().to_string()];
    match &work.only {
        Some(step) => parts.push(step.clone()),
        None => {
            for (n, forms) in [(t.relayed, &w::RELAYED), (t.updates, &w::UPDATES), (t.messages, &w::MESSAGES), (t.steps, &w::STEPS), (t.notes, &w::NOTES)] {
                if n > 0 {
                    parts.push(forms.count(n));
                }
            }
            if parts.len() == 1 && t.thoughts > 0 {
                parts.push(w::thoughts().to_string());
            }
        }
    }
    parts.join(" · ")
}

/// The line's height and the rail's distance left of the text.
pub(super) const LINE: f32 = 28.0;
const RAIL: f32 = 14.0;

/// The folded or open line in `r`: dots, its words, how many steps failed, ▸ or ▾; a click opens or folds it.
pub(super) fn line(b: &mut B, work: &Work, r: RectF, m: &mut dyn Measure) {
    let c = b.text2();
    b.icon(RectF::new(r.x, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), Icon::More, c);
    let st = b.ts(12.5, 400, c);
    let room = (r.w - 22.0 - 80.0).max(40.0);
    let text = m.ellipsize(&label(work), room, &st);
    let mut x = r.x + 22.0;
    let tw = m.text_width(&text, &st);
    b.line(x, r.y, r.h, text, st);
    x += tw;
    if work.tally.failed > 0 {
        let red = b.theme.accent.danger;
        let cs = b.ts(12.5, 500, red);
        let failed = format!(" · {} ✗", work.tally.failed);
        b.line(x, r.y, r.h, failed.clone(), cs);
        x += m.text_width(&failed, &cs);
    }
    x += 6.0;
    let chevron = if work.open { Icon::ChevronDown } else { Icon::ChevronRight };
    b.icon(RectF::new(x, r.y + (r.h - 11.0) / 2.0, 11.0, 11.0), chevron, c);
    x += 11.0 + 6.0;
    b.hit(RectF::new(r.x - 4.0, r.y, (x - r.x + 4.0).min(r.w), r.h), BrainAction::Expand(work.key.clone()));
}

/// The rail beside an open run's rows, `from`..`to` down the view.
pub(super) fn rail(b: &mut B, x: f32, from: f32, to: f32) {
    let c = b.text2().with_alpha(0.25);
    b.plate("work-rail", RectF::new(x - RAIL, from, 1.0, (to - from).max(0.0)), PlateStyle::fill(0.5, c, c));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(items: Vec<Item>) -> Vec<Entry> {
        items.into_iter().enumerate().map(|(i, item)| Entry { seq: i as u64 + 10, at: 0, item }).collect()
    }
    fn tool(id: &str, name: &str) -> Item {
        let tool = Tool::Other { name: name.into(), input: serde_json::json!({ "task": "тесты NovaOS" }) };
        Item::Agent { event: Event::ToolStarted { id: id.into(), tool } }
    }
    fn text(t: &str) -> Item {
        Item::Agent { event: Event::Text { id: "m".into(), delta: t.into() } }
    }

    #[test]
    fn a_run_is_keyed_by_its_first_entry_and_opens_by_it() {
        let e = entries(vec![Item::user("начни"), tool("a", "dispatch · start_task"), text("Поставила.")]);
        let folds = folds(&e, &HashSet::new(), false);
        let Some(Fold::Head(work)) = folds.get(&1) else { panic!("{folds:?}") };
        assert_eq!((work.key.as_str(), work.open, work.end), ("work:11", false, 2));
        assert_eq!(label(work), "Ход работы · Поставить задачу «тесты NovaOS»", "one step is named by its words");
        let open = super::folds(&e, &HashSet::from([key(11)]), false);
        assert!(matches!(open.get(&1), Some(Fold::Head(Work { open: true, .. }))));
        assert!(super::folds(&e, &HashSet::new(), true).is_empty(), "«Целиком» folds nothing");
    }

    #[test]
    fn a_line_counts_what_its_run_holds() {
        let updates = |t: &str| Item::said_by(nova_brain::UPDATES, format!("[обновления задач]\n{t}"));
        let e = entries(vec![
            updates("Задача 2: план 1/5"), text("[молчу]"),
            updates("Задача 3: готово ~/shots/a.png"), tool("a", "dispatch · check_back"), tool("b", "dispatch · close_task"),
            Item::Agent { event: Event::ToolFinished { id: "b".into(), ok: false, output: "no".into() } },
            updates("Обход задач"),
        ]);
        let folds = folds(&e, &HashSet::new(), false);
        let Some(Fold::Head(work)) = folds.get(&0) else { panic!("{folds:?}") };
        assert_eq!(label(work), "Ход работы · 3 обновления задач · 2 шага");
        assert_eq!(work.tally.failed, 1);
        assert_eq!(folds.values().filter(|f| matches!(f, Fold::Member { open: false })).count(), 6, "the silence inside folds too");
        let thoughts = entries(vec![Item::Agent { event: Event::Thinking { id: "t".into(), delta: "хм".into() } }]);
        let Some(Fold::Head(work)) = super::folds(&thoughts, &HashSet::new(), false).remove(&0) else { panic!() };
        assert_eq!(label(&work), "Ход работы · размышления");
    }
}

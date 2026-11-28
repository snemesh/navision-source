// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The transcript's rows kept from frame to frame: an entry is laid out
//! again only when its stamp changed ([`super::rows::Pass::stamp`]: a streamed piece
//! joined it, its answer was laid out anew, the tool result or the plan it
//! shows came, a diff of it was opened) or when the rows before it went
//! from none to some; the session, the width, the styles or the fonts
//! changing lay out everything. A frame only places the rows it shows.

use super::rows::{self, Placed, Row};
use crate::select::Line;
use crate::ui::{md, wrap::Wraps, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{BrainApp, Event, Item, PlanItem};
use std::sync::Arc;

/// What every row depends on: another value lays the transcript out anew.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    session: Option<u64>,
    width: f32,
    styles: u64,
    /// A sample text measured: other fonts or hinting measure otherwise.
    fonts: f32,
}

/// The rows of one journal entry and what they were laid out from.
struct Block {
    seq: u64,
    stamp: u64,
    rows: Vec<Placed>,
    /// Its top from the transcript's top, and its height.
    top: f32,
    h: f32,
}

/// The laid-out transcript of the shown session, kept by the window.
#[derive(Default)]
pub struct TranscriptRows {
    key: Option<Key>,
    pub(crate) appearance: super::appearance::Appearance,
    blocks: Vec<Block>,
    /// The lines of text of every row, for the selection, from the top
    /// and the text's left.
    lines: Arc<[Line]>,
    /// The last turn's plan and where its card ends (from the top), unless
    /// a later message started another turn.
    plan: Option<(Vec<PlanItem>, f32)>,
    wraps: Wraps,
    /// Entries laid out so far, for the tests.
    laid: usize,
    /// How the last frame drew the rows, if it did: the body's prims they
    /// are, the view they show through, the most they scroll.
    pub(in crate::ui) scrolled: Option<((u32, u32), RectF, f32)>,
    /// The last frame drew the live line («Думает… 12 с»), which moves on
    /// each second: the window asks for a frame then only while it does
    /// (#1138; a permission's card, another page or the line scrolled away
    /// tick for no one).
    pub(in crate::ui) ticking: bool,
    /// The reaction bar over the text selected in an answer, as it appears
    /// ([`crate::ui::react`]): kept with the rows it stands over.
    pub(crate) react: crate::ui::react::Bar,
    /// Beside each open run of the agent's work, from under its line to its
    /// end, from the top ([`super::work`]).
    rails: Vec<(f32, f32)>,
}

impl TranscriptRows {
    /// How the frame drew the rows ([`Self::scrolled`]), once: the window
    /// tells its viewer (`Hint::Scroll`).
    pub fn take_scrolled(&mut self) -> Option<((u32, u32), RectF, f32)> {
        self.scrolled.take()
    }

    /// A frame begins: nothing of it ticks until it draws the live line.
    pub fn new_frame(&mut self) {
        self.ticking = false;
    }

    /// The last frame drew something that changes each second.
    pub fn ticking(&self) -> bool {
        self.ticking
    }

    /// Bring the rows up to date with `app`'s transcript, `width` wide.
    pub(in crate::ui) fn update(&mut self, b: &mut B, app: &BrainApp, width: f32, m: &mut dyn Measure) {
        let pass = rows::Pass::of(b, app, width);
        let key = Key { session: app.current, width, styles: pass.styles(), fonts: m.text_width("Mw Шщ 0", &pass.text) };
        if self.key != Some(key) {
            self.key = Some(key);
            self.blocks.clear();
        }
        self.wraps.next_pass(key.fonts);
        // What this frame lays out stays laid out through it (#1137).
        if let Some(rich) = b.rich.as_deref_mut() {
            rich.next_pass();
        }
        let entries = &app.transcript;
        let mut changed = self.blocks.len() != entries.len();
        self.blocks.truncate(entries.len());
        let (mut top, mut after) = (0.0, false);
        for (i, e) in entries.iter().enumerate() {
            // An answer is laid out by the window's store, which keeps it
            // while its text, width and look stay: the same layout, the same
            // rows. The dispatcher keeping silent («[молчу]», whole or on its way) shows nothing.
            let laid = match &e.item {
                Item::Agent { event: Event::Text { delta, .. } } if nova_brain::inner::silent_so_far(delta) => None,
                Item::Agent { event: Event::Text { delta, .. } } => Some(rows::answer(b, app, &pass.look, e.seq, delta, width, m)),
                // The voice's answer, in the chat it talked about.
                Item::Voice { text, answer: true } => Some(rows::answer(b, app, &pass.look, e.seq, text, width, m)),
                _ => None,
            };
            if let Some(laid) = &laid { self.appearance.observe(e.seq, laid); }
            let stamp = pass.stamp(i, e, after, laid.as_ref());
            if !self.blocks.get(i).is_some_and(|b| b.seq == e.seq && b.stamp == stamp) {
                self.laid += 1;
                let rows = rows::entry(&pass, &mut self.wraps, i, e, after, laid, m);
                let block = Block { seq: e.seq, stamp, h: rows.iter().map(|r| r.h).sum(), rows, top: 0.0 };
                if i < self.blocks.len() {
                    self.blocks[i] = block;
                } else {
                    self.blocks.push(block);
                }
                changed = true;
            }
            let b = &mut self.blocks[i];
            b.top = top;
            top += b.h;
            after |= !b.rows.is_empty();
        }
        self.rails = rails(&pass, &self.blocks);
        if changed {
            let mut lines = Vec::new();
            for (y, p) in self.blocks.iter().flat_map(|b| rows_from(b, b.top)) {
                selectable(&p.row, y, p.h, &mut lines);
            }
            self.lines = lines.into();
            self.plan = None;
            for (y, p) in self.blocks.iter().flat_map(|b| rows_from(b, b.top)) {
                match &p.row {
                    Row::Plan { items } => self.plan = Some((items.clone(), y + p.h)),
                    // A new turn: an earlier turn's plan is not pinned.
                    Row::Bubble { .. } => self.plan = None,
                    _ => {}
                }
            }
        }
    }

    /// The height of all the rows.
    pub(super) fn height(&self) -> f32 {
        self.blocks.last().map_or(0.0, |b| b.top + b.h)
    }

    /// The lines of text, from the transcript's top and the text's left.
    pub(super) fn lines(&self) -> Arc<[Line]> {
        self.lines.clone()
    }

    /// The rails beside the open runs of the work, from the top.
    pub(super) fn rails(&self) -> &[(f32, f32)] {
        &self.rails
    }

    /// The last turn's plan and where its card ends, from the top.
    pub(super) fn plan(&self) -> Option<&(Vec<PlanItem>, f32)> {
        self.plan.as_ref()
    }

    /// The rows that reach into `from..to` (from the transcript's top) with
    /// their tops; whole entries, so the first and last may stick out.
    pub(super) fn visible(&self, from: f32, to: f32) -> impl Iterator<Item = (f32, &Placed)> {
        let first = self.blocks.partition_point(|b| b.top + b.h < from);
        self.blocks[first..].iter().take_while(move |b| b.top <= to).flat_map(|b| rows_from(b, b.top))
    }

    #[cfg(test)]
    pub(super) fn rows(&self) -> impl Iterator<Item = &Row> {
        self.blocks.iter().flat_map(|b| b.rows.iter().map(|p| &p.row))
    }

    #[cfg(test)]
    pub(super) fn into_rows(self) -> Vec<Row> {
        self.blocks.into_iter().flat_map(|b| b.rows.into_iter().map(|p| p.row)).collect()
    }

    #[cfg(test)]
    pub(super) fn laid(&self) -> usize {
        self.laid
    }

    #[cfg(test)]
    pub(super) fn wrapped(&self) -> usize {
        self.wraps.wrapped
    }
}

/// Where the rails of the open runs of the work run: from under the run's
/// line (its first rows: the gap over it and the line) to its last entry's end.
fn rails(pass: &rows::Pass, blocks: &[Block]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = pass
        .folds
        .iter()
        .filter_map(|(&i, f)| match f {
            super::work::Fold::Head(w) if w.open => {
                let (head, last) = (blocks.get(i)?, blocks.get(w.end.checked_sub(1)?)?);
                let line: f32 = head.rows.iter().take(2).map(|r| r.h).sum();
                Some((head.top + line, last.top + last.h))
            }
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The rows of `b` with their tops, the first at `top`.
fn rows_from(b: &Block, top: f32) -> impl Iterator<Item = (f32, &Placed)> {
    b.rows.iter().scan(top, |y, p| {
        let at = *y;
        *y += p.h;
        Some((at, p))
    })
}

/// The lines of text a row draws at `y`, as the selection sees them: from
/// the left of the text.
pub(super) fn selectable(row: &Row, y: f32, h: f32, out: &mut Vec<Line>) {
    match row {
        Row::Bubble { lines, style, x, .. } => {
            for (k, (text, key, join)) in lines.iter().enumerate() {
                let line = super::rows::bubble_line(style);
                let top = y + super::rows::BUBBLE_Y + k as f32 * line;
                out.push(Line::plain(*key, (*x, top, line), text.clone(), *style, *join));
            }
        }
        Row::Note { text, style, key, join } => out.push(Line::plain(*key, (0.0, y, h), text.clone(), *style, *join)),
        Row::Update { text, style, key, join } => out.push(Line::plain(*key, (super::rows::UPDATE_INDENT, y, h), text.clone(), *style, *join)),
        Row::SubSaid { text, style, key, join } | Row::Thinking { text, style, key, join } => {
            out.push(Line::plain(*key, (super::agents::INDENT, y, h), text.clone(), *style, *join))
        }
        Row::Md { laid, i } => {
            if let Some((_, row)) = laid.rows.get(*i) {
                md::selectable(row, 0.0, y, h, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Rich;
    use nova_brain::{Autonomy, Entry, NewChat, Provider, Tool};
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/home/dev".into(), profile: None };
        let mut app = BrainApp::new("/nonexistent/nova-brain-layout-test.sock".into(), chat, Arc::new(|| {}));
        app.current = Some(1);
        for i in 0..20u64 {
            app.transcript.push(Entry { seq: 2 * i + 1, at: 0, item: Item::user(format!("вопрос {i}, довольно длинный, чтобы перенестись")) });
            let delta = format!("Ответ {i}: длинный абзац текста, который переносится\n- пункт\n```\ncode line {i}\n```");
            app.transcript.push(Entry { seq: 2 * i + 2, at: 0, item: Item::Agent { event: Event::Text { id: format!("t{i}"), delta } } });
        }
        app
    }

    /// The window's store and rows, laid out as a frame does, the agent's work whole: what these tests pin
    /// is how entries lay out, not how the work folds (`super::work`).
    struct Rig {
        rich: Rich,
        rows: TranscriptRows,
    }

    impl Rig {
        fn new() -> Self {
            Self { rich: Rich::new(Arc::new(|| {})), rows: TranscriptRows::default() }
        }

        fn update(&mut self, app: &BrainApp, mode: Mode, width: f32) {
            let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
            let (mut out, mut hits) = (Vec::new(), Vec::new());
            let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(mode), theme: &theme, dark: mode == Mode::Dark, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: Some(&mut self.rich), hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: crate::ui::read::Read { whole: true, ..Default::default() } };
            self.rows.update(&mut b, app, width, &mut Mono);
        }
    }

    /// The text of every line, to compare layouts.
    fn texts(rows: &TranscriptRows) -> Vec<(f32, String)> {
        rows.lines().iter().map(|l| (l.y, l.text.to_string())).collect()
    }

    #[test]
    fn nothing_changed_nothing_is_laid_out_or_wrapped() {
        let (a, mut r) = (app(), Rig::new());
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), a.transcript.len());
        let (wrapped, lines) = (r.rows.wrapped(), r.rows.lines());
        assert!(wrapped > 0);
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), a.transcript.len(), "no entry laid out again");
        assert_eq!(r.rows.wrapped(), wrapped, "no paragraph wrapped again");
        assert!(Arc::ptr_eq(&lines, &r.rows.lines()), "the same lines for the selection");
    }

    #[test]
    fn a_streamed_piece_lays_out_only_the_last_entry() {
        let (mut a, mut r) = (app(), Rig::new());
        r.update(&a, Mode::Light, 300.0);
        let laid = r.rows.laid();
        a.transcript.last_mut().unwrap().item.extend("\nИ ещё одна строка ответа");
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), laid + 1);
        let mut fresh = Rig::new();
        fresh.update(&a, Mode::Light, 300.0);
        assert_eq!(texts(&r.rows), texts(&fresh.rows), "as if laid out from scratch");
        assert_eq!(r.rows.height(), fresh.rows.height());
        // A new entry: only it.
        a.transcript.push(Entry { seq: 99, at: 0, item: Item::user("ещё") });
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), laid + 2);
        // The journal trimmed back after a lost connection: nothing to lay out.
        a.transcript.retain(|e| e.seq <= 10);
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), laid + 2);
        let mut fresh = Rig::new();
        fresh.update(&a, Mode::Light, 300.0);
        assert_eq!(texts(&r.rows), texts(&fresh.rows));
    }

    #[test]
    fn the_width_the_theme_or_the_session_lay_out_everything() {
        let (mut a, mut r) = (app(), Rig::new());
        let n = a.transcript.len();
        r.update(&a, Mode::Light, 300.0);
        r.update(&a, Mode::Light, 280.0);
        assert_eq!(r.rows.laid(), 2 * n);
        r.update(&a, Mode::Dark, 280.0);
        assert_eq!(r.rows.laid(), 3 * n, "the text takes the dark theme's colours");
        a.current = Some(2);
        r.update(&a, Mode::Dark, 280.0);
        assert_eq!(r.rows.laid(), 4 * n);
    }

    /// A skill an agent put in place past «Настроить» is said in its chat,
    /// with the check's verdict and its worst finding.
    #[test]
    fn an_install_past_the_window_is_said() {
        let (mut a, mut r) = (app(), Rig::new());
        let installed = nova_brain::Installed {
            kind: "skill".into(),
            name: "pdf".into(),
            path: "/home/u/.claude/skills/pdf".into(),
            verdict: "danger".into(),
            findings: vec!["run.sh:3 — runs what it downloads".into()],
        };
        a.transcript.push(Entry { seq: 99, at: 0, item: Item::Agent { event: nova_brain::Event::Installed(installed) } });
        r.update(&a, Mode::Light, 900.0);
        let said: Vec<String> = texts(&r.rows).into_iter().map(|(_, t)| t).collect();
        assert!(said.iter().any(|t| t.contains("«pdf» в обход «Настроить»") && t.contains("опасно")), "{said:?}");
        assert!(said.iter().any(|t| t.contains("run.sh:3")), "{said:?}");
    }

    #[test]
    fn a_tool_result_lays_out_its_call_again() {
        let (mut a, mut r) = (app(), Rig::new());
        let tool = Tool::Command { command: "ls".into(), cwd: None };
        a.transcript.push(Entry { seq: 50, at: 0, item: Item::Agent { event: Event::ToolStarted { id: "c1".into(), tool } } });
        a.transcript.push(Entry { seq: 51, at: 0, item: Item::Agent { event: Event::Text { id: "t".into(), delta: "Смотрю".into() } } });
        r.update(&a, Mode::Light, 300.0);
        let folded = |rows: &TranscriptRows| rows.rows().find_map(|r| if let Row::Steps { run } = r { Some(run.running) } else { None });
        assert_eq!(folded(&r.rows), Some(true), "a run of one step, folded, still running");
        // Opened, the run shows the call's card.
        a.expanded.insert("steps:c1".into());
        r.update(&a, Mode::Light, 300.0);
        let done = |rows: &TranscriptRows| rows.rows().find_map(|r| if let Row::Tool { done, .. } = r { Some(*done) } else { None });
        assert_eq!(done(&r.rows), Some(None), "still running");
        let laid = r.rows.laid();
        a.transcript.push(Entry { seq: 52, at: 0, item: Item::Agent { event: Event::ToolFinished { id: "c1".into(), ok: true, output: "a\nb".into() } } });
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), laid + 2, "the call and the result's own entry");
        assert_eq!(done(&r.rows), Some(Some(true)));
        let output: Vec<(&str, &str)> = r.rows.rows().filter_map(|r| if let Row::Output { key, text } = r { Some((key.as_str(), text.as_str())) } else { None }).collect();
        assert_eq!(output, [("c1:0", "a"), ("c1:1", "b")], "each line its own key: a node of the tree each");
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), laid + 2);
    }

    #[test]
    fn a_plan_lays_out_its_turns_message_again_and_is_pinned() {
        let (mut a, mut r) = (app(), Rig::new());
        r.update(&a, Mode::Light, 300.0);
        assert!(r.rows.plan().is_none());
        let laid = r.rows.laid();
        let items = vec![PlanItem { text: "Собрать".into(), status: Default::default() }];
        a.transcript.push(Entry { seq: 60, at: 0, item: Item::Agent { event: Event::Plan { items } } });
        r.update(&a, Mode::Light, 300.0);
        assert_eq!(r.rows.laid(), laid + 2, "the plan's entry and the message of its turn");
        let (items, bottom) = r.rows.plan().expect("the last turn's plan");
        assert_eq!(items[0].text, "Собрать");
        assert!(*bottom > 0.0 && *bottom < r.rows.height());
        a.transcript.push(Entry { seq: 61, at: 0, item: Item::user("дальше") });
        r.update(&a, Mode::Light, 300.0);
        assert!(r.rows.plan().is_none(), "a new turn has no plan yet");
    }

    /// «Проверю, почему в рев» stayed in the chat after Codex gave the
    /// message up (#1684): taken back, its laid-out rows go too.
    #[test]
    fn a_message_taken_back_leaves_the_chat() {
        let (mut a, mut r) = (app(), Rig::new());
        a.transcript.push(Entry { seq: 100, at: 0, item: Item::Agent { event: Event::Text { id: "m1".into(), delta: "Проверю, почему в рев".into() } } });
        r.update(&a, Mode::Light, 900.0);
        let shown = |r: &Rig| texts(&r.rows).into_iter().any(|(_, t)| t.contains("Проверю, почему"));
        assert!(shown(&r));
        // As `follow::merge` takes it back: the entry becomes the mark, the mark comes after.
        let mark = Item::Agent { event: Event::Dropped { id: "m1".into() } };
        a.transcript.last_mut().unwrap().item = mark.clone();
        a.transcript.push(Entry { seq: 101, at: 0, item: mark });
        r.update(&a, Mode::Light, 900.0);
        assert!(!shown(&r), "{:?}", texts(&r.rows).into_iter().rev().take(3).collect::<Vec<_>>());
    }

    #[test]
    fn a_frame_takes_only_the_rows_it_shows() {
        let (a, mut r) = (app(), Rig::new());
        r.update(&a, Mode::Light, 300.0);
        let all = r.rows.rows().count();
        let shown: Vec<f32> = r.rows.visible(500.0, 800.0).map(|(y, _)| y).collect();
        assert!(!shown.is_empty() && shown.len() < all / 4, "{} of {all}", shown.len());
        // Whole entries: the first may start above, the last end below.
        let (first, last) = (shown[0], *shown.last().unwrap());
        assert!(first <= 500.0 && first > 200.0 && (700.0..1100.0).contains(&last), "{first}..{last}");
    }

    /// A dispatcher's journal of `cycles` turns: an update of its tasks, a plan, ten steps (a third failed), a word or
    /// a silence. 23 entries a turn; the runs of the work end at each word.
    fn dispatcher(cycles: u64) -> BrainApp {
        let mut app = app();
        app.transcript.clear();
        let mut seq = 0u64;
        let mut push = |app: &mut BrainApp, item: Item| {
            seq += 1;
            app.transcript.push(Entry { seq, at: 0, item });
        };
        for c in 0..cycles {
            push(&mut app, Item::said_by(nova_brain::UPDATES, format!("[обновления задач]\nЗадача {c}: план")));
            let items = vec![nova_brain::PlanItem { text: format!("шаг {c}"), status: Default::default() }];
            push(&mut app, Item::Agent { event: Event::Plan { items } });
            for k in 0..10 {
                let id = format!("t{c}-{k}");
                let tool = Tool::Other { name: "dispatch · check_back".into(), input: serde_json::json!({}) };
                push(&mut app, Item::Agent { event: Event::ToolStarted { id: id.clone(), tool } });
                push(&mut app, Item::Agent { event: Event::ToolFinished { id, ok: k % 3 != 0, output: "ok".into() } });
            }
            let delta = if c % 2 == 0 { format!("Ответ {c}.") } else { "[молчу]".into() };
            push(&mut app, Item::Agent { event: Event::Text { id: format!("m{c}"), delta } });
        }
        app
    }

    /// The least a frame took over a few, its rows laid out already: what the window pays on each frame of a
    /// chat it shows (a hover, a scroll, «Думает…» each second).
    fn frame_cost(app: &BrainApp) -> std::time::Duration {
        let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
        let mut rows = TranscriptRows::default();
        (0..4)
            .map(|_| {
                let (mut out, mut hits) = (Vec::new(), Vec::new());
                let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: crate::ui::read::Read::default() };
                let t = on_cpu();
                rows.update(&mut b, app, 600.0, &mut Mono);
                on_cpu() - t
            })
            .skip(1)
            .min()
            .unwrap()
    }

    /// How long this thread has run on a processor (`/proc/thread-self/schedstat`, ns): not
    /// the wall clock, which the hundreds of tests beside it on a busy CI machine stretch by
    /// as much as they like — a ratio of wall times read ×16 there with nothing quadratic.
    fn on_cpu() -> std::time::Duration {
        let stat = std::fs::read_to_string("/proc/thread-self/schedstat").expect("schedstat");
        std::time::Duration::from_nanos(stat.split_whitespace().next().and_then(|n| n.parse().ok()).expect("its first field"))
    }

    /// A frame of a long chat grows with the chat, not with its square (#2093): every run of the work read the
    /// whole journal for how its steps ended, every user's entry walked the turns for its plan — a dispatcher's
    /// window of 27 000 entries took 200 ms a frame, not reading the desktop's socket until it cut it off.
    /// Four times the journal may cost four times the frame (eight with room for a busy machine), not sixteen.
    #[test]
    fn a_frame_grows_with_the_chat_not_its_square() {
        let (small, big) = (frame_cost(&dispatcher(300)), frame_cost(&dispatcher(1200)));
        let ratio = big.as_secs_f64() / small.as_secs_f64().max(1e-6);
        assert!(ratio < 8.0, "4× the journal: {small:?} → {big:?}, ×{ratio:.1}");
    }
}

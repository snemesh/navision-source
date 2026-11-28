// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The launch card over the dock: an installed program started from
//! «Программы» or the command bar that has shown no window for a while
//! says what it is doing — the steps its starter went through (Lutris and
//! umu downloading a Proton, unpacking it, upgrading the Wine prefix), how
//! much a download has, how long it takes. A second click while it starts
//! starts nothing and says so here; a program that exits with an error
//! before its window says that too. The card goes when the window comes.

use super::*;
use nova_paint::{button::Size, Tint};

pub const W: f32 = 340.0;
const RADIUS: f32 = 18.0;
const PAD: f32 = 14.0;
/// The program's letter on an accent disc (the kit's 40 px app tile).
const DISC: f32 = 40.0;
const BAR: f32 = 6.0;
const ROW: f32 = 21.0;
const DOT: f32 = 14.0;
/// The note under the steps when a second click came.
const NOTE: f32 = 36.0;
const GAP: f32 = 10.0;
/// Over the toast when that shows too.
const TOAST_ROOM: f32 = 44.0;
/// The step every start ends with.
const WINDOW_STEP: &str = "Открытие окна";

/// Where the start is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchState {
    Starting,
    /// It was clicked again while starting: nothing more was started.
    Again,
    /// It exited with this code before it showed a window.
    Failed(i32),
}

/// What the card shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchView<'a> {
    /// The program, as «Программы» names it.
    pub name: &'a str,
    /// The steps its starter said so far, the last one under way.
    pub steps: &'a [String],
    /// Bytes a download under way has.
    pub bytes: Option<u64>,
    /// Seconds since the click.
    pub secs: u64,
    pub state: LaunchState,
}

/// A button of the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchAction {
    /// Put the card away; the start goes on (a click on the program shows it again).
    Hide,
    /// The program's output in the editor.
    Details,
    /// End the program and what it started.
    Stop,
}

/// «0:12».
fn clock(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn failed(v: &LaunchView) -> bool {
    matches!(v.state, LaunchState::Failed(_))
}

/// The rows of steps: those said and the window's, none before any.
fn rows(v: &LaunchView) -> usize {
    if failed(v) || v.steps.is_empty() {
        0
    } else {
        v.steps.len() + 1
    }
}

fn height(v: &LaunchView) -> f32 {
    let mut h = PAD + DISC + GAP;
    if rows(v) > 0 {
        h += BAR + GAP + ROW * rows(v) as f32 + GAP;
    }
    if v.state == LaunchState::Again {
        h += NOTE + GAP;
    }
    h + Size::S.height() + PAD
}

/// The card over the dock (and over the toast, when that shows).
pub(super) fn launch_card(c: &mut Ctx, v: &LaunchView, m: &mut dyn Measure) {
    let z = c.input.zone;
    let sh = c.shell();
    let h = height(v);
    let lift = if c.input.toast.is_some() { TOAST_ROOM } else { 0.0 };
    let bottom = z.y + z.h - sh.dock_bottom - sh.dock_height - 8.0 - lift;
    let r = RectF::new((z.x + (z.w - W) / 2.0).round(), (bottom - h).round(), W, h);
    c.glass_pane("launch", r, RADIUS, &c.glass_drops());
    c.hits.push(Hit { rect: r, action: Action::Noop });

    let disc = RectF::new(r.x + PAD, r.y + PAD, DISC, DISC);
    let glow = c.glow((6.0, 12.0, -6.0), c.accent()[1]);
    c.raised("launch-disc", disc, c.gradient(11.0, c.accent()), &glow);
    let letter: String = v.name.chars().next().map_or_else(|| "?".into(), |ch| ch.to_uppercase().collect());
    let big = c.ts(18.0, 700, c.on_accent());
    let lw = m.text_width(&letter, &big);
    c.text((disc.x + (DISC - lw) / 2.0, disc.y + (DISC - 18.0 * 1.3) / 2.0), letter, big);

    let head = c.ts(13.5, 600, c.text_color());
    let small = c.ts(12.0, 500, c.text2());
    let faint = c.ts(11.5, 500, c.pal().text_tertiary);
    let time = clock(v.secs);
    let tw = m.text_width(&time, &faint);
    c.text((r.x + r.w - PAD - tw, r.y + PAD), time, faint);
    let x0 = disc.x + DISC + 12.0;
    let (title, sub) = match v.state {
        LaunchState::Failed(code) => (format!("{}: запуск не удался", v.name), format!("Закрылась без окна, код выхода {code}")),
        _ => (format!("{} запускается", v.name), v.steps.last().cloned().unwrap_or_else(|| "Ждём окно программы".into())),
    };
    c.text((x0, disc.y + 2.0), m.ellipsize(&title, r.x + r.w - PAD - tw - 8.0 - x0, &head), head);
    c.text((x0, disc.y + 21.0), m.ellipsize(&sub, r.x + r.w - PAD - x0, &small), small);

    let mut y = disc.y + DISC + GAP;
    if rows(v) > 0 {
        let track = RectF::new(r.x + PAD, y, r.w - PAD * 2.0, BAR);
        c.plate("launch-track", track, PlateStyle::fill(BAR / 2.0, c.pal().track, c.pal().track));
        // Steps said of all there will be; the one under way half done.
        let done = (v.steps.len() as f32 - 0.5) / (v.steps.len() + 1) as f32;
        let fill = RectF::new(track.x, track.y, (track.w * done).max(BAR), BAR);
        let [top, base] = c.accent();
        c.plate("launch-fill", fill, PlateStyle { across: true, ..PlateStyle::fill(BAR / 2.0, top, base) });
        y += BAR + GAP;
        let steps = v.steps.iter().map(String::as_str).chain([WINDOW_STEP]);
        for (i, step) in steps.enumerate() {
            step_row(c, i, step, v, RectF::new(r.x + PAD, y, r.w - PAD * 2.0, ROW), m);
            y += ROW;
        }
        y += GAP;
    }
    if v.state == LaunchState::Again {
        let note = RectF::new(r.x + PAD, y, r.w - PAD * 2.0, NOTE);
        let tint = c.accent()[1].with_alpha(0.14);
        c.plate("launch-note", note, PlateStyle::fill(10.0, tint, tint));
        let words = "Уже запускается — второй раз не открываем";
        let st = c.ts(12.0, 500, c.text_color());
        c.text((note.x + 10.0, note.y + (NOTE - 12.0 * 1.3) / 2.0), m.ellipsize(words, note.w - 20.0, &st), st);
        y += NOTE + GAP;
    }
    let buttons: &[(Tint, &str, Action)] = if failed(v) {
        &[(Tint::Clear, "Подробнее", Action::LaunchCard(LaunchAction::Details)), (Tint::Clear, "Закрыть", Action::LaunchCard(LaunchAction::Hide))]
    } else {
        &[
            (Tint::Clear, "Скрыть", Action::LaunchCard(LaunchAction::Hide)),
            (Tint::Clear, "Подробнее", Action::LaunchCard(LaunchAction::Details)),
            (Tint::Clear, "Остановить", Action::LaunchCard(LaunchAction::Stop)),
        ]
    };
    c.button_row("launch-button", r.x + r.w - PAD, y, Size::S, buttons, m);
}

/// Step `i`: a green tick when done, an accent ring when under way, a
/// grey one when still to come; a download's size beside the one under way.
fn step_row(c: &mut Ctx, i: usize, step: &str, v: &LaunchView, row: RectF, m: &mut dyn Measure) {
    let now = v.steps.len().saturating_sub(1);
    let dot = RectF::new(row.x, row.y + (ROW - DOT) / 2.0, DOT, DOT);
    let id = format!("launch-step-{i}");
    let style = if i < now {
        let green = c.input.theme.accent.success;
        c.plate(id, dot, PlateStyle::fill(DOT / 2.0, green, green));
        c.icon(RectF::new(dot.x + 3.0, dot.y + 3.0, DOT - 6.0, DOT - 6.0), Icon::Check, c.on_accent());
        c.ts(12.0, 500, c.text2())
    } else if i == now {
        let ring = c.accent()[1];
        c.plate(id, dot, PlateStyle { ring, ring_w: 1.5, ..PlateStyle::fill(DOT / 2.0, Color::TRANSPARENT, Color::TRANSPARENT) });
        let inner = RectF::new(dot.x + 3.5, dot.y + 3.5, DOT - 7.0, DOT - 7.0);
        c.plate(format!("launch-step-{i}-in"), inner, PlateStyle::fill(inner.w / 2.0, ring, ring));
        c.ts(12.0, 600, c.text_color())
    } else {
        let ring = c.pal().text_tertiary;
        c.plate(id, dot, PlateStyle { ring, ring_w: 1.5, ..PlateStyle::fill(DOT / 2.0, Color::TRANSPARENT, Color::TRANSPARENT) });
        c.ts(12.0, 500, c.pal().text_tertiary)
    };
    let size = (i == now).then_some(v.bytes).flatten().map(nova_words::size);
    let sw = size.as_ref().map_or(0.0, |s| m.text_width(s, &style) + 8.0);
    let x = dot.x + DOT + 8.0;
    let ty = row.y + (ROW - 12.0 * 1.3) / 2.0;
    c.text((x, ty), m.ellipsize(step, row.x + row.w - sw - x, &style), style);
    if let Some(size) = size {
        let faint = c.ts(12.0, 500, c.pal().text_tertiary);
        c.text((row.x + row.w - m.text_width(&size, &faint), ty), size, faint);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn steps() -> Vec<String> {
        vec!["Загрузка GE-Proton11-12".into()]
    }

    fn view(steps: &[String]) -> LaunchView<'_> {
        LaunchView { name: "Battle.net", steps, bytes: Some(312_000_000), secs: 72, state: LaunchState::Starting }
    }

    #[test]
    fn the_card_sits_over_the_dock_with_its_steps() {
        let t = theme();
        let steps = steps();
        let s = build(&ShellInput { launch: Some(view(&steps)), ..input(&t, &[]) }, &mut Mono);
        let card = plate(&s, "launch").expect("the card");
        let dock = plate(&s, "dock").unwrap();
        assert!(card.y + card.h <= dock.y, "over the dock");
        assert!((card.x + card.w / 2.0 - (dock.x + dock.w / 2.0)).abs() < 1.0, "centered with it");
        let words = texts(&s);
        for w in ["Battle.net запускается", "1:12", "Загрузка GE-Proton11-12", "Открытие окна", "Остановить"] {
            assert!(words.contains(&w), "{w}: {words:?}");
        }
        assert!(words.iter().any(|t| t.contains("312")), "the download's size: {words:?}");
        let stop = s.hits.iter().find(|h| h.action == Action::LaunchCard(LaunchAction::Stop)).expect("stop");
        assert_eq!(s.hit_test(stop.rect.x + 4.0, stop.rect.y + 4.0), Some(&Action::LaunchCard(LaunchAction::Stop)));
        assert!(plate(&build(&input(&t, &[]), &mut Mono), "launch").is_none());
    }

    #[test]
    fn a_second_click_and_a_failure_say_so() {
        let t = theme();
        let steps = steps();
        let one = plate(&build(&ShellInput { launch: Some(view(&steps)), ..input(&t, &[]) }, &mut Mono), "launch").unwrap();
        let again = build(&ShellInput { launch: Some(LaunchView { state: LaunchState::Again, ..view(&steps) }), ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&again).iter().any(|t| t.contains("Уже запускается")));
        assert!(plate(&again, "launch").unwrap().h > one.h, "the note takes room");
        let failed = build(&ShellInput { launch: Some(LaunchView { state: LaunchState::Failed(1), ..view(&steps) }), ..input(&t, &[]) }, &mut Mono);
        let words = texts(&failed);
        assert!(words.contains(&"Battle.net: запуск не удался") && words.iter().any(|t| t.contains("код выхода 1")), "{words:?}");
        assert!(!words.contains(&"Остановить"), "nothing to stop");
        let bare = build(&ShellInput { launch: Some(view(&[])), ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&bare).contains(&"Ждём окно программы") && plate(&bare, "launch-track").is_none(), "no steps: no bar");
    }

    #[test]
    fn the_card_makes_room_for_a_toast() {
        let t = theme();
        let steps = steps();
        let alone = plate(&build(&ShellInput { launch: Some(view(&steps)), ..input(&t, &[]) }, &mut Mono), "launch").unwrap();
        let both = build(&ShellInput { launch: Some(view(&steps)), toast: Some(("…", 1.0)), ..input(&t, &[]) }, &mut Mono);
        let (card, toast) = (plate(&both, "launch").unwrap(), plate(&both, "toast").unwrap());
        assert!(card.y < alone.y && card.y + card.h <= toast.y, "{card:?} over {toast:?}");
    }
}

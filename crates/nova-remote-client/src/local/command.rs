// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar, drawn by the client: what it shows comes from the
//! server ([`CommandModel`]: the query as the server typed it, the rows it
//! found, Nova's answer), how it moves is this side's — it grows out of the
//! top bar's centre pill, rows that stay slide, new ones come in, the
//! selection's plate glides, it goes back into the pill or grows and fades
//! after a launch, all on this clock ([`CommandLive`], the compositor's
//! own). It is laid out with the shell's own code
//! ([`nova_shell_ui::build_command_bar`]), so it looks as the server's
//! would, to the pixel. Keys still go to the server, which types them; a
//! press lands where the server has the bar at rest, which is where its
//! rows are. At rest nothing here asks for a frame.

use super::dock::BitmapOf;
use super::parts::Drawn;
use super::press::Buttons;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::command::{Answer, AskFocus as WireFocus, BarState, CommandModel, Face, Phase, Row};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_shell_ui::{
    build_command_bar, highlights, AnswerPhase, AnswerStep, AnswerView, AskFocus, AskOption, AskView, CommandBarView, CommandFace, CommandLive, CommandRow, Hit,
    Scene, ShellInput,
};
use std::time::Instant;

/// The command bar as this side has it.
#[derive(Debug, Default)]
pub struct LocalCommand {
    /// What it shows, as last told; kept while it goes away.
    model: Option<CommandModel>,
    /// Its motion: from the frame that opened it until it has gone.
    live: Option<CommandLive>,
    /// It ended (back into the pill or after a launch) and is going.
    ended: bool,
    /// The pointer on the screen; none off the window.
    pointer: Option<(f32, f32)>,
    /// The last layout: where the pointer lights it up, how high it was drawn.
    laid: Scene,
    /// Its rows as last laid out, their icons from the client's bitmaps.
    rows: Vec<CommandRow>,
    /// Nova's glass buttons pressed under this pointer.
    buttons: Buttons,
}

impl Drawn for LocalCommand {
    fn model(&mut self, model: Model, _now: Instant) {
        if let Model::Command(model) = model {
            self.take(*model);
        }
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, bitmap_of: &mut BitmapOf, _now: Instant) -> Vec<Prim> {
        self.lay_out(look, m, bitmap_of)
    }

    fn step(&mut self, now: Instant) -> bool {
        self.advance(now)
    }

    fn takes_pointer(&self, at: (f32, f32)) -> bool {
        self.takes(at)
    }

    fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let motion = self.motion();
        self.point(at) | self.buttons.follow(&self.laid, at, now, motion)
    }

    /// A glass button of Nova's answer goes in where it is pressed; the
    /// press goes to the server where it is.
    fn click(&mut self, at: (f32, f32), now: Instant) -> Option<(f32, f32)> {
        let motion = self.motion();
        self.buttons.press(&self.laid, at, now, motion);
        None
    }

    fn release(&mut self, now: Instant) -> bool {
        let motion = self.motion();
        self.buttons.release(now, motion)
    }

    #[cfg(test)]
    fn laid(&self) -> &Scene {
        &self.laid
    }
}

impl LocalCommand {
    /// What the server says the bar shows now.
    fn take(&mut self, model: CommandModel) {
        if model.state != BarState::Open {
            // Ended: it goes from what it last showed.
            if let Some(live) = self.live.as_mut().filter(|_| !self.ended) {
                live.end(model.state == BarState::Launched);
                self.ended = true;
            }
            return;
        }
        match (self.live.as_mut(), self.model.as_ref()) {
            (Some(live), Some(old)) if !self.ended => {
                if keys(old) != keys(&model) {
                    // The rows that go fade as they were last drawn.
                    live.rows(&keys(&model), &self.rows);
                }
                // Nova's answer grew, or a question gave way: the shape follows.
                if old.answer != model.answer {
                    live.resized();
                }
            }
            _ => {
                // One on its way out turns back from where it is.
                let from = self.live.as_ref().map(CommandLive::way);
                let mut opening = CommandLive::opening(model.pill, from, model.motion);
                opening.rows(&keys(&model), &[]);
                self.live = Some(opening);
                self.ended = false;
            }
        }
        self.model = Some(model);
    }

    /// Whether a press at `at` is this part's: anywhere while it is open,
    /// as a click outside closes it.
    fn takes(&self, at: (f32, f32)) -> bool {
        self.live.is_some() && !self.ended && self.laid.top_hit(at.0, at.1).is_some()
    }

    /// The pointer is at `at` on the screen (`None`: off the window).
    /// Returns whether it looks different now.
    fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        let before = self.hover().cloned();
        self.pointer = at;
        self.hover().cloned() != before
    }

    /// Move to `now`. Returns whether it still moves.
    fn advance(&mut self, now: Instant) -> bool {
        let (Some(model), Some(live)) = (self.model.as_ref(), self.live.as_mut()) else { return false };
        let drawn = self.laid.prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == "cmd" => Some(rect.h),
            _ => None,
        });
        let moving = live.tick(now, model.selected as usize, drawn) | self.buttons.tick(&self.laid, now);
        if self.ended && live.finished() {
            self.live = None;
            self.laid = Scene::default();
        }
        moving
    }

    /// Its prims as they are now, in the server's `look`; nothing while it is not shown.
    fn lay_out(&mut self, look: &Look, m: &mut dyn Measure, bitmap_of: &mut BitmapOf) -> Vec<Prim> {
        self.rows = self.model.as_ref().map(|model| model.rows.iter().map(|r| row(r, bitmap_of)).collect()).unwrap_or_default();
        self.laid = self.lay(look, m).unwrap_or_default();
        self.laid.prims.clone()
    }

    /// Things move («Меньше движения» is off on the server).
    fn motion(&self) -> bool {
        self.model.as_ref().is_none_or(|m| m.motion)
    }

    /// The hit the pointer lights up, as the compositor's pointer has it.
    fn hover(&self) -> Option<&Hit> {
        let (x, y) = self.pointer?;
        self.laid.top_hit(x, y).filter(|h| highlights(&h.action))
    }

    fn lay(&self, look: &Look, m: &mut dyn Measure) -> Option<Scene> {
        let (model, live) = (self.model.as_ref()?, self.live.as_ref()?);
        let rows = &self.rows;
        let shown = model.answer.as_ref().map(Shown::of);
        let view = CommandBarView {
            text: &model.text,
            caret: model.caret as usize,
            selection: model.selection.map(|(a, b)| (a as usize, b as usize)),
            rows,
            selected: model.selected as usize,
            answer: model.answer.as_ref().zip(shown.as_ref()).map(|(a, s)| s.view(a)),
            pose: Some(live.pose()),
        };
        let pressed = self.buttons.pressed();
        let input = ShellInput {
            command_bar: Some(view),
            pressed: &pressed,
            blur: look.blur,
            hover: self.hover(),
            pointer: self.pointer.unwrap_or((0.0, 0.0)),
            ..ShellInput::bare(model.screen, model.zone, &look.theme, look.mode, look.solid)
        };
        Some(build_command_bar(&input, m))
    }
}

/// The key of each row, as the server gave them.
fn keys(model: &CommandModel) -> Vec<u64> {
    model.rows.iter().map(|r| r.key).collect()
}

/// A row as the shell draws it.
fn row(r: &Row, bitmap_of: &mut BitmapOf) -> CommandRow {
    let face = match &r.face {
        Face::App(id) => CommandFace::App(id.clone()),
        Face::Program { icon, app_id } => CommandFace::Program { icon: icon.as_ref().and_then(&mut *bitmap_of), app_id: app_id.clone() },
        Face::Section(i) => CommandFace::Section(*i as usize),
        Face::Glyph(icon) => CommandFace::Glyph(*icon),
        Face::Nova => CommandFace::Nova,
    };
    CommandRow { title: r.title.clone(), tag: r.tag.clone(), face }
}

/// Nova's answer in the shell's own types, which the view borrows.
struct Shown {
    steps: Vec<AnswerStep>,
    options: Vec<AskOption>,
}

impl Shown {
    fn of(a: &Answer) -> Self {
        let steps = a.steps.iter().map(|s| AnswerStep { icon: s.icon, summary: s.summary.clone(), ok: s.ok }).collect();
        let options = a.question.iter().flat_map(|q| &q.options);
        let options = options.map(|o| AskOption { label: o.label.clone(), description: o.description.clone(), picked: o.picked });
        Shown { steps, options: options.collect() }
    }

    fn view<'a>(&'a self, a: &'a Answer) -> AnswerView<'a> {
        AnswerView {
            text: &a.text,
            steps: &self.steps,
            approval: a.approval.as_deref(),
            command: a.command,
            focus: a.focus as usize,
            phase: match &a.phase {
                Phase::Asking => AnswerPhase::Asking,
                Phase::Working => AnswerPhase::Working,
                Phase::Done => AnswerPhase::Done,
                Phase::Failed(why) => AnswerPhase::Failed(why),
            },
            question: a.question.as_ref().map(|q| AskView {
                header: &q.header,
                text: &q.text,
                options: &self.options,
                multi: q.multi,
                at: q.at as usize,
                of: q.of as usize,
                focus: match q.focus {
                    WireFocus::Option(i) => AskFocus::Option(i as usize),
                    WireFocus::Reply => AskFocus::Reply,
                    WireFocus::Deny => AskFocus::Deny,
                },
            }),
        }
    }
}

#[cfg(test)]
mod tests;

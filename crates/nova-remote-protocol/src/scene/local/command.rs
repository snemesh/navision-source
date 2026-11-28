// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar, drawn by the client: what it shows comes from the server
//! ([`CommandModel`]: the query as typed there, the rows found, Nova's
//! answer), how it moves is the client's — it grows out of the top bar's
//! centre pill, rows slide and fade, the selection's plate glides, it goes
//! back into the pill or grows and fades after a launch, all on the
//! client's clock (`nova_shell_ui::CommandLive`). Keys still go to the
//! server, which types them. The shell's types it names are mirrored here,
//! so the wire is this crate's and not the shell's insides. Ended, the
//! server sends [`CommandModel::ended`] once and nothing of what it showed.

use crate::scene::BitmapRef;
use nova_anim::RectF;
use nova_paint::Icon;
use serde::{Deserialize, Serialize};

/// Open, or how the bar ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarState {
    Open,
    /// Esc or a click outside: back into the pill.
    #[default]
    Closed,
    /// A row ran: it grows and fades where it is.
    Launched,
}

/// What the command bar shows: the shell's `CommandBarView`, owned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandModel {
    /// Open, or how it ended. Ended, the rest is left as it was: the
    /// client lets it go from what it last showed.
    pub state: BarState,
    /// The part of the screen it is laid out in, and the screen's size
    /// (logical points; a click anywhere outside closes it).
    pub zone: RectF,
    pub screen: (f32, f32),
    /// The top bar's centre pill as the server last drew it: where it
    /// grows from and goes back to.
    pub pill: RectF,
    /// Settings' «Движение» on the server: off, it dissolves in place.
    pub motion: bool,
    /// The query, the caret in it and what is selected of it (byte offsets).
    pub text: String,
    pub caret: u32,
    pub selection: Option<(u32, u32)>,
    pub rows: Vec<Row>,
    pub selected: u32,
    /// Nova was asked: her answer in the rows' place.
    pub answer: Option<Answer>,
}

impl CommandModel {
    /// The model of a bar that ended as `state` says: nothing of what it showed.
    pub fn ended(state: BarState) -> Self {
        CommandModel { state, ..CommandModel::default() }
    }

    /// Its programs' icons, row by row: the server names them by their hashes.
    pub fn pictures_mut(&mut self) -> Vec<&mut Option<BitmapRef>> {
        self.rows
            .iter_mut()
            .filter_map(|r| match &mut r.face {
                Face::Program { icon, .. } => Some(icon),
                _ => None,
            })
            .collect()
    }
}

impl Default for CommandModel {
    fn default() -> Self {
        let none = RectF::new(0.0, 0.0, 0.0, 0.0);
        CommandModel {
            state: BarState::Closed,
            zone: none,
            screen: (0.0, 0.0),
            pill: none,
            motion: true,
            text: String::new(),
            caret: 0,
            selection: None,
            rows: Vec::new(),
            selected: 0,
            answer: None,
        }
    }
}

/// One row (`nova_shell_ui::CommandRow`), with the key the server gave
/// it: a row that stays when the query changes keeps it, and slides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub key: u64,
    pub title: String,
    pub tag: String,
    pub face: Face,
}

/// How a row's icon looks (`nova_shell_ui::CommandFace`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Face {
    App(String),
    /// An installed program's own icon, by its hash.
    Program { icon: Option<BitmapRef>, app_id: String },
    /// A Settings section, by its index.
    Section(u32),
    Glyph(Icon),
    Nova,
}

/// Nova's answer (`nova_shell_ui::AnswerView`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub text: String,
    pub steps: Vec<Step>,
    pub approval: Option<String>,
    pub command: bool,
    pub focus: u32,
    pub phase: Phase,
    pub question: Option<Ask>,
}

/// A tool Nova used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub icon: Icon,
    pub summary: String,
    pub ok: Option<bool>,
}

/// Where the answer is (`nova_shell_ui::AnswerPhase`): asked, at work,
/// done, or stopped and why.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Phase { #[default] Asking, Working, Done, Failed(String) }

/// The question Nova waits for an answer to (`nova_shell_ui::AskView`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    pub header: String,
    pub text: String,
    pub options: Vec<AskOption>,
    pub multi: bool,
    pub at: u32,
    pub of: u32,
    pub focus: AskFocus,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AskOption {
    pub label: String,
    pub description: String,
    pub picked: bool,
}

/// Where the keyboard is in the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskFocus {
    Option(u32),
    Reply,
    Deny,
}

impl Default for AskFocus {
    fn default() -> Self {
        AskFocus::Option(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn the_model_crosses_the_wire_whole() {
        let rows = vec![
            Row { key: 3, title: "Терминал".into(), tag: "Приложение".into(), face: Face::App("foot".into()) },
            Row { key: u64::MAX, title: "Спросить Nova".into(), tag: "Tab".into(), face: Face::Nova },
        ];
        let answer = Answer {
            text: "Готово".into(),
            steps: vec![Step { icon: Icon::Grid, summary: "ls".into(), ok: Some(true) }],
            phase: Phase::Failed("нет связи".into()),
            question: Some(Ask { options: vec![AskOption { label: "Да".into(), ..AskOption::default() }], focus: AskFocus::Reply, ..Ask::default() }),
            ..Answer::default()
        };
        let model = CommandModel { state: BarState::Open, text: "тер".into(), caret: 6, rows, selected: 1, answer: Some(answer), ..CommandModel::default() };
        let back: CommandModel = wire::decode(&wire::encode(&model).unwrap()).unwrap();
        assert_eq!(back, model);
    }
}

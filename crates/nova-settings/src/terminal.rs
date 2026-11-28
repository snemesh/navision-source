// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Терминал: the font, size, cursor and spacing of new windows,
//! and whether the programs' output is typed a letter at a time.

use serde::{Deserialize, Serialize};

/// Font sizes offered, in points (foot's `size=`); NovaOS's own is the first.
pub const TERM_SIZES: [f32; 7] = [9.5, 10.5, 11.0, 12.0, 13.0, 14.0, 16.0];
/// Cursor shapes, in the order of [`TerminalModel::cursor`].
pub const TERM_CURSORS: [&str; 3] = ["Черта", "Блок", "Подчёркивание"];
/// Space between lines, in the order of [`TerminalModel::spacing`].
pub const TERM_SPACINGS: [&str; 3] = ["Плотно", "Обычно", "Свободно"];
/// How fast «Печать по буквам» types, slow to fast (`nova_keep::typing::SPEED_NAMES`).
pub const TERM_TYPING_SPEEDS: [&str; 3] = ["Медленно", "Обычно", "Быстро"];

/// What Терминал shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TerminalModel {
    /// Monospace fonts installed, NovaOS's own first; empty while they are
    /// still being looked up.
    pub fonts: Vec<String>,
    /// The font in use: index into `fonts`; the others into their lists.
    pub font: usize,
    pub size: usize,
    pub cursor: usize,
    pub spacing: usize,
    pub blink: bool,
    /// «Печать по буквам» is on, at speed `typing_speed` (slow to fast).
    #[serde(default)]
    pub typing: bool,
    #[serde(default)]
    pub typing_speed: usize,
}

/// Which choice a segment of the section makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TermChoice {
    Font,
    Size,
    Cursor,
    Spacing,
    /// How fast «Печать по буквам» types.
    TypingSpeed,
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalAction {
    /// Item `1` of a choice.
    Choose(TermChoice, usize),
}

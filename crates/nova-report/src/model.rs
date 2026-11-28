// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a report is made of: sections of what was read (the technical
//! part), findings drawn from it (the summary) and what could not be read
//! (so that nothing unread passes for «in order»).

use serde::{Deserialize, Serialize};

/// How sure a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Read on the machine: a problem whatever its cause.
    Fact,
    /// What the facts point to, not proven by them.
    Likely,
    /// Worth knowing, not a problem by itself (a virtual machine).
    Note,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Fact => "Факт",
            Kind::Likely => "Вероятно",
            Kind::Note => "К сведению",
        }
    }
}

/// Where the cause lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Driver,
    Hardware,
    Resources,
    Storage,
    NovaOS,
    System,
}

impl Area {
    pub fn word(self) -> &'static str {
        match self {
            Area::Driver => "драйвер",
            Area::Hardware => "оборудование",
            Area::Resources => "ресурсы",
            Area::Storage => "накопитель",
            Area::NovaOS => "NovaOS",
            Area::System => "система",
        }
    }
}

/// One conclusion of the summary, with what it rests on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: Kind,
    pub area: Area,
    /// One line a person reads: what is wrong.
    pub title: String,
    /// What to do or check next; empty when nothing is to be done.
    #[serde(default)]
    pub advice: String,
    /// The lines read that show it.
    #[serde(default)]
    pub evidence: Vec<String>,
}

impl Finding {
    pub fn new(kind: Kind, area: Area, title: impl Into<String>) -> Self {
        Self { kind, area, title: title.into(), advice: String::new(), evidence: Vec::new() }
    }

    pub fn advice(mut self, advice: impl Into<String>) -> Self {
        self.advice = advice.into();
        self
    }

    pub fn evidence(mut self, line: impl Into<String>) -> Self {
        self.evidence.push(line.into());
        self
    }
}

/// What could not be read, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    pub what: String,
    pub why: String,
}

impl Gap {
    pub fn new(what: impl Into<String>, why: impl Into<String>) -> Self {
        Self { what: what.into(), why: why.into() }
    }
}

/// A part of the technical details: rows of «name: value», and blocks of
/// lines as read (journal excerpts, a program's output).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub rows: Vec<(String, String)>,
    pub blocks: Vec<Block>,
}

/// Lines as read, under a caption.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    pub caption: String,
    pub lines: Vec<String>,
    /// Lines left out past the limit.
    pub more: usize,
}

impl Section {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), ..Default::default() }
    }

    /// A row; an empty value is left out.
    pub fn row(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let value = value.into();
        if !value.trim().is_empty() {
            self.rows.push((name.into(), value));
        }
    }

    /// The last `limit` of `lines` under `caption`; none: no block.
    pub fn block(&mut self, caption: impl Into<String>, lines: Vec<String>, limit: usize) {
        if lines.is_empty() {
            return;
        }
        let more = lines.len().saturating_sub(limit);
        self.blocks.push(Block { caption: caption.into(), lines: lines.into_iter().skip(more).collect(), more });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_keeps_the_latest_lines_and_counts_the_rest() {
        let mut s = Section::new("x");
        s.block("log", (0..10).map(|i| i.to_string()).collect(), 3);
        s.block("empty", Vec::new(), 3);
        s.row("blank", "  ");
        assert_eq!(s.blocks.len(), 1, "no lines: no block");
        assert_eq!(s.blocks[0].lines, ["7", "8", "9"]);
        assert_eq!(s.blocks[0].more, 7);
        assert!(s.rows.is_empty(), "an empty value is no row");
    }

    #[test]
    fn findings_sort_facts_first() {
        assert!(Kind::Fact < Kind::Likely && Kind::Likely < Kind::Note);
    }
}

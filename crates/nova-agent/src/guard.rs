// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Охрана» says about an agent's work: a finding — a secret written
//! into a file, a script piped from the net into a shell, a protection
//! turned off — journaled beside the step it is about
//! ([`crate::wire::Item::Guard`]). It warns the user and decides nothing:
//! the agent's full access stays (`docs/BRAIN-UI.md`, «Охрана»).

use serde::{Deserialize, Serialize};

/// One thing «Охрана» noticed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Which rule: `secret.aws`, `shell.pipe`, `review.injection`…
    pub rule: String,
    #[serde(default)]
    pub severity: Severity,
    /// What it is, in a few words: «Ключ AWS в файле».
    pub title: String,
    /// Why it matters and what to look at, a sentence or two.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The file it is in, when it is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// The words it is about, a secret's middle hidden ([`mask`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub excerpt: String,
    /// The tool call it is about (its id), when one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    #[serde(default)]
    pub by: By,
}

/// How much it matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Not a risk: what «Охрана» itself could not do (the reviewer failed).
    Note,
    /// Likely harm: a secret out in the open, code from the net run as is.
    High,
    /// Worth a look (a level this build does not know reads as this).
    #[default]
    #[serde(other)]
    Medium,
}

impl Severity {
    /// Its place from the least to the most: what the strongest one is.
    pub fn rank(self) -> u8 {
        match self {
            Severity::Note => 0,
            Severity::Medium => 1,
            Severity::High => 2,
        }
    }
}

/// Who found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The project's reviewer agent, on a turn's changes.
    Review,
    /// One of the dispatcher's observers ([`crate::observe`]), in its chat.
    Observer,
    /// The fast rules, on each step as it happens (an author this build
    /// does not know reads as this).
    #[default]
    #[serde(other)]
    Rules,
}

/// `secret` with its middle hidden: «AKIA…MPLE»; short ones whole hidden.
pub fn mask(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() < 12 {
        return "•".repeat(chars.len().min(8));
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_reads_in_old_and_new_builds() {
        let f = Finding { rule: "secret.aws".into(), severity: Severity::High, title: "Ключ AWS".into(), detail: String::new(), path: Some("/p/a.env".into()), line: Some(3), excerpt: mask(concat!("AKIA", "QWERTYUIOPASDFGH")), call: None, by: By::Rules };
        let line = serde_json::to_string(&f).unwrap();
        assert_eq!(line, r#"{"rule":"secret.aws","severity":"high","title":"Ключ AWS","path":"/p/a.env","line":3,"excerpt":"AKIA…DFGH","by":"rules"}"#);
        assert_eq!(serde_json::from_str::<Finding>(&line).unwrap(), f);
        let newer: Finding = serde_json::from_str(r#"{"rule":"x","title":"t","severity":"critical","by":"oracle","more":1}"#).unwrap();
        assert_eq!((newer.severity, newer.by), (Severity::Medium, By::Rules), "unknown levels and authors read as known ones");
        assert_eq!(mask("short"), "•••••");
    }
}

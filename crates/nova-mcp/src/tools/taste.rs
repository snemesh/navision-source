// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `note_taste`: a note in the user's taste notebook ([`nova_agent::taste`])
//! — what they liked or disliked in the agents' work, after a reaction on
//! a fragment of the chat or their answer to the agent's question about
//! it. Every new session of every agent hears the newest notes
//! (`nova-agentd`). A tool rather than files the agent writes itself: the
//! format, the index line and the limits are the same whoever notes, and
//! nova-agentd lets it run without asking (it writes nowhere else).

use super::{text, Args, Tool, ToolSet};
use nova_agent::taste::{self, Kind, Note};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The notebook in the user's data folder; tests give their own.
pub struct Taste {
    dir: PathBuf,
}

impl Taste {
    pub fn nova() -> Taste {
        Taste { dir: taste::dir() }
    }
}

impl ToolSet for Taste {
    fn tools(&self) -> Vec<Value> {
        vec![Tool::new(
            "note_taste",
            "Note in the user's taste notebook what they like or dislike in your work: after their emoji reaction on a fragment \
             of the chat (approval: what exactly they liked; disapproval or doubt: the conclusion once they told you what was \
             wrong), or when they plainly say so. Every new session of every agent reads the newest notes. Note the decision, \
             format or approach behind the fragment, not its words, in the user's language; one note per thing, not twice.",
        )
        .arg("kind", "string", "like or dislike")
        .arg("conclusion", "string", "What the user likes or dislikes, in one sentence: it becomes the notebook's index line")
        .optional("fragment", "string", "The fragment it is about (what the user reacted to), as quoted")
        .optional("why", "string", "Why, as far as you know: what the user said or what makes it so")
        .optional("apply", "string", "How to apply it in future work")
        .optional("emoji", "string", "The reaction's emoji, if a reaction led to the note")
        .json()]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        (name == "note_taste").then(|| note(&self.dir, &Args(args), local_now()).map(|t| vec![text(t)]))
    }
}

fn local_now() -> jiff::civil::DateTime {
    nova_time::local_now()
}

/// Write the note the call describes; what the model is told back.
fn note(dir: &Path, a: &Args, at: jiff::civil::DateTime) -> Result<String, String> {
    let kind = a.text("kind")?;
    let kind = Kind::parse(&kind).ok_or_else(|| format!("kind is like or dislike, not {kind}"))?;
    let optional = |key: &str| a.0[key].as_str().unwrap_or_default().to_string();
    let emoji = Some(optional("emoji")).filter(|e| !e.trim().is_empty());
    let note = Note { kind, emoji, fragment: optional("fragment"), conclusion: a.text("conclusion")?, why: optional("why"), apply: optional("apply") };
    let file = taste::write_in(dir, &note, at).map_err(|e| format!("the note is not written: {e}"))?;
    Ok(format!("Noted in the taste notebook: {}. Tell the user in a sentence what you noted.", nova_paths::xdg::tilde(&file)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at() -> jiff::civil::DateTime {
        jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", "2026-11-11 15:30").unwrap()
    }

    #[test]
    fn a_note_goes_into_the_notebook_and_its_index() {
        let dir = std::env::temp_dir().join(format!("nova-mcp-taste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let args = json!({ "kind": "like", "conclusion": "Сравнения — таблицей", "fragment": "| a | b |", "emoji": "👍" });
        let told = note(&dir, &Args(&args), at()).unwrap();
        assert!(told.starts_with("Noted in the taste notebook: ") && told.contains("2026-11-11-1530.md"), "{told}");
        let index = taste::index_in(&dir, taste::MOST_TOLD).unwrap();
        assert_eq!(index, "- 2026-11-11 👍 Нравится: Сравнения — таблицей (2026-11-11-1530.md)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_kind_or_no_conclusion_is_an_error_the_model_reads() {
        let dir = std::env::temp_dir().join("nova-mcp-taste-never");
        assert!(note(&dir, &Args(&json!({ "kind": "love", "conclusion": "x" })), at()).unwrap_err().contains("like or dislike"));
        assert!(note(&dir, &Args(&json!({ "kind": "like" })), at()).unwrap_err().contains("conclusion is missing"));
        assert!(!dir.exists(), "nothing written");
        assert!(Taste::nova().call("windows", &json!({})).is_none());
    }
}

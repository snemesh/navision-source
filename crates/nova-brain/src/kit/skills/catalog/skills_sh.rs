// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! skills.sh (Vercel's open directory of agent skills, the search of
//! `npx skills find`, github.com/vercel-labs/skills `src/find.ts`) as a
//! catalog: `GET /api/search?q=` answers the skills whose name matches,
//! each a skill of a GitHub repository with its install count. It says
//! nothing of what a skill does: the preview reads its `SKILL.md`. Its
//! versioned API (`/api/v1`) wants a Vercel token; this one is what its
//! own command line asks, without one.

use super::super::net::Ask;
use super::{At, Catalog, Ctx, Entry};
use serde_json::Value;

const BASE: &str = "https://skills.sh";

pub struct SkillsSh {
    base: String,
}

impl SkillsSh {
    pub fn new() -> Self {
        SkillsSh { base: BASE.into() }
    }
}

impl Default for SkillsSh {
    fn default() -> Self {
        Self::new()
    }
}

/// Is `source` a GitHub `owner/repo`? (skills.sh also lists skills of
/// sites, which are not installed from here.)
fn github_repo(source: &str) -> bool {
    let parts: Vec<&str> = source.split('/').collect();
    parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && *p != "..")
}

/// The skills of an answer, as entries.
fn entries(body: &[u8]) -> Result<Vec<Entry>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("skills.sh: {e}"))?;
    Ok(v["skills"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let source = s["source"].as_str()?;
            let id = s["skillId"].as_str().or_else(|| s["name"].as_str())?;
            github_repo(source).then(|| Entry {
                catalog: "skills.sh".into(),
                name: s["name"].as_str().unwrap_or(id).to_string(),
                about: String::new(),
                from: source.to_string(),
                installs: s["installs"].as_u64(),
                at: At::Named { repo: source.to_string(), id: id.to_string() },
            })
        })
        .collect())
}

impl Catalog for SkillsSh {
    fn name(&self) -> &str {
        "skills.sh"
    }

    fn search(&self, q: &str, cx: &Ctx) -> Result<Vec<Entry>, String> {
        // Its search takes a word at least: an empty one lists nothing.
        if q.trim().is_empty() {
            return Ok(Vec::new());
        }
        let url = format!("{}/api/search?q={}", self.base, nova_paths::uri::percent_encode(q.trim().as_bytes()));
        let body = cx.net.get(&url, Ask { accept: Some("application/json"), ..Ask::default() }, cx.cancel)?.ok(&url)?;
        entries(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::net::tests::Canned;
    use super::super::super::run::Cancel;
    use super::*;

    #[test]
    fn its_answer_becomes_skills_of_github_repositories() {
        let body = r#"{"query":"pdf","skills":[
            {"id":"anthropics/skills/pdf","source":"anthropics/skills","skillId":"pdf","name":"pdf","installs":227931},
            {"id":"modelscope.cn/m","source":"modelscope.cn","skillId":"m","name":"m","installs":3},
            {"id":"y","source":"a/../b","skillId":"evil","name":"evil"}]}"#;
        let net = Canned::default().with("https://skills.sh/api/search?q=pdf%20forms", 200, None, body);
        let cancel = Cancel::default();
        let cx = Ctx { net: &net, cancel: &cancel, cache: std::path::Path::new("/nonexistent"), token: &|| None };
        let found = SkillsSh::new().search(" pdf forms ", &cx).unwrap();
        assert_eq!(found.len(), 1, "only GitHub's: {found:?}");
        assert_eq!((found[0].installs, &found[0].at), (Some(227931), &At::Named { repo: "anthropics/skills".into(), id: "pdf".into() }));
        assert!(SkillsSh::new().search("", &cx).unwrap().is_empty());
        let down = Canned::default();
        assert!(SkillsSh::new().search("pdf", &Ctx { net: &down, ..cx }).is_err(), "a 404 says so");
    }
}

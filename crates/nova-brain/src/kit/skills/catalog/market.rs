// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The plugin marketplaces Claude Code keeps on disk
//! (`~/.claude/plugins/marketplaces/<market>/`, kept fresh by
//! `claude plugin marketplace update`) as a catalog of skills: each
//! plugin's `skills/<name>/SKILL.md` there may be installed on its own.
//! Nothing goes to the network; the folders are read on the first search
//! after the page opens.

use super::super::stage::skills;
use super::{matches, At, Catalog, Ctx, Entry};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct Markets {
    root: PathBuf,
    read: Mutex<Option<Vec<Entry>>>,
}

impl Markets {
    pub fn new(root: PathBuf) -> Self {
        Markets { root, read: Mutex::new(None) }
    }

    fn read(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let Ok(markets) = std::fs::read_dir(&self.root) else { return out };
        let mut markets: Vec<PathBuf> = markets.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        markets.sort();
        for market in markets {
            let name = market.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            for f in skills(&market) {
                out.push(Entry { catalog: name.clone(), from: plugin_of(&market, &f.dir), name: f.name, about: f.about, installs: None, at: At::Disk(f.dir) });
            }
        }
        out
    }
}

/// The plugin a skill's folder belongs to: what is before its `skills/`.
fn plugin_of(market: &Path, dir: &Path) -> String {
    let rel: Vec<String> = dir.strip_prefix(market).unwrap_or(dir).iter().map(|c| c.to_string_lossy().into_owned()).collect();
    match rel.iter().rposition(|c| c == "skills") {
        Some(i) if i > 0 => rel[i - 1].clone(),
        _ => String::new(),
    }
}

impl Catalog for Markets {
    fn name(&self) -> &str {
        "marketplaces"
    }

    fn search(&self, query: &str, _: &Ctx) -> Result<Vec<Entry>, String> {
        let mut read = self.read.lock().unwrap_or_else(|e| e.into_inner());
        let all = read.get_or_insert_with(|| self.read());
        Ok(all.iter().filter(|e| matches(query, &e.name, &e.about)).cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::net::tests::Canned;
    use super::super::super::run::Cancel;
    use super::super::super::stage::tests::{skill, tmp};
    use super::*;

    #[test]
    fn a_marketplace_s_plugins_lend_their_skills() {
        let d = tmp("market");
        skill(&d.join("official/plugins/review/skills/code-review"), "code-review");
        skill(&d.join("official/external_plugins/slides/skills/deck"), "deck");
        let net = Canned::default();
        let cancel = Cancel::default();
        let cx = Ctx { net: &net, cancel: &cancel, cache: &d, token: &|| None };
        let m = Markets::new(d.clone());
        let found = m.search("review", &cx).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].catalog.as_str(), found[0].from.as_str()), ("official", "review"));
        assert_eq!(found[0].at, At::Disk(d.join("official/plugins/review/skills/code-review")));
        assert_eq!(m.search("", &cx).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Новый навык»: a skill's folder with a `SKILL.md` made from a template
//! — the frontmatter Claude Code reads (`name`, `description`, as Anthropic's
//! `anthropics/skills/template` has it) and a body with the parts a good
//! skill has (code.claude.com/docs/en/skills: when to use it, the steps,
//! an example) — in the person's language, ready for the editor. Plain
//! `SKILL.md`, not `claude plugin init`: that makes a plugin, which only
//! the user's folder loads, and a skill of the project is a folder too.
//!
//! Blocking (the disk): run on a job's thread.

use super::stage::NotPlaced;
use super::words;
use std::io;
use std::path::{Path, PathBuf};

/// A new skill's `SKILL.md`.
pub fn template(name: &str) -> String {
    let title = name.split('-').map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    });
    let title = title.collect::<Vec<_>>().join(" ");
    format!("---\nname: {name}\ndescription: {}\n---\n\n# {title}\n\n{}\n", words::template_about(), words::template_body())
}

/// The line of the template's `description` (where the editor opens it).
pub const ABOUT_LINE: u32 = 3;

/// Make skill `name` in `skills` (a `.claude/skills` folder); returns its
/// `SKILL.md`. A name taken is refused: nothing there is touched.
pub fn create(skills: &Path, name: &str) -> Result<PathBuf, NotPlaced> {
    let fail = |e: io::Error| NotPlaced::Failed(e.to_string());
    std::fs::create_dir_all(skills).map_err(fail)?;
    let dir = skills.join(name);
    match std::fs::create_dir(&dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(NotPlaced::Taken(dir)),
        other => other.map_err(fail)?,
    }
    let file = dir.join("SKILL.md");
    if let Err(e) = nova_paths::file::write_atomic(&file, template(name).as_bytes()) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(fail(e));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::super::front::front;
    use super::super::stage::tests::tmp;
    use super::*;

    #[test]
    fn a_new_skill_is_a_folder_with_its_skill_md_and_never_over_another() {
        let d = tmp("make");
        let file = create(&d.join(".claude/skills"), "release-notes").unwrap();
        assert_eq!(file, d.join(".claude/skills/release-notes/SKILL.md"));
        let text = std::fs::read_to_string(&file).unwrap();
        let f = front(&text);
        assert_eq!(f.name.as_deref(), Some("release-notes"));
        assert!(!f.description.is_empty());
        assert!(text.lines().nth(ABOUT_LINE as usize - 1).unwrap().starts_with("description:"));
        assert!(text.contains("# Release Notes"), "{text}");
        assert_eq!(create(&d.join(".claude/skills"), "release-notes"), Err(NotPlaced::Taken(d.join(".claude/skills/release-notes"))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "the one there is untouched");
        let _ = std::fs::remove_dir_all(&d);
    }
}

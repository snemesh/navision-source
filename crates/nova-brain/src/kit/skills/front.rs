// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A skill's name: what Claude Code takes (the Agent Skills spec,
//! agentskills.io: lowercase letters, digits and hyphens, at most 64, no
//! hyphen at an end or twice in a row), made from what a person typed —
//! and the `name` and `description` of a `SKILL.md`'s frontmatter, as the
//! YAML of real skills writes them (quoted, folded `>` and literal `|`
//! blocks, a plain value going on over indented lines).

/// The spec's longest name.
pub const LONGEST: usize = 64;

/// `text` as a skill's name: lowercase, anything but letters and digits
/// becomes one hyphen; letters outside ASCII are kept out (the spec's
/// names are ASCII). Empty when nothing is left.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut out = out.trim_end_matches('-').to_string();
    if out.len() > LONGEST {
        out.truncate(LONGEST);
        out = out.trim_end_matches('-').to_string();
    }
    out
}

/// Is `name` a name as the spec has it?
pub fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= LONGEST
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// What a `SKILL.md`'s frontmatter says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Front {
    pub name: Option<String>,
    pub description: String,
    /// It opens with a frontmatter at all.
    pub has: bool,
}

/// The frontmatter of `text`.
pub fn front(text: &str) -> Front {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines().peekable();
    let mut out = Front::default();
    if lines.next().map(str::trim_end) != Some("---") {
        return out;
    }
    out.has = true;
    let mut body: Vec<&str> = Vec::new();
    for line in lines.by_ref() {
        if line.trim_end() == "---" || line.trim_end() == "..." {
            break;
        }
        body.push(line);
    }
    let mut i = 0;
    while i < body.len() {
        let line = body[i];
        i += 1;
        let Some((key, value)) = line.split_once(':').filter(|_| !line.starts_with([' ', '\t', '#'])) else { continue };
        // Its own lines: those indented under it.
        let mut more = Vec::new();
        while i < body.len() && (body[i].starts_with([' ', '\t']) || body[i].trim().is_empty()) {
            more.push(body[i]);
            i += 1;
        }
        let value = scalar(value.trim(), &more);
        match key.trim() {
            "name" => out.name = Some(value).filter(|v| !v.is_empty()),
            "description" => out.description = value,
            _ => {}
        }
    }
    out
}

/// A YAML scalar: `head` after the colon, `more` its indented lines.
fn scalar(head: &str, more: &[&str]) -> String {
    // The value starts on the next line.
    if head.is_empty() {
        if let Some(i) = more.iter().position(|l| !l.trim().is_empty()) {
            return scalar(more[i].trim(), &more[i + 1..]);
        }
    }
    let lines = || more.iter().map(|l| l.trim());
    match head.chars().next() {
        Some('|') => {
            let indent = more.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            more.iter().map(|l| l.get(indent..).unwrap_or("").trim_end()).collect::<Vec<_>>().join("\n").trim().to_string()
        }
        // A block's lines are all text, `#` too: no comments inside it.
        Some('>') => fold(lines()),
        Some(q @ ('"' | '\'')) => {
            let all = std::iter::once(head).chain(lines()).collect::<Vec<_>>().join(" ");
            let inner = all.strip_prefix(q).unwrap_or(&all);
            let inner = inner.rfind(q).map_or(inner, |end| &inner[..end]);
            if q == '"' { inner.replace("\\\"", "\"").replace("\\n", " ") } else { inner.replace("''", "'") }
        }
        _ => fold(std::iter::once(head).chain(lines()).filter(|l| !l.starts_with('#'))),
    }
}

/// Lines folded into one, as YAML folds a plain or `>` value.
fn fold<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_becomes_a_skill_name() {
        assert_eq!(slug("  My Release Notes! "), "my-release-notes");
        assert_eq!(slug("pdf_tools--v2"), "pdf-tools-v2");
        assert_eq!(slug("Отчёт"), "", "only ASCII letters make a name");
        assert_eq!(slug(&"a".repeat(80)).len(), LONGEST);
        assert!(valid("release-notes") && valid("v2"));
        for bad in ["", "-a", "a-", "a--b", "Big", "a_b", "a b", &"a".repeat(65)] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn frontmatter_as_skills_write_it() {
        let f = front("---\nname: pdf\ndescription: Read and fill PDF forms. Use when a PDF is named.\nlicense: MIT\n---\n# PDF\n");
        assert_eq!((f.name.as_deref(), f.description.as_str(), f.has), (Some("pdf"), "Read and fill PDF forms. Use when a PDF is named.", true));
        let f = front("---\nname: 'x'\ndescription: >\n  Folded over\n  two lines.\nallowed-tools: Bash\n---\n");
        assert_eq!((f.name.as_deref(), f.description.as_str()), (Some("x"), "Folded over two lines."));
        let f = front("---\ndescription: |\n  Line one\n  Line two\n---\n");
        assert_eq!(f.description, "Line one\nLine two");
        let f = front("---\ndescription: \"Quoted: with a colon\"\nname: q\n---\n");
        assert_eq!((f.description.as_str(), f.name.as_deref()), ("Quoted: with a colon", Some("q")));
        let f = front("---\ndescription: a plain value\n  that goes on\n---\n");
        assert_eq!(f.description, "a plain value that goes on");
        let f = front("---\ndescription:\n  \"Quoted on the next line,\n  and on.\"\n---\n");
        assert_eq!(f.description, "Quoted on the next line, and on.");
        assert!(!front("# No frontmatter\n").has);
    }

    /// In a folded `>` block a line that starts with `#` is text, not a
    /// comment: it once cut the description short (#2522).
    #[test]
    fn a_hash_line_in_a_folded_block_is_text() {
        let f = front("---\nname: x\ndescription: >\n  The\n  #1 tool for PDFs.\n---\n");
        assert_eq!(f.description, "The #1 tool for PDFs.");
    }
}

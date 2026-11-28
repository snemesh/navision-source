// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The capture names of tree-sitter's highlight queries
//! (`function.method`, `text.title`…) folded into the kinds Помощник's
//! highlighter says too ([`Kind`], from `nova-highlight`), so the editor
//! and the chat colour code alike. A name is matched by its longest known
//! start (`function.method` is a `function`), as tree-sitter-highlight does.

pub use nova_highlight::Kind;

/// The capture names the queries are configured with, and their kinds.
pub(crate) const NAMES: &[(&str, Kind)] = &[
    ("attribute", Kind::Attribute),
    ("boolean", Kind::Number),
    ("comment", Kind::Comment),
    ("constant", Kind::Number),
    ("constant.builtin", Kind::Number),
    ("constructor", Kind::Type),
    ("delimiter", Kind::Punctuation),
    ("diff.minus", Kind::Removed),
    ("diff.plus", Kind::Added),
    ("embedded", Kind::Plain),
    ("escape", Kind::Escape),
    ("function", Kind::Function),
    ("function.builtin", Kind::Function),
    ("function.macro", Kind::Attribute),
    ("keyword", Kind::Keyword),
    ("label", Kind::Attribute),
    ("module", Kind::Type),
    ("namespace", Kind::Type),
    ("number", Kind::Number),
    ("operator", Kind::Operator),
    ("property", Kind::Property),
    ("punctuation", Kind::Punctuation),
    ("punctuation.special", Kind::Special),
    ("string", Kind::Str),
    ("string.escape", Kind::Escape),
    ("string.special", Kind::Escape),
    ("string.special.key", Kind::Property),
    ("tag", Kind::Tag),
    ("text.emphasis", Kind::Emphasis),
    ("text.literal", Kind::Code),
    ("text.reference", Kind::Link),
    ("text.strong", Kind::Strong),
    ("text.title", Kind::Heading),
    ("text.uri", Kind::Link),
    ("type", Kind::Type),
    ("type.builtin", Kind::Type),
    ("variable", Kind::Plain),
    ("variable.builtin", Kind::Keyword),
    ("variable.parameter", Kind::Plain),
    // CSS at-rules.
    ("charset", Kind::Keyword),
    ("import", Kind::Keyword),
    ("keyframes", Kind::Keyword),
    ("media", Kind::Keyword),
    ("supports", Kind::Keyword),
];

pub(crate) fn names() -> Vec<&'static str> {
    NAMES.iter().map(|n| n.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_kinds_cover_markdown() {
        let mut seen = std::collections::HashSet::new();
        assert!(NAMES.iter().all(|n| seen.insert(n.0)), "a name twice");
        assert!(NAMES.iter().any(|n| n.1 == Kind::Heading) && NAMES.iter().any(|n| n.1 == Kind::Strong));
    }
}

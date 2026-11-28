// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a piece of code is: the kinds both highlighters say — this
//! crate's lexer for Помощник's code blocks and `nova-syntax`'s
//! tree-sitter for the editor — so one palette ([`mod@crate::paint`]) colours
//! them alike.

/// A kind of piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Plain,
    Keyword,
    Str,
    /// Escapes in strings (`\n`), regexes.
    Escape,
    Comment,
    /// Numbers and literals (`true`, `None`, constants).
    Number,
    Function,
    /// Types, modules, namespaces.
    Type,
    /// Keys of maps and fields, CSS properties.
    Property,
    /// Attributes, decorators, macros, labels.
    Attribute,
    /// Tags of HTML and XML.
    Tag,
    Operator,
    Punctuation,
    /// Markdown: headings.
    Heading,
    /// Markdown: `code` and code blocks.
    Code,
    /// Links and addresses.
    Link,
    Emphasis,
    Strong,
    /// List markers, heading marks and the like.
    Special,
    /// Diffs: lines added and removed.
    Added,
    Removed,
}

impl Kind {
    /// Every kind, in order.
    pub const ALL: [Kind; 21] = [
        Kind::Plain,
        Kind::Keyword,
        Kind::Str,
        Kind::Escape,
        Kind::Comment,
        Kind::Number,
        Kind::Function,
        Kind::Type,
        Kind::Property,
        Kind::Attribute,
        Kind::Tag,
        Kind::Operator,
        Kind::Punctuation,
        Kind::Heading,
        Kind::Code,
        Kind::Link,
        Kind::Emphasis,
        Kind::Strong,
        Kind::Special,
        Kind::Added,
        Kind::Removed,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_lists_every_kind_once() {
        let set: std::collections::HashSet<Kind> = Kind::ALL.into_iter().collect();
        assert_eq!(set.len(), Kind::ALL.len());
        // The array's length is the enum's: the last kind's index plus one.
        assert_eq!(Kind::Removed as usize + 1, Kind::ALL.len());
    }
}

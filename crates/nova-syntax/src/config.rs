// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Each language's grammar and queries ([`sources`]), and what is made of
//! them the first time the language is wanted and kept for the process:
//! tree-sitter-highlight's configuration for whole texts ([`config`]).
//! TypeScript and C++ extend JavaScript's and C's queries, as their
//! grammars expect; diffs use a query of ours that tells added from
//! removed lines.

use crate::kind::names;
use crate::lang::Lang;
use std::sync::OnceLock;
use tree_sitter::Language;
use tree_sitter_highlight::HighlightConfiguration;

/// Lines of a diff by kind (the grammar's own query colours them as
/// strings and keywords).
const DIFF: &str = r#"
(addition) @diff.plus
(deletion) @diff.minus
[(new_file) (old_file)] @keyword
(commit) @constant
(location) @attribute
(command) @function
"#;

/// Markdown's inline text goes to its own grammar with the block's child
/// nodes in it, as Helix has it; without them nothing inline is coloured.
fn markdown_injections() -> String {
    tree_sitter_md::INJECTION_QUERY_BLOCK.replace(
        "(#set! injection.language \"markdown_inline\"))",
        "(#set! injection.language \"markdown_inline\")\n  (#set! injection.include-children))",
    )
}

/// Keys of objects as keys: the grammar's later `(string)` would take them.
const JSON_KEYS: &str = "\n(pair key: (string) @string.special.key)\n";

static CONFIGS: [OnceLock<Option<HighlightConfiguration>>; 18] = [const { OnceLock::new() }; 18];

/// The configuration of `lang`; None if its queries do not load (a
/// grammar out of step with tree-sitter), and the text stays plain.
pub(crate) fn config(lang: Lang) -> Option<&'static HighlightConfiguration> {
    let i = Lang::ALL.iter().position(|l| *l == lang)?;
    CONFIGS[i].get_or_init(|| make(lang)).as_ref()
}

/// A language's grammar and its highlight, injection and locals queries.
pub(crate) struct Sources {
    pub language: Language,
    pub highlights: String,
    pub injections: String,
    pub locals: &'static str,
}

pub(crate) fn sources(lang: Lang) -> Sources {
    let ts_js = || format!("{}\n{}", tree_sitter_typescript::HIGHLIGHTS_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY);
    let cpp_c = || format!("{}\n{}", tree_sitter_cpp::HIGHLIGHT_QUERY, tree_sitter_c::HIGHLIGHT_QUERY);
    let md = markdown_injections();
    let (language, highlights, injections, locals): (Language, String, &str, &'static str) = match lang {
        Lang::Rust => (tree_sitter_rust::LANGUAGE.into(), tree_sitter_rust::HIGHLIGHTS_QUERY.into(), tree_sitter_rust::INJECTIONS_QUERY, ""),
        Lang::Python => (tree_sitter_python::LANGUAGE.into(), tree_sitter_python::HIGHLIGHTS_QUERY.into(), "", ""),
        Lang::JavaScript => (
            tree_sitter_javascript::LANGUAGE.into(),
            format!("{}\n{}", tree_sitter_javascript::JSX_HIGHLIGHT_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY),
            tree_sitter_javascript::INJECTIONS_QUERY,
            tree_sitter_javascript::LOCALS_QUERY,
        ),
        Lang::TypeScript => (tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), ts_js(), tree_sitter_javascript::INJECTIONS_QUERY, tree_sitter_typescript::LOCALS_QUERY),
        Lang::Tsx => (
            tree_sitter_typescript::LANGUAGE_TSX.into(),
            format!("{}\n{}", tree_sitter_javascript::JSX_HIGHLIGHT_QUERY, ts_js()),
            tree_sitter_javascript::INJECTIONS_QUERY,
            tree_sitter_typescript::LOCALS_QUERY,
        ),
        Lang::Json => (tree_sitter_json::LANGUAGE.into(), format!("{}{JSON_KEYS}", tree_sitter_json::HIGHLIGHTS_QUERY), "", ""),
        Lang::Markdown => (tree_sitter_md::LANGUAGE.into(), tree_sitter_md::HIGHLIGHT_QUERY_BLOCK.into(), &md, ""),
        Lang::MarkdownInline => (tree_sitter_md::INLINE_LANGUAGE.into(), tree_sitter_md::HIGHLIGHT_QUERY_INLINE.into(), tree_sitter_md::INJECTION_QUERY_INLINE, ""),
        Lang::Html => (tree_sitter_html::LANGUAGE.into(), tree_sitter_html::HIGHLIGHTS_QUERY.into(), tree_sitter_html::INJECTIONS_QUERY, ""),
        Lang::Css => (tree_sitter_css::LANGUAGE.into(), tree_sitter_css::HIGHLIGHTS_QUERY.into(), "", ""),
        Lang::Bash => (tree_sitter_bash::LANGUAGE.into(), tree_sitter_bash::HIGHLIGHT_QUERY.into(), "", ""),
        Lang::Yaml => (tree_sitter_yaml::LANGUAGE.into(), tree_sitter_yaml::HIGHLIGHTS_QUERY.into(), "", ""),
        Lang::Toml => (tree_sitter_toml_ng::LANGUAGE.into(), tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into(), "", ""),
        Lang::Go => (tree_sitter_go::LANGUAGE.into(), tree_sitter_go::HIGHLIGHTS_QUERY.into(), "", ""),
        Lang::C => (tree_sitter_c::LANGUAGE.into(), tree_sitter_c::HIGHLIGHT_QUERY.into(), "", ""),
        Lang::Cpp => (tree_sitter_cpp::LANGUAGE.into(), cpp_c(), "", ""),
        Lang::Java => (tree_sitter_java::LANGUAGE.into(), tree_sitter_java::HIGHLIGHTS_QUERY.into(), "", ""),
        Lang::Diff => (tree_sitter_diff::LANGUAGE.into(), DIFF.into(), "", ""),
    };
    Sources { language, highlights, injections: injections.to_string(), locals }
}

fn make(lang: Lang) -> Option<HighlightConfiguration> {
    let Sources { language, highlights, injections, locals } = sources(lang);
    let mut c = match HighlightConfiguration::new(language, lang.name(), &highlights, &injections, locals) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("nova-syntax: {} does not load: {err}", lang.name());
            return None;
        }
    };
    c.configure(&names());
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_loads() {
        for lang in Lang::ALL {
            assert!(config(lang).is_some(), "{lang:?}");
        }
    }
}

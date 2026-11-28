// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Formatting code for NovaOS, behind one trait ([`Formatter`]) with
//! adapters: formatters compiled in — dprint's JSON, Markdown (its code
//! blocks formatted by their own languages), TOML and JavaScript/
//! TypeScript, malva's CSS, pretty_yaml, markup_fmt's HTML (its `<style>`
//! and `<script>` by CSS and JS) — and those installed on the system,
//! started as processes (rustfmt, ruff or black, shfmt, gofmt,
//! clang-format), which read the project's own settings
//! (`rustfmt.toml`, `pyproject.toml`; rustfmt gets the edition of the
//! file's package, `edition`). A new formatter is a new adapter.
//!
//! Formatting blocks (a process may run for a while): the caller runs it
//! on a thread of its own, and may stop it ([`Stop`]). Nothing stops it by
//! a clock: a formatter at work on a big file runs as long as it needs.

mod builtin;
mod edition;
mod external;
mod stop;

pub use stop::Stop;

use nova_syntax::Lang;
use std::path::Path;

/// How a text is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    /// Spaces of one step of indent (or the width of a tab).
    pub indent: usize,
    pub tabs: bool,
    /// The line length to keep to.
    pub width: usize,
}

impl Default for Style {
    fn default() -> Self {
        Self { indent: 4, tabs: false, width: 100 }
    }
}

/// A formatter of one language.
pub trait Formatter: Send + Sync {
    /// Its name, for messages («rustfmt», «dprint»).
    fn name(&self) -> &str;
    /// `text` (of the file at `path`, if it has one) formatted; Err says
    /// why it could not be (a syntax error, the formatter's own words).
    /// `stop` ends a formatter that runs as a process when the caller
    /// stops waiting for it (those compiled in finish what they began).
    fn format(&self, text: &str, path: Option<&Path>, style: &Style, stop: &Stop) -> Result<String, String>;
}

/// The formatter of `lang`: the built-in one, else one installed; Err
/// names what would format it when nothing does.
pub fn for_lang(lang: Lang) -> Result<Box<dyn Formatter>, String> {
    if let Some(f) = builtin::for_lang(lang) {
        return Ok(f);
    }
    external::for_lang(lang)
}

/// `text` in `lang` formatted.
pub fn format(lang: Lang, text: &str, path: Option<&Path>, style: &Style, stop: &Stop) -> Result<String, String> {
    for_lang(lang)?.format(text, path, style, stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_find_their_formatters() {
        for lang in [Lang::Json, Lang::Markdown, Lang::Toml, Lang::JavaScript, Lang::TypeScript, Lang::Tsx, Lang::Css, Lang::Yaml, Lang::Html] {
            assert!(builtin::for_lang(lang).is_some(), "{lang:?} is built in");
        }
        assert!(for_lang(Lang::Diff).is_err(), "nothing formats a diff");
    }
}

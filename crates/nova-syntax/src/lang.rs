// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The languages NovaOS knows, and which one a file is in: by its name
//! (`Cargo.lock`, `.bashrc`), its extension, else its `#!` line; and a
//! code fence's word (`rs`, `py`, `shell`…) in Markdown.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    Json,
    Markdown,
    /// Markdown's inline text (emphasis, links, code), inside Markdown.
    MarkdownInline,
    Html,
    Css,
    Bash,
    Yaml,
    Toml,
    Go,
    C,
    Cpp,
    Java,
    Diff,
}

impl Lang {
    pub const ALL: [Lang; 18] = [
        Lang::Rust,
        Lang::Python,
        Lang::JavaScript,
        Lang::TypeScript,
        Lang::Tsx,
        Lang::Json,
        Lang::Markdown,
        Lang::MarkdownInline,
        Lang::Html,
        Lang::Css,
        Lang::Bash,
        Lang::Yaml,
        Lang::Toml,
        Lang::Go,
        Lang::C,
        Lang::Cpp,
        Lang::Java,
        Lang::Diff,
    ];

    /// Its name as people call it (the editor's footer).
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::Python => "Python",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript => "TypeScript",
            Lang::Tsx => "TSX",
            Lang::Json => "JSON",
            Lang::Markdown | Lang::MarkdownInline => "Markdown",
            Lang::Html => "HTML",
            Lang::Css => "CSS",
            Lang::Bash => "Shell",
            Lang::Yaml => "YAML",
            Lang::Toml => "TOML",
            Lang::Go => "Go",
            Lang::C => "C",
            Lang::Cpp => "C++",
            Lang::Java => "Java",
            Lang::Diff => "Diff",
        }
    }

    /// The language a word names: a fence's info word, an injection's
    /// language, an extension.
    pub fn from_word(word: &str) -> Option<Lang> {
        let w = word.trim().to_ascii_lowercase();
        Some(match w.as_str() {
            "rust" | "rs" => Lang::Rust,
            "python" | "py" | "python3" | "pyi" => Lang::Python,
            "javascript" | "js" | "mjs" | "cjs" | "jsx" | "node" => Lang::JavaScript,
            "typescript" | "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "json" | "jsonc" | "json5" | "geojson" => Lang::Json,
            "markdown" | "md" | "mdx" => Lang::Markdown,
            "markdown_inline" => Lang::MarkdownInline,
            "html" | "htm" | "xhtml" | "xml" | "svg" | "vue" => Lang::Html,
            "css" | "scss" | "less" => Lang::Css,
            "bash" | "sh" | "shell" | "zsh" | "console" | "shellscript" | "ksh" | "dash" => Lang::Bash,
            "yaml" | "yml" => Lang::Yaml,
            "toml" => Lang::Toml,
            "go" | "golang" => Lang::Go,
            "c" | "h" => Lang::C,
            "cpp" | "c++" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Lang::Cpp,
            "java" => Lang::Java,
            "diff" | "patch" => Lang::Diff,
            _ => return None,
        })
    }

    /// The language of a file, by its name, else its `#!` line (`first`).
    pub fn of_file(path: &Path, first: &str) -> Option<Lang> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let by_name = match name.as_str() {
            "cargo.lock" | "pipfile" | "poetry.lock" | "pyproject.toml" => Some(Lang::Toml),
            ".bashrc" | ".bash_profile" | ".bash_aliases" | ".profile" | ".zshrc" | ".zprofile" | "pkgbuild" | ".xprofile" | ".envrc" => Some(Lang::Bash),
            "package.json" | "tsconfig.json" | ".prettierrc" | ".eslintrc" => Some(Lang::Json),
            _ => None,
        };
        if by_name.is_some() {
            return by_name;
        }
        if let Some(lang) = path.extension().and_then(|e| Lang::from_word(&e.to_string_lossy())) {
            return Some(lang);
        }
        let line = first.strip_prefix("#!")?;
        let mut words = line.split_whitespace();
        let mut prog = words.next()?.rsplit('/').next()?;
        if prog == "env" {
            prog = words.find(|w| !w.starts_with('-'))?;
        }
        match prog {
            p if p.starts_with("python") => Some(Lang::Python),
            "sh" | "bash" | "zsh" | "dash" | "ksh" => Some(Lang::Bash),
            "node" | "deno" | "bun" => Some(Lang::JavaScript),
            _ => None,
        }
    }

    /// How a line comment starts, for ⌘/; None where there is none.
    pub fn line_comment(self) -> Option<&'static str> {
        match self {
            Lang::Rust | Lang::JavaScript | Lang::TypeScript | Lang::Tsx | Lang::Go | Lang::C | Lang::Cpp | Lang::Java | Lang::Json => Some("//"),
            Lang::Python | Lang::Bash | Lang::Yaml | Lang::Toml => Some("#"),
            _ => None,
        }
    }

    /// How a block comment opens and closes (HTML, CSS, Markdown).
    pub fn block_comment(self) -> Option<(&'static str, &'static str)> {
        match self {
            Lang::Html | Lang::Markdown | Lang::MarkdownInline => Some(("<!--", "-->")),
            Lang::Css => Some(("/*", "*/")),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_say_their_language() {
        let of = |p: &str, first: &str| Lang::of_file(Path::new(p), first);
        assert_eq!(of("/p/main.rs", ""), Some(Lang::Rust));
        assert_eq!(of("/p/Cargo.TOML", ""), Some(Lang::Toml));
        assert_eq!(of("/p/Cargo.lock", ""), Some(Lang::Toml));
        assert_eq!(of("/home/u/.bashrc", ""), Some(Lang::Bash));
        assert_eq!(of("/p/App.tsx", ""), Some(Lang::Tsx));
        assert_eq!(of("/p/README.md", ""), Some(Lang::Markdown));
        assert_eq!(of("/p/run", "#!/usr/bin/env python3\n"), Some(Lang::Python));
        assert_eq!(of("/p/go", "#!/bin/sh -e"), Some(Lang::Bash));
        assert_eq!(of("/p/x", "#!/usr/bin/env -S node --flag"), Some(Lang::JavaScript));
        assert_eq!(of("/p/notes.txt", "hello"), None);
        assert_eq!(Lang::from_word(" Shell "), Some(Lang::Bash));
        assert_eq!(Lang::Rust.line_comment(), Some("//"));
        assert_eq!(Lang::Html.block_comment(), Some(("<!--", "-->")));
    }
}

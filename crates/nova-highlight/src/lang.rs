// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The languages the highlighter knows: a fence's word (`rs`, `py`,
//! `shell`…) to its rules — a [`Spec`] table for the lexer, or one of the
//! line-based rules.

use crate::Kind;

/// How a language is highlighted.
pub(super) enum Rules {
    Code(&'static Spec),
    Diff,
    /// `key: value` / `key = value` files; `sections`: `[table]` headers (TOML, INI).
    Keyed { sections: bool },
    Markdown,
    /// HTML, XML, SVG.
    Markup,
}

/// The lexer's table for one language.
pub(super) struct Spec {
    pub line: &'static [&'static str],
    pub block: Option<(&'static str, &'static str)>,
    pub quotes: &'static [char],
    /// Strings that may span lines (`"""`, `` ` ``).
    pub long: &'static [&'static str],
    /// Quotes of `quotes` whose strings may span lines too, escapes and
    /// all (Rust's `"`): one not closed on its line goes on to the next.
    pub spanning: &'static [&'static str],
    pub keywords: &'static [&'static str],
    pub types: &'static [&'static str],
    pub literals: &'static [&'static str],
    /// Words starting with a capital are types.
    pub caps: bool,
    /// A string or word before `:` is a key (JSON, JS objects, CSS).
    pub keys: bool,
    /// `$VAR` (shell).
    pub vars: bool,
    /// Keywords in any case (SQL).
    pub fold_case: bool,
    /// `word!` is a macro (Rust).
    pub macros: bool,
    /// `'a` is a lifetime, not a character (Rust).
    pub lifetimes: bool,
    /// What starts an attribute or directive (`#[`, `@`, `#include`).
    pub meta: &'static [&'static str],
    /// What the editor's query calls those: Python's decorators are
    /// functions, `#include` and CSS's `@media` keywords.
    pub meta_kind: Kind,
}

const BASE: Spec = Spec {
    line: &[],
    block: None,
    quotes: &['"', '\''],
    long: &[],
    spanning: &[],
    keywords: &[],
    types: &[],
    literals: &["true", "false"],
    caps: false,
    keys: false,
    vars: false,
    fold_case: false,
    macros: false,
    lifetimes: false,
    meta: &[],
    meta_kind: Kind::Attribute,
};

const RUST: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    quotes: &['"', '\''],
    spanning: &["\""],
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
        "type", "unsafe", "use", "where", "while",
    ],
    types: &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str"],
    literals: &["true", "false", "None", "Some", "Ok", "Err"],
    caps: true,
    macros: true,
    lifetimes: true,
    meta: &["#["],
    ..BASE
};

const PYTHON: Spec = Spec {
    line: &["#"],
    long: &["\"\"\"", "'''"],
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
        "while", "with", "yield", "match", "case",
    ],
    types: &["int", "str", "float", "bool", "list", "dict", "set", "tuple", "bytes", "self", "cls"],
    literals: &["True", "False", "None"],
    caps: true,
    meta: &["@"],
    meta_kind: Kind::Function,
    ..BASE
};

const JS: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    quotes: &['"', '\''],
    long: &["`"],
    keywords: &[
        "async", "await", "break", "case", "catch", "class", "const", "continue", "default", "delete", "do", "else", "export", "extends", "finally", "for", "from", "function", "if", "import", "in", "instanceof", "interface", "let", "new", "of", "return",
        "static", "switch", "this", "throw", "try", "type", "typeof", "var", "void", "while", "yield", "enum", "implements", "private", "public", "readonly", "as",
    ],
    types: &["string", "number", "boolean", "any", "unknown", "never", "object", "void"],
    literals: &["true", "false", "null", "undefined", "NaN"],
    caps: true,
    keys: true,
    meta: &["@"],
    ..BASE
};

const GO: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    quotes: &['"', '\''],
    long: &["`"],
    keywords: &[
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var",
    ],
    types: &["int", "int64", "int32", "uint", "uint8", "uint64", "byte", "rune", "string", "bool", "float64", "float32", "error", "any"],
    literals: &["true", "false", "nil", "iota"],
    caps: true,
    ..BASE
};

const C: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    keywords: &[
        "auto", "break", "case", "catch", "class", "const", "constexpr", "continue", "default", "delete", "do", "else", "enum", "explicit", "extern", "for", "friend", "goto", "if", "inline", "namespace", "new", "operator", "private", "protected", "public",
        "return", "sizeof", "static", "struct", "switch", "template", "this", "throw", "try", "typedef", "typename", "union", "using", "virtual", "volatile", "while", "int", "char", "void", "long", "short", "unsigned", "signed", "float", "double",
        "bool",
    ],
    types: &["size_t", "uint8_t", "uint32_t", "uint64_t", "int32_t", "int64_t", "std", "string", "vector"],
    literals: &["true", "false", "NULL", "nullptr"],
    meta: &["#"],
    meta_kind: Kind::Keyword,
    ..BASE
};

const JAVA: Spec = Spec {
    line: &["//"],
    block: Some(("/*", "*/")),
    keywords: &[
        "abstract", "break", "case", "catch", "class", "const", "continue", "default", "do", "else", "enum", "extends", "final", "finally", "for", "fun", "if", "implements", "import", "interface", "new", "package", "private", "protected", "public",
        "return", "static", "super", "switch", "this", "throw", "throws", "try", "val", "var", "void", "while", "int", "long", "boolean", "double", "float", "char",
    ],
    literals: &["true", "false", "null"],
    caps: true,
    meta: &["@"],
    ..BASE
};

const SHELL: Spec = Spec {
    line: &["#"],
    keywords: &[
        "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "exit", "export", "local", "readonly", "set", "unset", "echo", "cd", "source", "sudo", "exec", "eval", "trap", "shift",
    ],
    literals: &["true", "false"],
    vars: true,
    ..BASE
};

const SQL: Spec = Spec {
    line: &["--"],
    block: Some(("/*", "*/")),
    quotes: &['\''],
    keywords: &[
        "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "add", "index", "join", "left", "right", "inner", "outer", "on", "as", "group", "by", "order", "limit",
        "offset", "having", "distinct", "union", "all", "primary", "key", "foreign", "references", "default", "null", "is", "in", "like", "between", "case", "when", "then", "else", "end", "count", "sum", "avg", "min", "max", "exists", "with", "returning",
        "asc", "desc", "integer", "text", "varchar", "boolean", "timestamp", "serial",
    ],
    literals: &["true", "false"],
    fold_case: true,
    ..BASE
};

const JSON: Spec = Spec { quotes: &['"'], literals: &["true", "false", "null"], keys: true, line: &["//"], ..BASE };

const CSS: Spec = Spec {
    block: Some(("/*", "*/")),
    keywords: &["important", "inherit", "initial", "none", "auto"],
    keys: true,
    meta: &["@"],
    meta_kind: Kind::Keyword,
    ..BASE
};

/// The fence's word as the highlighter names it (`rs` → `rust`).
pub fn canonical(lang: &str) -> String {
    let l = lang.trim().to_ascii_lowercase();
    match l.as_str() {
        "rs" => "rust",
        "py" | "python3" => "python",
        "javascript" | "jsx" | "mjs" | "cjs" | "node" => "js",
        "typescript" | "tsx" => "ts",
        "golang" => "go",
        "c++" | "cc" | "cxx" | "hpp" | "h" => "cpp",
        "sh" | "shell" | "zsh" | "console" | "shellscript" => "bash",
        "yml" => "yaml",
        "patch" => "diff",
        "markdown" => "md",
        "htm" | "xhtml" => "html",
        "kt" | "kotlin" => "java",
        "jsonc" | "json5" => "json",
        "scss" | "less" => "css",
        "ini" | "conf" | "cfg" | "properties" | "env" | "dotenv" => "ini",
        other => other,
    }
    .to_string()
}

pub(super) fn rules(lang: &str) -> Option<Rules> {
    Some(match canonical(lang).as_str() {
        "rust" => Rules::Code(&RUST),
        "python" => Rules::Code(&PYTHON),
        "js" | "ts" => Rules::Code(&JS),
        "go" => Rules::Code(&GO),
        "c" | "cpp" => Rules::Code(&C),
        "java" => Rules::Code(&JAVA),
        "bash" | "fish" => Rules::Code(&SHELL),
        "sql" => Rules::Code(&SQL),
        "json" => Rules::Code(&JSON),
        "css" => Rules::Code(&CSS),
        "diff" => Rules::Diff,
        "yaml" => Rules::Keyed { sections: false },
        "toml" | "ini" => Rules::Keyed { sections: true },
        "md" => Rules::Markdown,
        "html" | "xml" | "svg" | "vue" => Rules::Markup,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fence_words_name_their_language() {
        for (word, name) in [("RS", "rust"), ("py", "python"), ("tsx", "ts"), ("zsh", "bash"), ("yml", "yaml"), ("patch", "diff"), ("c++", "cpp"), ("kotlin", "java")] {
            assert_eq!(canonical(word), name, "{word}");
        }
        assert!(matches!(rules("toml"), Some(Rules::Keyed { sections: true })));
        assert!(matches!(rules("svg"), Some(Rules::Markup)));
        assert!(rules("mermaid").is_none(), "a diagram is not highlighted");
    }
}

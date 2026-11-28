// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The formatters compiled in: dprint's plugins used as libraries (JSON,
//! Markdown, TOML, JavaScript/TypeScript), malva (CSS), pretty_yaml and
//! markup_fmt (HTML). Markdown's code blocks and HTML's `<style>` and
//! `<script>` are formatted by their own languages' formatters here.

use crate::{Formatter, Stop, Style};
use nova_syntax::Lang;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

pub(crate) fn for_lang(lang: Lang) -> Option<Box<dyn Formatter>> {
    Some(match lang {
        Lang::Json => Box::new(Json),
        Lang::Markdown => Box::new(Markdown),
        Lang::Toml => Box::new(Toml),
        Lang::JavaScript => Box::new(Script("js")),
        Lang::TypeScript => Box::new(Script("ts")),
        Lang::Tsx => Box::new(Script("tsx")),
        Lang::Css => Box::new(Css),
        Lang::Yaml => Box::new(Yaml),
        Lang::Html => Box::new(Html),
        _ => return None,
    })
}

/// dprint's answer: None means the text is formatted already.
fn same(text: &str, out: Option<String>) -> String {
    out.unwrap_or_else(|| text.to_string())
}

fn path_or(path: Option<&Path>, ext: &str) -> PathBuf {
    path.map_or_else(|| PathBuf::from(format!("file.{ext}")), Path::to_path_buf)
}

struct Json;

impl Formatter for Json {
    fn name(&self) -> &str {
        "dprint"
    }
    fn format(&self, text: &str, path: Option<&Path>, s: &Style, _: &Stop) -> Result<String, String> {
        let c = dprint_plugin_json::configuration::ConfigurationBuilder::new().indent_width(s.indent as u8).use_tabs(s.tabs).line_width(s.width as u32).build();
        dprint_plugin_json::format_text(&path_or(path, "json"), text, &c).map(|o| same(text, o)).map_err(|e| e.to_string())
    }
}

struct Toml;

impl Formatter for Toml {
    fn name(&self) -> &str {
        "dprint"
    }
    fn format(&self, text: &str, path: Option<&Path>, s: &Style, _: &Stop) -> Result<String, String> {
        let c = dprint_plugin_toml::configuration::ConfigurationBuilder::new().indent_width(s.indent as u8).use_tabs(s.tabs).line_width(s.width as u32).build();
        dprint_plugin_toml::format_text(&path_or(path, "toml"), text, &c).map(|o| same(text, o)).map_err(|e| e.to_string())
    }
}

/// JavaScript, TypeScript or TSX (by the extension it formats as).
struct Script(&'static str);

impl Formatter for Script {
    fn name(&self) -> &str {
        "dprint"
    }
    fn format(&self, text: &str, path: Option<&Path>, s: &Style, _: &Stop) -> Result<String, String> {
        script(text, path, self.0, s)
    }
}

fn script(text: &str, path: Option<&Path>, ext: &str, s: &Style) -> Result<String, String> {
    use dprint_plugin_typescript::{configuration::ConfigurationBuilder, format_text, FormatTextOptions};
    let c = ConfigurationBuilder::new().indent_width(s.indent as u8).use_tabs(s.tabs).line_width(s.width as u32).build();
    let path = path_or(path, ext);
    format_text(FormatTextOptions { path: &path, extension: Some(ext), text: text.to_string(), config: &c, external_formatter: None }).map(|o| same(text, o)).map_err(|e| e.to_string())
}

struct Markdown;

impl Formatter for Markdown {
    fn name(&self) -> &str {
        "dprint"
    }
    fn format(&self, text: &str, _: Option<&Path>, s: &Style, stop: &Stop) -> Result<String, String> {
        let c = dprint_plugin_markdown::configuration::ConfigurationBuilder::new().line_width(s.width as u32).build();
        // A code block by its language, as far as one here formats it; an
        // error in it leaves it as it is.
        let code = |tag: &str, code: &str, width: u32| -> Result<Option<String>, dprint_plugin_markdown::FormatError> {
            let Some(f) = Lang::from_word(tag).and_then(for_lang) else { return Ok(None) };
            let style = Style { width: width as usize, ..*s };
            Ok(f.format(code, None, &style, stop).ok().filter(|out| out != code))
        };
        dprint_plugin_markdown::format_text(text, &c, code).map(|o| same(text, o)).map_err(|e| e.to_string())
    }
}

struct Css;

impl Formatter for Css {
    fn name(&self) -> &str {
        "malva"
    }
    fn format(&self, text: &str, path: Option<&Path>, s: &Style, _: &Stop) -> Result<String, String> {
        let syntax = match path.and_then(|p| p.extension()).and_then(|e| e.to_str()) {
            Some("scss") => malva::Syntax::Scss,
            Some("less") => malva::Syntax::Less,
            _ => malva::Syntax::Css,
        };
        css(text, syntax, s)
    }
}

fn css(text: &str, syntax: malva::Syntax, s: &Style) -> Result<String, String> {
    let mut o = malva::config::FormatOptions::default();
    (o.layout.indent_width, o.layout.use_tabs, o.layout.print_width) = (s.indent, s.tabs, s.width);
    malva::format_text(text, syntax, &o).map_err(|e| e.to_string())
}

struct Yaml;

impl Formatter for Yaml {
    fn name(&self) -> &str {
        "pretty_yaml"
    }
    fn format(&self, text: &str, _: Option<&Path>, s: &Style, _: &Stop) -> Result<String, String> {
        let mut o = pretty_yaml::config::FormatOptions::default();
        (o.layout.indent_width, o.layout.print_width) = (s.indent, s.width);
        pretty_yaml::format_text(text, &o).map_err(|e| e.to_string())
    }
}

/// The closure as markup_fmt wants it: for text of any lifetime.
fn embedded_fn<F: for<'a> FnMut(&'a str, markup_fmt::Hints) -> Result<Cow<'a, str>, anyhow::Error>>(f: F) -> F {
    f
}

struct Html;

impl Formatter for Html {
    fn name(&self) -> &str {
        "markup_fmt"
    }
    fn format(&self, text: &str, path: Option<&Path>, s: &Style, _: &Stop) -> Result<String, String> {
        let lang = match path.and_then(|p| p.extension()).and_then(|e| e.to_str()) {
            Some("xml" | "svg") => markup_fmt::Language::Xml,
            Some("vue") => markup_fmt::Language::Vue,
            _ => markup_fmt::Language::Html,
        };
        let mut o = markup_fmt::config::FormatOptions::default();
        (o.layout.indent_width, o.layout.use_tabs, o.layout.print_width) = (s.indent, s.tabs, s.width);
        // `<style>` and `<script>` by CSS and JS; anything else as it is.
        let embedded = embedded_fn(|code, hints| {
            let style = Style { width: hints.print_width, ..*s };
            let out = match hints.ext {
                "css" | "scss" | "less" => css(code, malva::Syntax::Css, &style),
                "js" | "mjs" | "ts" | "tsx" | "jsx" => script(code, None, hints.ext, &style),
                "json" => Json.format(code, None, &style, &Stop::default()),
                _ => return Ok(Cow::Borrowed(code)),
            };
            Ok(out.map_or(Cow::Borrowed(code), Cow::Owned))
        });
        markup_fmt::format_text(text, lang, &o, embedded).map_err(|e| format!("{e:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(lang: Lang, text: &str, s: Style) -> String {
        for_lang(lang).unwrap().format(text, None, &s, &Stop::default()).unwrap()
    }

    const TWO: Style = Style { indent: 2, tabs: false, width: 80 };

    #[test]
    fn json_toml_and_yaml() {
        assert_eq!(fmt(Lang::Json, "{\"a\":1,\"b\":[1,2]}", TWO), "{ \"a\": 1, \"b\": [1, 2] }\n");
        assert_eq!(fmt(Lang::Json, "{\n\"a\":1,\n\"b\":2}", TWO), "{\n  \"a\": 1,\n  \"b\": 2\n}\n", "a multi-line object stays one");
        assert!(for_lang(Lang::Json).unwrap().format("{\"a\":", None, &TWO, &Stop::default()).is_err(), "a syntax error says so");
        assert_eq!(fmt(Lang::Toml, "[package]\nname=\"x\"\n", TWO), "[package]\nname = \"x\"\n");
        assert_eq!(fmt(Lang::Yaml, "a:   1\nb:\n    - x\n", TWO), "a: 1\nb:\n  - x\n");
    }

    #[test]
    fn scripts_and_styles() {
        assert_eq!(fmt(Lang::TypeScript, "const x:number=1;function f( a ){return a}", TWO), "const x: number = 1;\nfunction f(a) {\n  return a;\n}\n");
        assert_eq!(fmt(Lang::Css, "a{color:red;margin:0}", TWO), "a {\n  color: red;\n  margin: 0;\n}\n");
    }

    #[test]
    fn markdown_formats_its_code_and_html_its_style() {
        let md = fmt(Lang::Markdown, "#  Title\n\n* one\n* two\n\n```json\n{\"a\":1}\n```\n", TWO);
        assert!(md.starts_with("# Title\n\n- one\n- two\n"), "{md}");
        assert!(md.contains("{ \"a\": 1 }"), "the JSON block formatted: {md}");
        let html = fmt(Lang::Html, "<div><p>hi</p><style>a{color:red}</style></div>", TWO);
        assert!(html.contains("color: red;"), "the style formatted: {html}");
    }
}

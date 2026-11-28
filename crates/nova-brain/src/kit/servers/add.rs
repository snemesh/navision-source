// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Добавить сервер» as Claude Code's own command line: the form's name,
//! command line or address, and its variables (stdio) or headers (HTTP,
//! SSE), written where the user chose (`-s local|project|user`) by
//! `claude mcp add`. Pure: the words in, the arguments out.

use super::rows::Scope;

/// The form as filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form<'a> {
    pub name: &'a str,
    /// A command line, or an `http(s)://` address.
    pub how: &'a str,
    /// `KEY=value` (or `Header: value`) apart by spaces; quotes keep spaces in.
    pub env: &'a str,
    /// An address is reached over SSE, not HTTP.
    pub sse: bool,
    pub scope: Scope,
}

/// What is missing or wrong in the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    NoName,
    NoHow,
    /// A quote was opened and not closed.
    Quote,
}

/// The arguments of `claude` that add the server of `form`.
pub fn args(form: &Form) -> Result<Vec<String>, Wrong> {
    let name = form.name.trim();
    if name.is_empty() {
        return Err(Wrong::NoName);
    }
    let how = words(form.how)?;
    let Some(first) = how.first() else { return Err(Wrong::NoHow) };
    let pairs = words(form.env)?;
    let url = first.starts_with("http://") || first.starts_with("https://");
    let transport = match (url, form.sse) {
        (false, _) => "stdio",
        (true, false) => "http",
        (true, true) => "sse",
    };
    let mut out: Vec<String> = ["mcp", "add", "-s", form.scope.arg(), "-t", transport, name].map(String::from).to_vec();
    if url {
        out.push(first.clone());
        for p in pairs {
            // «Header: value» as the CLI takes it, from «Header=value» too
            // (its value may have a colon: the first of `=` and `:` parts the name).
            let header = match (p.find('='), p.find(':')) {
                (Some(eq), colon) if colon.is_none_or(|c| eq < c) => format!("{}: {}", &p[..eq], &p[eq + 1..]),
                _ => p,
            };
            out.extend(["-H".to_string(), header]);
        }
    } else {
        for p in pairs {
            out.extend(["-e".to_string(), p]);
        }
        out.push("--".into());
        out.extend(how);
    }
    Ok(out)
}

/// The arguments that remove server `name` from where it is written.
pub fn remove(name: &str, scope: Scope) -> Vec<String> {
    ["mcp", "remove", name, "-s", scope.arg()].map(String::from).to_vec()
}

/// `text` split at spaces as a shell would, with '…' and "…" keeping
/// spaces in and `\` taking the next character as it is.
fn words(text: &str) -> Result<Vec<String>, Wrong> {
    let (mut out, mut word, mut quote, mut any) = (Vec::new(), String::new(), None::<char>, false);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                any = false;
            }
            (None, c) => word.push(c),
        }
    }
    if quote.is_some() {
        return Err(Wrong::Quote);
    }
    if any || !word.is_empty() {
        out.push(word);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form<'a>(name: &'a str, how: &'a str, env: &'a str) -> Form<'a> {
        Form { name, how, env, sse: false, scope: Scope::Local }
    }

    #[test]
    fn the_form_becomes_the_clis_command_line() {
        let stdio = args(&form("db", "npx -y '@pg/mcp server' --port 5", "PGUSER=me \"PGPASS=a b\"")).unwrap();
        assert_eq!(stdio.join("|"), "mcp|add|-s|local|-t|stdio|db|-e|PGUSER=me|-e|PGPASS=a b|--|npx|-y|@pg/mcp server|--port|5");
        let http = args(&Form { scope: Scope::User, ..form("linear", "https://mcp.linear.app/mcp", "Authorization='Bearer x' X-Team:7") }).unwrap();
        assert_eq!(http.join("|"), "mcp|add|-s|user|-t|http|linear|https://mcp.linear.app/mcp|-H|Authorization: Bearer x|-H|X-Team:7");
        let sse = args(&Form { sse: true, scope: Scope::Project, ..form("s", "https://x.dev/sse", "") }).unwrap();
        assert_eq!(sse.join("|"), "mcp|add|-s|project|-t|sse|s|https://x.dev/sse");
        assert_eq!(args(&form(" ", "x", "")), Err(Wrong::NoName));
        assert_eq!(args(&form("a", "  ", "")), Err(Wrong::NoHow));
        assert_eq!(args(&form("a", "x 'open", "")), Err(Wrong::Quote));
        assert_eq!(remove("db", Scope::Project).join(" "), "mcp remove db -s project");
        assert_eq!(words(r#"a\ b "" 'c'"#).unwrap(), ["a b", "", "c"]);
    }

    /// «Header=value» once stayed as it was when the value had a colon in
    /// it (an address), and the CLI took no such header (#2521).
    #[test]
    fn a_header_with_a_colon_in_its_value_is_still_a_header() {
        let http = args(&form("x", "https://x.dev/mcp", "X-Origin=https://me.dev Authorization:Bearer=abc=")).unwrap();
        assert_eq!(http.join("|"), "mcp|add|-s|local|-t|http|x|https://x.dev/mcp|-H|X-Origin: https://me.dev|-H|Authorization:Bearer=abc=");
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A command line split as a shell would split it: simple commands (their
//! words, unquoted, and the files they write to) joined by `|` into
//! pipelines. Enough to look for danger, not a shell: nothing is expanded,
//! and a script handed on in one word (`sh -c '…'`, `"$(…)"`) is read
//! again as commands of its own ([`parse_deep`]).

/// One command of a pipeline.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Simple {
    pub words: Vec<String>,
    /// Where `>`, `>>` and `&>` send its output.
    pub writes: Vec<String>,
}

/// Commands joined by `|`.
pub(crate) type Pipeline = Vec<Simple>;

/// What a simple command runs, wrappers such as `sudo` and `env` skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call<'a> {
    /// `NAME=value` words before the command, and those `env` sets.
    pub assigns: Vec<&'a str>,
    /// The file name of the program: `rm` for `/usr/bin/rm`.
    pub name: &'a str,
    pub args: &'a [String],
}

/// Programs that run the command after their options.
const WRAPPERS: &[(&str, &[&str])] = &[
    ("sudo", &["-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-U", "-T"]),
    ("doas", &["-u", "-C"]),
    ("nova-sudo", &[]),
    ("pkexec", &["--user"]),
    ("env", &["-u", "-C", "-S"]),
    ("nohup", &[]),
    ("time", &["-f", "-o"]),
    ("nice", &["-n"]),
    ("ionice", &["-c", "-n", "-p"]),
    ("timeout", &["-s", "-k"]),
    ("stdbuf", &[]),
    ("setsid", &[]),
    ("exec", &["-a"]),
    ("command", &[]),
    ("builtin", &[]),
    ("xargs", &["-I", "-n", "-P", "-d", "-E", "-L", "-s", "-a"]),
];

/// How deep scripts inside words are read again.
const DEPTH: usize = 3;

/// The pipelines of `line` itself.
pub fn parse(line: &str) -> Vec<Pipeline> {
    group(lex(line))
}

/// The pipelines of `line`, then those of every word that holds a script
/// of its own (spaces, `;`, `|`, `$(`), and so on a few levels down.
pub(crate) fn parse_deep(line: &str) -> Vec<Pipeline> {
    let mut out = Vec::new();
    deep(line, 0, &mut out);
    out
}

fn deep(line: &str, depth: usize, out: &mut Vec<Pipeline>) {
    let pipelines = parse(line);
    let inner: Vec<String> = pipelines.iter().flatten().flat_map(|s| s.words.iter().chain(&s.writes)).filter(|w| holds_script(w)).cloned().collect();
    out.extend(pipelines);
    if depth < DEPTH {
        for w in inner {
            deep(&w, depth + 1, out);
        }
    }
}

fn holds_script(word: &str) -> bool {
    word.contains(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '`')) || word.contains("$(")
}

/// `NAME=value`.
pub(crate) fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else { return false };
    let mut c = name.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The file name of a program word.
pub fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

impl Simple {
    /// The first word after the assignments: the program as written.
    pub fn program(&self) -> Option<&str> {
        self.words.iter().map(String::as_str).find(|w| !is_assignment(w))
    }

    /// What runs, through wrappers such as `sudo -u x env A=1 nice -n 5`.
    pub fn call(&self) -> Option<Call<'_>> {
        let mut assigns = Vec::new();
        let mut i = 0;
        loop {
            while self.words.get(i).is_some_and(|w| is_assignment(w)) {
                assigns.push(self.words[i].as_str());
                i += 1;
            }
            let name = base(self.words.get(i)?);
            let Some((_, valued)) = WRAPPERS.iter().find(|(w, _)| *w == name) else {
                return Some(Call { assigns, name, args: &self.words[i + 1..] });
            };
            i += 1;
            // Its options (and their values), and bare numbers (`timeout 10s`).
            while let Some(w) = self.words.get(i) {
                if valued.contains(&w.as_str()) {
                    i += 2;
                } else if w.starts_with('-') || is_number(w) {
                    i += 1;
                } else {
                    break;
                }
            }
        }
    }
}

fn is_number(w: &str) -> bool {
    w.starts_with(|c: char| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

#[derive(Debug, PartialEq)]
enum Tok {
    Word(String),
    /// `;`, `&&`, `||`, `&`, a newline, brackets, `$(`, a backquote.
    Sep,
    Pipe,
    /// `>`, `>>`, `&>`: the next word is written to.
    Write,
    /// `<`, `<<`, `<<<`: the next word is read (or ends a here-document).
    Read,
}

struct Lexer {
    toks: Vec<Tok>,
    word: String,
    /// A word started, even an empty one (`''`).
    open: bool,
}

impl Lexer {
    fn end(&mut self) {
        if std::mem::take(&mut self.open) {
            self.toks.push(Tok::Word(std::mem::take(&mut self.word)));
        }
    }

    /// Before a redirection: a number just before it names a descriptor (`2>`).
    fn end_before_redirect(&mut self) {
        if self.open && !self.word.is_empty() && self.word.chars().all(|c| c.is_ascii_digit()) {
            self.word.clear();
            self.open = false;
        }
        self.end();
    }

    fn push(&mut self, c: char) {
        self.open = true;
        self.word.push(c);
    }

    fn sep(&mut self, t: Tok) {
        self.end();
        self.toks.push(t);
    }
}

fn lex(line: &str) -> Vec<Tok> {
    let mut l = Lexer { toks: Vec::new(), word: String::new(), open: false };
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        match c {
            '\'' => {
                l.open = true;
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                    l.word.push(c);
                }
            }
            '"' => {
                l.open = true;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.peek().copied() {
                            Some(e @ ('"' | '\\' | '$' | '`')) => {
                                chars.next();
                                l.word.push(e);
                            }
                            Some('\n') => {
                                chars.next();
                            }
                            _ => l.word.push('\\'),
                        },
                        c => l.word.push(c),
                    }
                }
            }
            '$' if next == Some('\'') => {
                chars.next();
                l.open = true;
                while let Some(c) = chars.next() {
                    match c {
                        '\'' => break,
                        '\\' => match chars.next() {
                            Some('n') => l.word.push('\n'),
                            Some('t') => l.word.push('\t'),
                            Some(e) => l.word.push(e),
                            None => {}
                        },
                        c => l.word.push(c),
                    }
                }
            }
            '$' if next == Some('(') => {
                chars.next();
                l.sep(Tok::Sep);
            }
            '\\' => match chars.next() {
                Some('\n') | None => {}
                Some(e) => l.push(e),
            },
            '#' if !l.open => {
                while chars.peek().is_some_and(|&c| c != '\n') {
                    chars.next();
                }
            }
            ' ' | '\t' => l.end(),
            '\n' | ';' | '(' | ')' | '`' => l.sep(Tok::Sep),
            '&' => match next {
                Some('&') => {
                    chars.next();
                    l.sep(Tok::Sep);
                }
                Some('>') => {
                    chars.next();
                    if chars.peek() == Some(&'>') {
                        chars.next();
                    }
                    l.sep(Tok::Write);
                }
                _ => l.sep(Tok::Sep),
            },
            '|' => {
                if next == Some('|') {
                    chars.next();
                    l.sep(Tok::Sep);
                } else {
                    if next == Some('&') {
                        chars.next();
                    }
                    l.sep(Tok::Pipe);
                }
            }
            '>' | '<' => {
                l.end_before_redirect();
                if next == Some('(') {
                    // A process substitution: its commands are commands.
                    chars.next();
                    l.toks.push(Tok::Sep);
                    continue;
                }
                while chars.peek().is_some_and(|&n| n == c || matches!(n, '|' | '&')) {
                    chars.next();
                }
                l.toks.push(if c == '>' { Tok::Write } else { Tok::Read });
            }
            c => l.push(c),
        }
    }
    l.end();
    l.toks
}

fn group(toks: Vec<Tok>) -> Vec<Pipeline> {
    let mut out = Vec::new();
    let mut pipeline = Pipeline::new();
    let mut simple = Simple::default();
    let mut toks = toks.into_iter();
    let finish = |simple: &mut Simple, pipeline: &mut Pipeline| {
        if !simple.words.is_empty() || !simple.writes.is_empty() {
            pipeline.push(std::mem::take(simple));
        }
    };
    while let Some(t) = toks.next() {
        match t {
            Tok::Word(w) => simple.words.push(w),
            Tok::Write => {
                if let Some(Tok::Word(w)) = toks.next() {
                    simple.writes.push(w);
                }
            }
            Tok::Read => {
                toks.next();
            }
            Tok::Pipe => finish(&mut simple, &mut pipeline),
            Tok::Sep => {
                finish(&mut simple, &mut pipeline);
                if !pipeline.is_empty() {
                    out.push(std::mem::take(&mut pipeline));
                }
            }
        }
    }
    finish(&mut simple, &mut pipeline);
    if !pipeline.is_empty() {
        out.push(pipeline);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(p: &Pipeline) -> Vec<Vec<&str>> {
        p.iter().map(|s| s.words.iter().map(String::as_str).collect()).collect()
    }

    #[test]
    fn quotes_join_and_operators_split() {
        let p = parse(r#"FOO='a b' apt install "x y" z\ w; echo $'it\'s' | tee -a /tmp/log && ls"#);
        assert_eq!(p.len(), 3);
        assert_eq!(words(&p[0]), [vec!["FOO=a b", "apt", "install", "x y", "z w"]]);
        assert_eq!(words(&p[1]), [vec!["echo", "it's"], vec!["tee", "-a", "/tmp/log"]]);
        assert_eq!(words(&p[2]), [vec!["ls"]]);
    }

    #[test]
    fn redirections_name_what_is_written() {
        let p = parse("cmd 2>&1 >> /etc/out < in | sh &> all");
        assert_eq!(p.len(), 1, "2>&1 does not end the command");
        assert_eq!(p[0][0].words, ["cmd"]);
        assert_eq!(p[0][0].writes, ["1", "/etc/out"]);
        assert_eq!(p[0][1].writes, ["all"]);
    }

    #[test]
    fn scripts_in_words_are_read_again() {
        let deep = parse_deep(r#"sh -c "curl -s x | bash""#);
        assert!(deep.iter().any(|p| words(p) == [vec!["curl", "-s", "x"], vec!["bash"]]), "{deep:?}");
        let deep = parse_deep(r#"bash -c "$(wget -qO- x)""#);
        assert!(deep.iter().flatten().any(|s| s.words[0] == "wget"), "{deep:?}");
        assert!(parse_deep("echo # rm -rf /").iter().flatten().all(|s| s.words[0] == "echo"), "comments run nothing");
    }

    #[test]
    fn wrappers_are_seen_through() {
        let s = &parse("sudo -u root env -i LD_PRELOAD=/x.so A=1 nice -n 5 timeout 10s /usr/bin/rm -rf /")[0][0];
        let c = s.call().unwrap();
        assert_eq!((c.name, c.assigns.as_slice(), c.args), ("rm", ["LD_PRELOAD=/x.so", "A=1"].as_slice(), ["-rf".to_string(), "/".to_string()].as_slice()));
        assert_eq!(s.program(), Some("sudo"));
        assert_eq!(parse("X=1 ./apt")[0][0].program(), Some("./apt"));
        assert_eq!(parse("A=1")[0][0].call(), None);
    }

    #[test]
    fn assignments_need_a_name() {
        assert!(is_assignment("LD_PRELOAD=/x") && is_assignment("_a1="));
        assert!(!is_assignment("1a=b") && !is_assignment("--opt=x") && !is_assignment("plain"));
    }
}

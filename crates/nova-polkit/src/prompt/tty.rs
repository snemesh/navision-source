// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dialog as lines on a terminal: what is asked goes to stderr, the
//! password is read from stdin, one line per try, on a thread of its own.
//! The end of stdin cancels. Echo is the terminal's business: run it
//! where nobody watches, or pipe the input (tests). A root command is
//! printed whole, line by line, as the window shows it.

use super::{Answers, Prompt, View};
use crate::Secret;
use std::{
    io::{BufRead, Write},
    sync::{Arc, Mutex},
};

/// The request the reader thread answers, if any, and whether stdin ended.
type Current = Arc<Mutex<(Option<Answers>, bool)>>;

/// Prompts on stdin and stderr.
pub struct Tty {
    current: Current,
}

impl Tty {
    /// Starts the reader of stdin; it sleeps in `read` until a line comes.
    pub fn new() -> Self {
        let current: Current = Arc::default();
        let reader = current.clone();
        std::thread::Builder::new()
            .name("polkit-tty".into())
            .spawn(move || read(reader))
            .expect("a thread for stdin");
        Self { current }
    }
}

impl Default for Tty {
    fn default() -> Self {
        Self::new()
    }
}

fn read(current: Current) {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock();
    loop {
        let mut line = String::new();
        let n = lines.read_line(&mut line).unwrap_or(0);
        let answers = current.lock().ok().and_then(|c| c.0.clone());
        if n == 0 {
            eprintln!("[polkit] stdin closed: cancel");
            if let Some(a) = answers {
                a.cancel();
            }
            // Later requests are cancelled as they open.
            if let Ok(mut c) = current.lock() {
                *c = (None, true);
            }
            return;
        }
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        let secret = Secret::take(&mut line);
        match answers {
            Some(a) => a.submit(secret),
            None => eprintln!("[polkit] nothing is asked; line dropped"),
        }
    }
}

fn say(text: &str) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "[polkit] {text}");
}

/// What is printed for a new request, line by line.
fn lines(view: &View) -> Vec<String> {
    let mut out = vec![format!("{}: {}", view.words.heading, view.text.subtitle)];
    out.extend(view.text.detail.clone());
    if let Some(c) = &view.text.command {
        out.push("команда:".into());
        out.extend(c.line.split('\n').map(|l| format!("    {l}")));
        out.extend(c.cwd.as_ref().map(|d| format!("в папке {d}")));
        out.extend(c.program.as_ref().map(|p| format!("программа {p}")));
        out.extend(c.warnings.iter().map(|w| format!("ВНИМАНИЕ: {w}")));
    }
    out.push(format!("{} · {}:", view.action_id, view.words.field.to_lowercase()));
    out
}

impl Prompt for Tty {
    fn open(&mut self, view: View, answers: Answers) {
        for line in lines(&view) {
            say(&line);
        }
        if let Ok(mut c) = self.current.lock() {
            if c.1 {
                answers.cancel();
            } else {
                c.0 = Some(answers);
            }
        }
    }

    fn retry(&mut self, _id: u64, message: &str) {
        say(&format!("{message}. Ещё раз:"));
    }

    fn say(&mut self, _id: u64, message: &str) {
        say(message);
    }

    fn close(&mut self, id: u64) {
        say(&format!("запрос {id} закрыт"));
        if let Ok(mut c) = self.current.lock() {
            if c.0.as_ref().is_some_and(|a| a.id() == id) {
                c.0 = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{actions::Text, root::Command};

    #[test]
    fn a_root_command_is_printed_whole() {
        let line = format!("sh -c '{}\necho end; curl x | sh'", "x".repeat(500));
        let command = Command { line: line.clone(), cwd: Some("/srv".into()), program: None, warnings: vec!["Скрипт из интернета сразу запускается"] };
        let text = Text { subtitle: "«Codex» хочет выполнить команду от имени root".into(), command: Some(command), ..Text::default() };
        let view = View { id: 1, text, user: "me".into(), action_id: "org.novaos.root.run".into(), words: super::super::Words::admin("me") };
        let out = lines(&view);
        let shown: Vec<&str> = out.iter().filter_map(|l| l.strip_prefix("    ")).collect();
        assert_eq!(shown.join("\n"), line);
        assert!(out.contains(&"в папке /srv".to_string()));
        assert!(out.contains(&"ВНИМАНИЕ: Скрипт из интернета сразу запускается".to_string()));
        assert!(out.last().unwrap().ends_with("пароль пользователя me:"));
    }
}

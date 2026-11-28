// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a failed tool call's output says went wrong: the one rule every
//! provider's failures are read by. Each adapter brings its CLI's failure
//! to one shape — the exit code, when there is one, as a first line
//! `Exit code N` (Claude Code's own, [`with_exit_code`]), then what the
//! call printed — and [`read`] picks the line that names the error: not
//! the first line of a command's output, which is often what it printed
//! fine before the step that failed (#1595).

/// The first line of a failed command's output that tells its exit code.
pub const EXIT_CODE: &str = "Exit code ";

/// A failed command's output in the shared shape: its exit code first.
pub fn with_exit_code(code: i64, output: &str) -> String {
    match output.trim() {
        "" => format!("{EXIT_CODE}{code}"),
        body => format!("{EXIT_CODE}{code}\n{body}"),
    }
}

/// A failed call's output, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure<'a> {
    /// The command's exit code, when the output tells one.
    pub code: Option<i64>,
    /// The lines it printed that say something, trimmed.
    pub lines: Vec<&'a str>,
    /// The line that names the error, when one does: a traceback's last
    /// line, else the last line that reads as an error; for a call with
    /// no exit code (a message of a tool, not a command's output) its first
    /// line. None: a command that failed without saying why — tell its code.
    pub error: Option<&'a str>,
}

/// Reads a failed call's `output`.
pub fn read(output: &str) -> Failure<'_> {
    let mut raw: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).collect();
    let code = raw.first().and_then(|l| l.trim().strip_prefix(EXIT_CODE)).and_then(|c| c.trim().parse().ok());
    if code.is_some() {
        raw.remove(0);
    }
    let error = traceback(&raw).or_else(|| raw.iter().rev().find(|l| says_error(l) && !summary(l)).map(|l| l.trim()));
    let lines: Vec<&str> = raw.iter().map(|l| l.trim()).collect();
    let error = error.or_else(|| code.is_none().then(|| lines.first().copied()).flatten());
    Failure { code, lines, error }
}

/// A Python traceback's last line, the exception: the last line after
/// `Traceback (most recent call last):` that is not indented.
fn traceback<'a>(lines: &[&'a str]) -> Option<&'a str> {
    let start = lines.iter().rposition(|l| l.trim_start().starts_with("Traceback (most recent call last)"))?;
    lines[start + 1..].iter().rev().find(|l| !l.starts_with([' ', '\t'])).map(|l| l.trim())
}

/// Whether a line reads as an error of a program: `error: …`,
/// `fatal: …`, `KeyError: …`, `thread 'main' panicked at …`.
fn says_error(line: &str) -> bool {
    let l = line.trim().to_lowercase();
    const STARTS: [&str; 6] = ["error", "fatal", "panic", "e: ", "failed", "failure"];
    const HAS: [&str; 9] = ["error:", "error[", "error (", "exception:", "panicked at", "*** ", "fatal:", "failed:", "fatal error"];
    STARTS.iter().any(|s| l.starts_with(s)) || HAS.iter().any(|s| l.contains(s))
}

/// A compiler's closing line that only counts the errors before it.
fn summary(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("could not compile") || l.contains("aborting due to") || l.contains("previous error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_command_is_told_by_its_error_not_by_what_it_printed_first() {
        let out = "Exit code 1\nrole_models {\"chats\": {\"claude\": \"opus\"}}\nrole_agents null\n['theme', 'accent']\n\
            Traceback (most recent call last):\n  File \"<string>\", line 1, in <module>\n    import json,sys; json.load(sys.stdin)\n\
            json.decoder.JSONDecodeError: Expecting value: line 1 column 1 (char 0)";
        let f = read(out);
        assert_eq!(f.code, Some(1));
        assert_eq!(f.error, Some("json.decoder.JSONDecodeError: Expecting value: line 1 column 1 (char 0)"), "#1595");
        assert_eq!(f.lines.first(), Some(&"role_models {\"chats\": {\"claude\": \"opus\"}}"));
    }

    #[test]
    fn the_error_is_the_last_line_that_reads_as_one() {
        let git = "Exit code 128\nAuthor identity unknown\n\n*** Please tell me who you are.\n\nfatal: unable to auto-detect email address";
        assert_eq!(read(git).error, Some("fatal: unable to auto-detect email address"));
        let cargo = "Exit code 101\n   Compiling a v0.1.0\nerror[E0308]: mismatched types\n  --> src/a.rs:1:1\nerror: could not compile `a` due to 1 previous error";
        assert_eq!(read(cargo).error, Some("error[E0308]: mismatched types"), "a compiler's count is not the error");
        assert_eq!(read("Exit code 2\nmake: *** No rule to make target").error, Some("make: *** No rule to make target"));
    }

    #[test]
    fn a_command_that_says_no_error_is_told_by_its_code() {
        assert_eq!(read("Exit code 1"), Failure { code: Some(1), lines: vec![], error: None });
        let f = read("Exit code 1\nsdb 111G\nsdc 2T");
        assert_eq!((f.code, f.error), (Some(1), None), "what it printed fine is not why it failed");
    }

    #[test]
    fn a_tool_with_no_exit_code_is_told_by_its_first_line() {
        let f = read("String to replace not found in file.\nString: foo");
        assert_eq!((f.code, f.error), (None, Some("String to replace not found in file.")));
        assert_eq!(read("").error, None);
    }

    #[test]
    fn the_shared_shape_puts_the_code_first() {
        assert_eq!(with_exit_code(2, "no such file\n"), "Exit code 2\nno such file");
        assert_eq!(with_exit_code(137, " "), "Exit code 137");
        assert_eq!(read(&with_exit_code(2, "ls: x: No such file")).code, Some(2));
    }
}

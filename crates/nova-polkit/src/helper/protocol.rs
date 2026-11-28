// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The lines `polkit-agent-helper-1` writes, as polkit 127 has them: PAM's
//! questions and messages, then `SUCCESS` or `FAILURE`. The text after a
//! keyword is escaped the way `g_strescape` does it (non-ASCII bytes as
//! octal `\NNN`), so a Russian PAM prompt arrives as `\320\237…`.

/// One line from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// PAM asks for something secret (the password); the answer is one line.
    Secret(String),
    /// PAM asks for something that may be shown as typed (rare: a user name).
    Visible(String),
    /// PAM reports a problem ("Account locked").
    Error(String),
    /// PAM says something (a fingerprint reader waits).
    Info(String),
    /// The password was right and polkitd has been told.
    Success,
    /// It was not, or the helper could not do its work.
    Failure,
    /// Something this agent does not know; ignored.
    Unknown(String),
}

/// Reads one line (without its newline).
pub fn parse(line: &str) -> Line {
    let line = line.strip_suffix('\r').unwrap_or(line);
    for (key, make) in [
        ("PAM_PROMPT_ECHO_OFF", Line::Secret as fn(String) -> Line),
        ("PAM_PROMPT_ECHO_ON", Line::Visible),
        ("PAM_ERROR_MSG", Line::Error),
        ("PAM_TEXT_INFO", Line::Info),
    ] {
        if let Some(rest) = line.strip_prefix(key).and_then(|r| r.strip_prefix(' ').or(r.is_empty().then_some(""))) {
            return make(unescape(rest));
        }
    }
    // polkit's own agent library matches these by prefix too.
    if line.starts_with("SUCCESS") {
        Line::Success
    } else if line.starts_with("FAILURE") {
        Line::Failure
    } else {
        Line::Unknown(line.to_owned())
    }
}

/// Undoes `g_strescape` (what `g_strcompress` does): `\n`-style escapes,
/// octal bytes, and a backslash before anything else stands for that thing.
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' || i + 1 == b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        i += 1;
        match b[i] {
            b'0'..=b'7' => {
                let mut v: u32 = 0;
                let mut n = 0;
                while n < 3 && i < b.len() && (b'0'..=b'7').contains(&b[i]) {
                    v = v * 8 + (b[i] - b'0') as u32;
                    i += 1;
                    n += 1;
                }
                out.push(v as u8);
                continue;
            }
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(0x0b),
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_messages_and_results() {
        assert_eq!(parse("PAM_PROMPT_ECHO_OFF Password: "), Line::Secret("Password: ".into()));
        assert_eq!(parse("PAM_PROMPT_ECHO_ON login:"), Line::Visible("login:".into()));
        assert_eq!(parse("PAM_ERROR_MSG Account locked"), Line::Error("Account locked".into()));
        assert_eq!(parse("PAM_TEXT_INFO Place your finger"), Line::Info("Place your finger".into()));
        assert_eq!(parse("SUCCESS"), Line::Success);
        assert_eq!(parse("FAILURE"), Line::Failure);
        assert_eq!(parse("FAILURE\r"), Line::Failure);
        assert_eq!(parse("PAM_TEXT_INFO"), Line::Info(String::new()), "an empty message");
        assert_eq!(parse("HELLO"), Line::Unknown("HELLO".into()));
        assert_eq!(parse("PAM_PROMPT_ECHO_OFFX"), Line::Unknown("PAM_PROMPT_ECHO_OFFX".into()));
    }

    #[test]
    fn russian_prompts_arrive_as_octal_bytes() {
        // g_strescape("Пароль: ")
        let line = r"PAM_PROMPT_ECHO_OFF \320\237\320\260\321\200\320\276\320\273\321\214: ";
        assert_eq!(parse(line), Line::Secret("Пароль: ".into()));
    }

    #[test]
    fn escapes_come_undone() {
        assert_eq!(unescape(r#"a\nb\tc\\d\"e"#), "a\nb\tc\\d\"e");
        assert_eq!(unescape(r"\101\0x"), "A\0x");
        assert_eq!(unescape(r"end\"), "end\\", "a lone backslash at the end stays");
    }

    /// What polkit 127's socket-activated helper wrote on this machine for
    /// a wrong password: its stderr shares the socket, so its own complaint
    /// comes as a line between the prompt and the verdict.
    #[test]
    fn a_recorded_transcript() {
        let transcript = "PAM_PROMPT_ECHO_OFF Password: \npolkit-agent-helper-1: pam_authenticate failed: Authentication failure\nFAILURE\n";
        let lines: Vec<Line> = transcript.lines().map(parse).collect();
        let complaint = Line::Unknown("polkit-agent-helper-1: pam_authenticate failed: Authentication failure".into());
        assert_eq!(lines, [Line::Secret("Password: ".into()), complaint, Line::Failure]);
    }
}

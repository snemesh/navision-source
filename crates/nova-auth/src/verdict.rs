// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a check found, and how the `nova-auth` process says it: lines of
//! text on its standard output, the verdict last.
//!
//! ```text
//! say The account is locked due to 3 failed logins.
//! denied
//! ```

/// The answer to a password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The password is the user's.
    Ok,
    /// It is not (or no such user: PAM does not tell them apart).
    Denied,
    /// The account takes no password now: too many tries, expired, locked.
    Locked,
    /// The check itself failed: no PAM service, the helper died…
    Error(String),
}

/// A verdict and what PAM said on the way (`pam_faillock`'s «locked for
/// N minutes», `pam_unix`'s «password expired»), for the screen to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub verdict: Verdict,
    pub said: Vec<String>,
}

impl Outcome {
    pub fn of(verdict: Verdict) -> Self {
        Self { verdict, said: Vec::new() }
    }

    pub fn error(why: impl Into<String>) -> Self {
        Self::of(Verdict::Error(why.into()))
    }

    /// The lines the `nova-auth` process prints for it.
    pub fn to_lines(&self) -> String {
        let mut out = String::new();
        for s in &self.said {
            out.push_str("say ");
            out.push_str(&one_line(s));
            out.push('\n');
        }
        out.push_str(&match &self.verdict {
            Verdict::Ok => "ok".to_owned(),
            Verdict::Denied => "denied".to_owned(),
            Verdict::Locked => "locked".to_owned(),
            Verdict::Error(why) => format!("error {}", one_line(why)),
        });
        out.push('\n');
        out
    }

    /// The outcome the `nova-auth` process printed: its last verdict (the
    /// process says it last, so a line that only looks like one, printed
    /// into its output on the way, decides nothing); an error if it ended
    /// without a verdict (it died, or is not ours).
    pub(crate) fn from_lines(text: &str) -> Self {
        let mut said = Vec::new();
        let mut last = None;
        for line in text.lines() {
            last = Some(match line.split_once(' ').map_or((line, ""), |(a, b)| (a, b)) {
                ("say", rest) => {
                    said.push(rest.to_owned());
                    continue;
                }
                ("ok", _) => Verdict::Ok,
                ("denied", _) => Verdict::Denied,
                ("locked", _) => Verdict::Locked,
                ("error", why) => Verdict::Error(why.to_owned()),
                _ => continue,
            });
        }
        Self { verdict: last.unwrap_or_else(|| Verdict::Error("the password check ended without an answer".into())), said }
    }
}

/// A message on one line: PAM's text may hold line breaks.
fn one_line(s: &str) -> String {
    s.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outcome_goes_through_the_pipe_whole() {
        let out = Outcome { verdict: Verdict::Denied, said: vec!["The account is locked\ndue to 3 failed logins.".into()] };
        let lines = out.to_lines();
        assert_eq!(lines, "say The account is locked due to 3 failed logins.\ndenied\n");
        assert_eq!(Outcome::from_lines(&lines).said, vec!["The account is locked due to 3 failed logins."]);
        for v in [Verdict::Ok, Verdict::Locked, Verdict::Error("no service nova-lock".into())] {
            assert_eq!(Outcome::from_lines(&Outcome::of(v.clone()).to_lines()).verdict, v);
        }
    }

    #[test]
    fn no_verdict_is_an_error() {
        assert!(matches!(Outcome::from_lines("say hi\n").verdict, Verdict::Error(_)));
        assert!(matches!(Outcome::from_lines("").verdict, Verdict::Error(_)));
        assert_eq!(Outcome::from_lines("noise\nok\n").verdict, Verdict::Ok, "unknown lines are skipped");
    }

    /// The verdict is the last line: an «ok» printed into the output
    /// before the real «denied» opened the lock screen.
    #[test]
    fn the_last_verdict_counts() {
        assert_eq!(Outcome::from_lines("ok\ndenied\n").verdict, Verdict::Denied);
        let late = Outcome::from_lines("say one\ndenied\nsay two\nlocked\n");
        assert_eq!((late.verdict, late.said), (Verdict::Locked, vec!["one".to_owned(), "two".to_owned()]));
    }
}

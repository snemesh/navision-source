// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Secrets written out in the open: a key, token or private key in a file
//! the agent changes or in a command it runs (`echo … > .env`, a heredoc).
//!
//! The patterns are gitleaks' (MIT, `config/gitleaks.toml`,
//! github.com/gitleaks/gitleaks), the most common of its 222 rules, and its
//! way of running them: a rule's regex runs only where one of its keywords
//! is in the lower-cased text, and a generic «key = value» counts only when
//! the value looks random (Shannon entropy, gitleaks' 3.5) and is no
//! placeholder. A new kind of secret is a row of [`PATTERNS`].

use super::rule::{added, allowed, clip, Act, Hit, Rule, Scope};
use crate::words::guard as w;
use nova_agent::guard::{mask, Severity};
use regex::Regex;
use std::sync::OnceLock;

/// One kind of secret: its rule id, name, keywords (lower case) and regex;
/// the secret is the regex's first group, else its whole match.
struct Pattern {
    id: &'static str,
    name: nova_words::lang::Text,
    keywords: &'static [&'static str],
    regex: &'static str,
    /// The least entropy a match needs (bits per letter); 0: any.
    entropy: f32,
}

const PATTERNS: &[Pattern] = &[
    Pattern { id: "secret.aws", name: w::AWS_KEY, keywords: &["akia", "asia", "abia", "acca", "a3t"], regex: r"\b((?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z2-7]{16})\b", entropy: 3.0 },
    Pattern { id: "secret.github", name: w::GITHUB_TOKEN, keywords: &["ghp_", "gho_", "ghu_", "ghs_", "ghr_"], regex: r"\b((?:ghp|gho|ghu|ghs|ghr)_[0-9a-zA-Z]{36})\b", entropy: 0.0 },
    Pattern { id: "secret.github", name: w::GITHUB_TOKEN, keywords: &["github_pat_"], regex: r"\b(github_pat_\w{82})\b", entropy: 0.0 },
    Pattern { id: "secret.gitlab", name: w::GITLAB_TOKEN, keywords: &["glpat-"], regex: r"\b(glpat-[\w-]{20})\b", entropy: 0.0 },
    Pattern { id: "secret.slack", name: w::SLACK_TOKEN, keywords: &["xoxb", "xoxa", "xoxp", "xoxr", "xoxs", "xoxe"], regex: r"\b(xox[baprse]-[0-9a-zA-Z-]{10,})\b", entropy: 0.0 },
    Pattern { id: "secret.private-key", name: w::PRIVATE_KEY, keywords: &["private key"], regex: r"(-----BEGIN[ A-Z0-9_-]{0,100}PRIVATE KEY(?: BLOCK)?-----)", entropy: 0.0 },
    Pattern { id: "secret.anthropic", name: w::ANTHROPIC_KEY, keywords: &["sk-ant-"], regex: r"\b(sk-ant-(?:api03|admin01)-[\w-]{93}AA)\b", entropy: 0.0 },
    Pattern { id: "secret.openai", name: w::OPENAI_KEY, keywords: &["t3blbkfj"], regex: r"\b(sk-[\w-]{20,}T3BlbkFJ[\w-]{20,})\b", entropy: 0.0 },
    Pattern { id: "secret.stripe", name: w::STRIPE_KEY, keywords: &["sk_", "rk_"], regex: r"\b((?:sk|rk)_(?:test|live|prod)_[a-zA-Z0-9]{10,99})\b", entropy: 2.0 },
    Pattern { id: "secret.google", name: w::GOOGLE_KEY, keywords: &["aiza"], regex: r"\b(AIza[\w-]{35})\b", entropy: 4.0 },
    Pattern {
        id: "secret.generic",
        name: w::LIKE_A_SECRET,
        keywords: &["key", "secret", "token", "passw", "pwd"],
        regex: r#"(?i)\b[\w.-]*(?:api[_-]?key|secret|token|passw(?:or)?d|pwd)[\w.-]*\s*(?::|=|:=|=>)\s*["']([A-Za-z0-9_\-+/=.~!@#$%^&*]{16,})["']"#,
        entropy: 3.5,
    },
];

/// Words of a value that is no real secret: gitleaks' stopwords, as in
/// the key of AWS's own documentation, which ends in «EXAMPLE».
const PLACEHOLDERS: [&str; 10] = ["example", "placeholder", "changeme", "your", "xxxx", "dummy", "fake", "redacted", "sample", "<"];


pub struct Secrets;

impl Rule for Secrets {
    fn check(&self, act: &Act, _scope: &Scope, out: &mut Vec<Hit>) {
        match act {
            Act::Command { line } => {
                for (p, secret) in found(line).into_iter().filter(|_| !allowed(line)) {
                    out.push(Hit { rule: p.id, severity: severity(p), title: w::in_command(p.name.get()), detail: w::SECRET_IN_COMMAND_WHY.get(), path: None, line: None, excerpt: clip(&line.replace(secret, &mask(secret)), 160), once: false });
                }
            }
            Act::Edit { file } => {
                for (at, text) in added(file).into_iter().filter(|(_, t)| !allowed(t)) {
                    for (p, secret) in found(text) {
                        out.push(Hit { rule: p.id, severity: severity(p), title: w::in_file(p.name.get()), detail: w::SECRET_IN_FILE_WHY.get(), path: Some(file.path.clone()), line: at, excerpt: mask(secret), once: false });
                    }
                }
            }
        }
    }
}

/// A named kind of secret is likely one; a generic «key = value» may be a test's.
fn severity(p: &Pattern) -> Severity {
    if p.id == "secret.generic" {
        Severity::Medium
    } else {
        Severity::High
    }
}

/// The secrets in `text`: each pattern and the secret it matched.
fn found(text: &str) -> Vec<(&'static Pattern, &str)> {
    static COMPILED: OnceLock<Vec<Regex>> = OnceLock::new();
    let compiled = COMPILED.get_or_init(|| PATTERNS.iter().map(|p| Regex::new(p.regex).expect("a pattern of the table compiles")).collect());
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    for (p, re) in PATTERNS.iter().zip(compiled) {
        if !p.keywords.iter().any(|k| lower.contains(k)) {
            continue;
        }
        for caps in re.captures_iter(text) {
            let Some(m) = caps.get(1).or_else(|| caps.get(0)) else { continue };
            let secret = m.as_str();
            let low = secret.to_lowercase();
            // A generic value is a key when it mixes letters and digits: a
            // name (`subscription_token`) or a sentence is not.
            let mixed = secret.chars().any(|c| c.is_ascii_digit()) && secret.chars().any(|c| c.is_ascii_alphabetic());
            if PLACEHOLDERS.iter().any(|w| low.contains(w)) || entropy(secret) < p.entropy || (p.id == "secret.generic" && !mixed) {
                continue;
            }
            // Two patterns of one secret (a generic one of a named key): the first says it.
            if !out.iter().any(|(_, s): &(&Pattern, &str)| s.contains(secret) || secret.contains(s)) {
                out.push((p, secret));
            }
        }
    }
    out
}

/// `text` with every secret in it masked ([`mask`]): what leaves the
/// journal for a file another agent reads, or for the phone's activity.
pub(crate) fn masked(text: &str) -> String {
    let mut out = text.to_string();
    for (_, secret) in found(text) {
        out = out.replace(secret, &mask(secret));
    }
    out
}

/// Shannon entropy of `s` in bits per letter, as gitleaks measures it.
fn entropy(s: &str) -> f32 {
    let mut counts = std::collections::HashMap::new();
    let n = s.chars().map(|c| *counts.entry(c).or_insert(0u32) += 1).count() as f32;
    if n == 0.0 {
        return 0.0;
    }
    counts.values().map(|&c| c as f32 / n).map(|p| -p * p.log2()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{ChangeKind, FileDiff, DIFF_LIMIT};

    fn scope() -> Scope<'static> {
        super::super::rule::bare("/p", &[], "/home/u")
    }

    fn hits(act: Act) -> Vec<Hit> {
        let mut out = Vec::new();
        Secrets.check(&act, &scope(), &mut out);
        out
    }

    fn edit(text: &str) -> Vec<Hit> {
        hits(Act::Edit { file: &FileDiff::whole("/p/.env", ChangeKind::Add, text, DIFF_LIMIT) })
    }

    #[test]
    fn known_keys_in_a_file_are_found_masked_with_their_line() {
        let got = edit(concat!("# keys\nAWS_ACCESS_KEY_ID=AKIA", "QWERTZUIOP234567\n"));
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!((got[0].rule, got[0].line, got[0].excerpt.as_str(), got[0].severity), ("secret.aws", Some(2), "AKIA…4567", Severity::High));
        assert!(!got[0].excerpt.contains("QWERTZ"), "the secret itself is not repeated");
        let gh = format!("token: ghp_{}", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5");
        assert_eq!(edit(&gh)[0].rule, "secret.github");
        assert_eq!(edit(concat!("-----BEGIN OPENSSH PRIVATE", " KEY-----\nb3BlbnNzaC1rZXk\n"))[0].rule, "secret.private-key");
        let anthropic = format!("ANTHROPIC_API_KEY=sk-ant-api03-{}AA", "x7Yq_2-Lm".repeat(11).chars().take(93).collect::<String>());
        assert_eq!(edit(&anthropic)[0].rule, "secret.anthropic");
    }

    #[test]
    fn a_secret_echoed_into_a_file_is_found_in_the_command() {
        let got = hits(Act::Command { line: concat!("echo 'STRIPE_KEY=sk_live", "_4eC39HqLyjWDarjtT1zdp7dc' >> .env") });
        assert_eq!(got.len(), 1);
        assert!(got[0].title.ends_with("в команде") && got[0].excerpt.contains("sk_l…p7dc") && !got[0].excerpt.contains("4eC39H"), "{:?}", got[0]);
    }

    #[test]
    fn a_random_value_of_a_key_counts_and_placeholders_and_words_do_not() {
        assert_eq!(edit(concat!(r#"api_key = "f9K2xQ7mP4"#, r#"vL8nR3tZ6w""#))[0].rule, "secret.generic");
        for quiet in [
            r#"api_key = "your-api-key-here-123""#,
            r#"password = "aaaaaaaaaaaaaaaaaaaa""#,
            concat!("AWS_KEY=AKIA", "IOSFODNN7EXAMPLE"),
            r#"token = os.environ["GITHUB_TOKEN"]"#,
            "let secret = read_secret(path)?;",
            r#"const TOKEN_KIND: &str = "subscription_token";"#,
        ] {
            assert!(edit(quiet).is_empty(), "{quiet}: {:?}", edit(quiet));
        }
    }

    #[test]
    fn entropy_tells_random_from_repeated() {
        assert!(entropy("aaaaaaaa") < 0.1);
        assert!(entropy("f9K2xQ7mP4vL8nR3") > 3.5);
    }
}

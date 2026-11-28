// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Secrets out of a line of the phone's activity (docs/phone/b2-activity.md §3): what leaves the journal for the phone
//! is masked as it is for a file another agent reads (`hub::masked`, «Охрана»'s gitleaks patterns, «AKIA…MPLE»), and
//! besides those, the forms a command line passes a secret in without quotes or a known prefix — a bearer header, a
//! password in a URL, a `--token`/`--password` flag, a `…_TOKEN=`/`…PASSWORD=` assignment. A value that is a
//! variable (`$GH_TOKEN`) names no secret and stays.
use nova_agent::guard::mask;
use regex::Regex;
use std::sync::OnceLock;

/// A value on a command line: in quotes it is the secret whole, spaces and all (`dq`, `sq`); bare, up to the next space.
const VALUE: &str = r#"(?:"(?P<dq>[^"]+)"|'(?P<sq>[^']+)'|(?P<secret>[^\s'"]+))"#;

/// The forms of a secret in a command line the gitleaks table leaves: the secret is each regex's group `secret`, or
/// `dq`/`sq` for a value in quotes, which is the secret whole, spaces and all.
const FORMS: [&str; 4] = [
    // `Authorization: Bearer …`, `-H "Authorization: token …"`, a bare `Bearer …`.
    r"(?i)\b(?:bearer|basic|token)\s+(?P<secret>[A-Za-z0-9._~+/=-]{12,})",
    // `https://user:password@host`.
    r"(?i)\b[a-z][a-z0-9+.-]*://[^\s/:@]+:(?P<secret>[^\s/@]+)@",
    // `--password=…`, `--token …`, `--api-key '…'`, `-p…` is not one of them (too many tools mean a port).
    r#"(?i)(?:^|\s)--?(?:password|passwd|pass|token|secret|api[-_]?key|access[-_]?key|client[-_]?secret)(?:=|\s+){VALUE}"#,
    // `GITHUB_TOKEN=…`, `export DB_PASSWORD="…"`, `api_key: …`.
    r#"(?i)\b[A-Z0-9_]*(?:TOKEN|SECRET|PASSWORD|PASSWD|API_?KEY|ACCESS_?KEY|PRIVATE_?KEY)[A-Z0-9_]*\s*[=:]\s*{VALUE}"#,
];

/// `text` with every secret in it masked.
pub(crate) fn hidden(text: &str) -> String {
    static COMPILED: OnceLock<Vec<Regex>> = OnceLock::new();
    let compiled = COMPILED.get_or_init(|| FORMS.iter().map(|f| Regex::new(&f.replace("{VALUE}", VALUE)).expect("a form of the table compiles")).collect());
    let mut out = crate::hub::masked(text);
    let mut secrets: Vec<String> = Vec::new();
    for re in compiled {
        for caps in re.captures_iter(&out) {
            let Some(m) = ["dq", "sq", "secret"].iter().find_map(|g| caps.name(g)) else { continue };
            let secret = m.as_str();
            // A variable is no secret; a masked one is masked already.
            if secret.starts_with('$') || secret.contains('…') || secret.chars().all(|c| c == '•') || secrets.iter().any(|s| s == secret) {
                continue;
            }
            secrets.push(secret.to_string());
        }
    }
    // The longest first: one secret inside another is masked with it.
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in secrets {
        out = out.replace(&secret, &mask(&secret));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_keeps_what_it_does_and_loses_its_secrets() {
        let token = &format!("ghp_{}", "0123456789abcdefABCDEF0123456789abcd");
        let said = hidden(&format!("$ GH_TOKEN={token} gh pr create --draft"));
        assert!(!said.contains(token) && said.starts_with("$ GH_TOKEN=ghp_") && said.ends_with(" gh pr create --draft"), "{said}");
        for (line, secret) in [
            (concat!("$ curl -H \"Authorization: Bearer abcDEF123", "4567890xyz\" https://api.x"), "abcDEF1234567890xyz"),
            (concat!("$ git clone https://me:s3cret", "Pass@example.com/r.git"), "s3cretPass"),
            ("$ psql --password=hunter2hunter2 db", "hunter2hunter2"),
            ("$ export DB_PASSWORD='correct-horse'", "correct-horse"),
            (concat!("$ tool --api-", "key k_12345", "67890"), concat!("k_12345", "67890")),
        ] {
            let said = hidden(line);
            assert!(!said.contains(secret), "{line} → {said}");
        }
        for line in ["$ export DB_PASSWORD=\"correct horse battery staple\"", "$ mysql --password 'correct horse battery staple' db"] {
            let said = hidden(line);
            assert!(!said.contains("horse") && !said.contains("battery staple"), "a value in quotes is masked whole: {line} → {said}");
        }
        assert_eq!(hidden("$ mysql --password 'correct horse battery staple' db"), "$ mysql --password 'corr…aple' db");
        assert_eq!(hidden("$ gh pr create --token \"$GH_TOKEN\""), "$ gh pr create --token \"$GH_TOKEN\"", "a variable names no secret");
        assert_eq!(hidden("$ git push origin HEAD"), "$ git push origin HEAD");
        assert_eq!(hidden("$ ssh -p 2222 host"), "$ ssh -p 2222 host", "a port is no password");
    }
}

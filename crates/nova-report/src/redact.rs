// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a line of a journal or a log may not carry out of the machine:
//! the user's name and home, the computer's name, addresses on the network,
//! e-mail addresses, identifiers of disks, and anything that looks like a
//! key or a token. Every line read from a journal or a log passes here
//! before it goes into the report; a line longer than [`LINE`] is cut.

use regex::Regex;
use std::sync::OnceLock;

/// The longest line kept, in characters. Why: a journal line that matters
/// says what failed in its first few hundred characters; the rest of a
/// long one is a dump (a stack, a JSON blob) that may hold anything. What
/// it cuts: the tail, marked «…».
pub const LINE: usize = 400;

/// Who and where: replaced wherever they appear.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    /// The home folder (`/home/anna`): written `~`.
    home: String,
    /// Words written `<user>`, `<host>`: the user's login and the computer's name.
    words: Vec<(Regex, To)>,
}

/// What a match becomes: a replacement (with `${1}` groups), or what a
/// function makes of the match, which keeps it when it says `None`.
#[derive(Debug, Clone, Copy)]
enum To {
    Text(&'static str),
    Judge(fn(&str) -> Option<&'static str>),
}

/// An address of IPv6 has a digit (`ab::cd` without one is a Rust path)
/// and «::» or a group longer than a byte (`61/00:08:00:c0` of an ATA
/// command is bytes).
fn ip6(m: &str) -> Option<&'static str> {
    let digit = m.bytes().any(|b| b.is_ascii_digit());
    let wide = m.contains("::") || m.split(':').any(|g| g.len() > 2);
    (digit && wide).then_some("<ip6>")
}

/// A long run of letters and digits is a key, a token or a hash when both
/// are many in it; `nova_comp_backend_udev_gpu_info` is a name.
fn secret(m: &str) -> Option<&'static str> {
    let digits = m.bytes().filter(u8::is_ascii_digit).count();
    let letters = m.bytes().filter(u8::is_ascii_alphabetic).count();
    (digits >= 4 && letters >= 4).then_some("<скрыто>")
}

/// Patterns of what is hidden, in the order they are applied.
fn patterns() -> &'static [(Regex, To)] {
    static P: OnceLock<Vec<(Regex, To)>> = OnceLock::new();
    P.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a valid pattern");
        let t = To::Text;
        vec![
            (r(r"(?i)\bbearer\s+\S+"), t("Bearer <скрыто>")),
            // An HTTP credential of any other scheme (Basic is the password in
            // base64, short enough to pass for a word): all after the scheme goes.
            (r(r"(?i)\b((?:proxy-)?authorization\s*[:=]\s*(?:basic|digest|negotiate|ntlm))\s+.+"), t("${1} <скрыто>")),
            // key=value where the key names a secret, in any case.
            // The name ends with the word: `API_KEY:`, `access_token=`, not `keyring-daemon:`.
            // A password's name needs no separator before the word (`PGPASSWORD=`); the
            // name and the value may stand in quotes, as JSON writes them, and a quoted
            // value goes whole, spaces and all.
            (r(concat!(
                r#"(?i)\b((?:(?:[\w-]*[_-])?(?:key|token|secret|cookie|session[_-]?id)|[\w-]*passw(?:or)?d)["']?\s*[=:]\s*)"#,
                r#"(?:"[^"]*"|'[^']*'|[^\s<]\S*)"#
            )), t("${1}<скрыто>")),
            // Well-known token shapes: GitHub, Slack, OpenAI/Anthropic, AWS, JWT.
            (r(r"\b(?:gh[pousr]_|github_pat_|xox[abposr]-|sk-|AKIA)[A-Za-z0-9_\-]{8,}"), t("<скрыто>")),
            (r(r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]*"), t("<скрыто>")),
            // scheme://user:password@host — the password goes.
            (r(r"(://[^/\s:@]+):[^@\s/]+@"), t("${1}:<скрыто>@")),
            (r(r"[\w.+-]+@[\w-]+\.[\w.-]+"), t("<email>")),
            (r(r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b"), t("<uuid>")),
            // `00:1a:…`, `00-1a-…`, and BlueZ's `02_FA_CE_00_00_01` in PipeWire's node names.
            (r(r"(^|[^0-9a-fA-F])(?:[0-9a-fA-F]{2}[:_-]){5}[0-9a-fA-F]{2}($|[^0-9a-fA-F])"), t("${1}<mac>${2}")),
            // IPv6: four groups or more, or groups around «::».
            (r(r"\b(?:[0-9a-fA-F]{1,4}:){3,7}[0-9a-fA-F]{1,4}\b|\b[0-9a-fA-F]{1,4}(?::[0-9a-fA-F]{1,4})*::(?:[0-9a-fA-F]{1,4}(?::[0-9a-fA-F]{1,4})*)?\b"),
                To::Judge(ip6)),
            (r(r"\b(?:\d{1,3}\.){3}\d{1,3}\b"), t("<ip>")),
            (r(r"(?i)\b(serial(?:[ _]?(?:number|no))?|ID_SERIAL\w*|wwn)\s*[=:]\s*\S+"), t("${1}=<скрыто>")),
            // Long runs of letters and digits mixed: keys, tokens, hashes.
            (r(r"[A-Za-z0-9_\-+]{24,}={0,2}"), To::Judge(secret)),
        ]
    })
}

impl Redactor {
    /// For the user whose home is `home`, logged in as `user`, on `host`.
    pub fn new(home: &str, user: &str, host: &str) -> Self {
        let word = |w: &str, to: &'static str| {
            // Short names hide too much else («ab» in every word).
            (w.chars().count() >= 3).then(|| (Regex::new(&format!(r"(?i)\b{}\b", regex::escape(w))).expect("an escaped word"), To::Text(to)))
        };
        // The computer's name first: it often holds the login (`anna-desktop`).
        let words = [word(host, "<host>"), word(user, "<user>")].into_iter().flatten().collect();
        Self { home: home.trim_end_matches('/').to_string(), words }
    }

    /// The line with what may not leave the machine hidden, cut at [`LINE`].
    pub fn line(&self, line: &str) -> String {
        let mut s = strip_ansi(line);
        if s.chars().count() > LINE {
            s = s.chars().take(LINE).collect::<String>() + "…";
        }
        if self.home.len() > 1 {
            s = s.replace(&self.home, "~");
        }
        for (re, to) in patterns().iter().chain(self.words.iter()) {
            if !re.is_match(&s) {
                continue;
            }
            s = match *to {
                To::Text(text) => re.replace_all(&s, text).into_owned(),
                To::Judge(judge) => re.replace_all(&s, |c: &regex::Captures<'_>| judge(&c[0]).map_or_else(|| c[0].to_string(), str::to_string)).into_owned(),
            };
        }
        s
    }
}

/// The line without terminal colours (`\x1b[2m…\x1b[0m`), as logs write it.
pub fn strip_ansi(line: &str) -> String {
    static ANSI: OnceLock<Regex> = OnceLock::new();
    let re = ANSI.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").expect("a valid pattern"));
    re.replace_all(line, "").trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r() -> Redactor {
        Redactor::new("/home/anna/", "anna", "anna-desktop")
    }

    #[test]
    fn who_and_where_are_hidden() {
        let r = r();
        assert_eq!(r.line("open /home/anna/Documents/x.txt failed"), "open ~/Documents/x.txt failed");
        assert_eq!(r.line("user anna on anna-desktop"), "user <user> on <host>");
        assert_eq!(r.line("Hannah stays"), "Hannah stays", "a name inside another word stays");
        assert_eq!(r.line("from 192.0.2.36 and fe80::1c2b:3cff:fe4d:5e6f"), "from <ip> and <ip6>");
        assert_eq!(r.line("dev 00:1a:2b:3c:4d:5e up"), "dev <mac> up");
        assert_eq!(r.line("pw.node: (bluez_output_internal.02_FA_CE_00_00_01.1-94) running"), "pw.node: (bluez_output_internal.<mac>.1-94) running");
        assert_eq!(r.line("mail to a.b+c@example.org"), "mail to <email>");
        assert_eq!(r.line("UUID=0b3f6d0e-1a2b-4c3d-9e8f-0123456789ab"), "UUID=<uuid>");
    }

    #[test]
    fn keys_and_tokens_are_hidden() {
        let r = r();
        assert_eq!(r.line("token=abc123 next"), "token=<скрыто> next");
        assert_eq!(r.line("Authorization: Bearer xyz.abc"), "Authorization: Bearer <скрыто>");
        assert_eq!(r.line(concat!("curl: > Authorization: Basic YWRtaW46", "aHVudGVyMg==")), "curl: > Authorization: Basic <скрыто>");
        assert_eq!(r.line("Proxy-Authorization: Digest username=\"bob\", response=\"6629fae4\""), "Proxy-Authorization: Digest <скрыто>");
        assert_eq!(r.line("basic usage: authorization is asked once"), "basic usage: authorization is asked once");
        assert_eq!(r.line(concat!("API_KEY: sk-ant-", "api03-abcdefghijkl")), "API_KEY: <скрыто>");
        assert_eq!(r.line(concat!("gh to", "ken ghp_", "abcdefghij", "klmnop1234")), "gh token <скрыто>");
        assert_eq!(r.line(concat!("https://bob:hun", "ter2@git.example/x")), "https://bob:<скрыто>@git.example/x");
        assert_eq!(r.line("id aGVsbG8gd29ybGQgdGhpcyBpcyBhIHNlY3JldA== end"), "id <скрыто> end");
        assert_eq!(r.line("serial=S4EWNX0R123456"), "serial=<скрыто>");
    }

    /// #2502: a password in a JSON dump or under a name like `PGPASSWORD` left with the report.
    #[test]
    fn a_password_in_json_or_under_an_env_name_is_hidden() {
        let r = r();
        assert_eq!(r.line(r#"config loaded: {"user": "bob", "password": "hunter2 pass"}"#), r#"config loaded: {"user": "bob", "password": <скрыто>}"#);
        assert_eq!(r.line(r#"{"api_key":"q8Zt3vR1xW","url":"x"}"#), r#"{"api_key":<скрыто>,"url":"x"}"#);
        assert_eq!(r.line("PGPASSWORD=hunter2pass psql -h db"), "PGPASSWORD=<скрыто> psql -h db");
        assert_eq!(r.line("password = 'two words' next"), "password = <скрыто> next");
    }

    #[test]
    fn what_a_diagnosis_needs_stays() {
        let r = r();
        let kept = [
            "2026-11-14T16:23:13.410291Z WARN gpu: nouveau — NVIDIA cards",
            "NVRM: Xid (PCI:0000:01:00): 79, GPU has fallen off the bus.",
            "[drm:nv_drm_atomic_commit [nvidia_drm]] *ERROR* flip_done timed out",
            "Out of memory: Killed process 4242 (chrome) total-vm:123456kB",
            "nvme nvme0: I/O 12 QID 3 timeout, aborting",
            "mesa 26.0.8 radeonsi gfx1103_r1 DRM 3.64",
            "nova_comp::backend::udev::gpu_info: gpu: drawing with",
            "/usr/lib/novaos/current/target/release/nova-comp started",
            "ata2.00: cmd 61/00:08:00:c0:2e/00:00:00:00:00/40 tag 21 ncq dma 4096 out",
            "gnome-keyring-daemon: 37",
        ];
        for line in kept {
            assert_eq!(r.line(line), line);
        }
    }

    #[test]
    fn colours_go_and_long_lines_are_cut() {
        let r = r();
        assert_eq!(r.line("\x1b[2m2026\x1b[0m \x1b[33m WARN\x1b[0m x"), "2026  WARN x");
        let long = "x ".repeat(LINE);
        let cut = r.line(&long);
        assert!(cut.ends_with('…') && cut.chars().count() <= LINE + 1);
    }

    #[test]
    fn a_short_login_is_not_hidden_everywhere() {
        let r = Redactor::new("/home/al", "al", "pc");
        assert_eq!(r.line("al pc"), "al pc");
        assert_eq!(r.line("/home/al/x"), "~/x");
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The catalogs' requests over HTTPS, behind [`Net`] so they are tested
//! on canned answers; [`Curl`] makes them with `curl`, as NovaOS does
//! elsewhere (`nova-agent`'s probe, `nova-mediad`'s art): a GitHub token
//! goes in through its input (`--config -`), never on its command line.

use super::run::{run, said, Cancel};
use std::process::Command;

/// A transfer that brought no byte for this long is dead: the network
/// went away under it. Without it `curl` would wait for good on a
/// connection nobody answers; a slow one that still moves is never cut.
/// The person sees «curl: Operation too slow…» and may search again.
const STALL_SECS: u32 = 60;

/// What a request asks besides its address.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ask<'a> {
    /// The tag of what was fetched before: an unchanged answer is 304.
    pub etag: Option<&'a str>,
    pub accept: Option<&'a str>,
    /// A GitHub token, for `api.github.com` only.
    pub token: Option<&'a str>,
}

/// An answer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

impl Reply {
    /// Its body when it is a 2xx, else an error that says the status.
    pub fn ok(self, url: &str) -> Result<Vec<u8>, String> {
        if (200..300).contains(&self.status) {
            return Ok(self.body);
        }
        let host = url.split('/').nth(2).unwrap_or(url);
        Err(super::words::http_failed(host, self.status))
    }
}

/// HTTPS GET.
pub trait Net: Send + Sync {
    fn get(&self, url: &str, ask: Ask, cancel: &Cancel) -> Result<Reply, String>;
}

/// [`Net`] through `curl`.
pub struct Curl;

/// Where the status and the tag are told, after the body on standard
/// error: a line no error of curl's starts with.
const MARK: &str = "nova-reply";

impl Net for Curl {
    fn get(&self, url: &str, ask: Ask, cancel: &Cancel) -> Result<Reply, String> {
        let clean = |s: &str| s.replace(['"', '\\', '\n', '\r'], "");
        let mut config = String::new();
        if let Some(t) = ask.token.filter(|_| url.starts_with("https://api.github.com/")) {
            config += &format!("header = \"Authorization: Bearer {}\"\n", clean(t));
        }
        if let Some(e) = ask.etag {
            config += &format!("header = \"If-None-Match: {}\"\n", clean(e));
        }
        if let Some(a) = ask.accept {
            config += &format!("header = \"Accept: {}\"\n", clean(a));
        }
        let mut cmd = Command::new("curl");
        cmd.args(["--silent", "--show-error", "--location", "--compressed", "--proto", "=https", "--proto-redir", "=https"])
            .args(["--user-agent", "NovaOS", "--speed-limit", "1", "--speed-time", &STALL_SECS.to_string()])
            .args(["--write-out", &format!("%{{stderr}}\n{MARK} %{{http_code}} %header{{etag}}\n"), "--config", "-", "--"])
            .arg(url);
        let ran = run(cmd, config.as_bytes(), cancel)?;
        let line = ran.err.lines().rev().find_map(|l| l.strip_prefix(MARK)).unwrap_or("");
        let mut parts = line.split_whitespace();
        let status = parts.next().and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
        if !ran.ok || status == 0 {
            let err = super::run::Ran { err: ran.err.lines().filter(|l| !l.starts_with(MARK)).collect::<Vec<_>>().join("\n"), ..ran };
            return Err(said("curl", &err));
        }
        let etag = parts.next().map(String::from).filter(|e| !e.is_empty());
        Ok(Reply { status, etag, body: ran.out })
    }
}

/// A GitHub token, when the person has one in `GH_TOKEN` or
/// `GITHUB_TOKEN`: with one GitHub answers 5000 requests an hour, without
/// 60 (enough for a page: the index is asked once, a preview twice). Not
/// `gh auth token`: gh keeps it in the keyring, and asking it pops the
/// keyring's password window in the middle of a search.
pub fn github_token(_: &Cancel) -> Option<String> {
    ["GH_TOKEN", "GITHUB_TOKEN"].iter().find_map(|var| std::env::var(var).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Canned answers by address; what was asked is kept.
    #[derive(Default)]
    pub(crate) struct Canned {
        pub answers: HashMap<String, Reply>,
        pub asked: Mutex<Vec<(String, Option<String>)>>,
    }

    impl Canned {
        pub(crate) fn with(mut self, url: &str, status: u16, etag: Option<&str>, body: &str) -> Self {
            self.answers.insert(url.into(), Reply { status, etag: etag.map(Into::into), body: body.as_bytes().to_vec() });
            self
        }
    }

    impl Net for Canned {
        fn get(&self, url: &str, ask: Ask, _: &Cancel) -> Result<Reply, String> {
            self.asked.lock().unwrap().push((url.into(), ask.etag.map(Into::into)));
            match self.answers.get(url) {
                // An unchanged answer to the tag it had.
                Some(r) if ask.etag.is_some() && ask.etag == r.etag.as_deref() => Ok(Reply { status: 304, etag: r.etag.clone(), body: Vec::new() }),
                Some(r) => Ok(r.clone()),
                None => Ok(Reply { status: 404, ..Reply::default() }),
            }
        }
    }

    #[test]
    fn curl_tells_its_status_apart_from_the_body() {
        // No network in a test: a file URL is not taken (https only), and says so.
        let err = Curl.get("file:///etc/hostname", Ask::default(), &Cancel::default()).unwrap_err();
        assert!(err.starts_with("curl: "), "{err}");
        assert_eq!(Reply { status: 404, ..Reply::default() }.ok("https://api.github.com/x").unwrap_err(), super::super::words::http_failed("api.github.com", 404));
    }
}

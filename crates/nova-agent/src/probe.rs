// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Проверить подключение»: does a profile's server answer, take its key
//! and know its model? One look at the server's model list, made twice —
//! without the key and with it — so the answer tells «no answer», «key not
//! taken» and «no such model» apart, and shows what the server said.
//!
//! No model is asked anything (the server may take one request at a time
//! and a task may be running on it): `GET …/models` only. The request goes
//! through `curl`, a process of its own with a time limit (a [`Fetch`];
//! tests give a stand-in), and the key goes to its standard input as a
//! header, never into its arguments. Callers run it off any thread that
//! must not wait.

use crate::words::servers as w;
use crate::{ApiKind, Endpoint};
use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// How long the server may take to answer the list of its models. A model
/// list is an answer from memory: a server that has not given it in this
/// time will not run a task either, and the user waits on the button.
pub const ANSWER_WAIT: Duration = Duration::from_secs(10);

/// What the server said to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// HTTP status; `None`: no answer (the error says why).
    pub status: Option<u16>,
    pub body: String,
    pub error: Option<String>,
    pub took: Duration,
}

/// Asks the server: `GET url`, with the key as `kind` sends it, if given.
pub trait Fetch {
    fn get(&self, url: &str, kind: ApiKind, key: Option<&str>) -> Reply;

    /// `POST url` with the JSON `body` (Ollama's `/api/show`); one that
    /// cannot post answers nothing.
    fn post(&self, url: &str, kind: ApiKind, key: Option<&str>, body: &str) -> Reply {
        let _ = (url, kind, key, body);
        Reply { status: None, body: String::new(), error: Some("POST is not supported".into()), took: Duration::ZERO }
    }
}

/// One line of the result: done or not, in the user's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub ok: bool,
    pub text: String,
    /// What went wrong, for a step that failed.
    pub fault: Option<Fault>,
}

/// What a failed step found, for the word a list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Nothing answered at the address.
    Silent,
    /// The key was refused or missing.
    Key,
    /// The server has no such model.
    Model,
    /// Anything else the server got wrong.
    Server,
}

impl Step {
    pub fn done(text: impl Into<String>) -> Step {
        Step { ok: true, text: text.into(), fault: None }
    }

    pub fn failed(fault: Fault, text: impl Into<String>) -> Step {
        Step { ok: false, text: text.into(), fault: Some(fault) }
    }
}

/// What «Проверить подключение» found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub steps: Vec<Step>,
    /// The models the server named, for the model picker.
    pub models: Vec<String>,
    /// What the server answered, as it said it (cut short), when something failed.
    pub said: Option<String>,
}

impl Probe {
    pub fn ok(&self) -> bool {
        self.steps.iter().all(|s| s.ok)
    }

    /// Two or three words for a list: «Работает», or what is wrong.
    pub fn word(&self) -> &'static str {
        let Some(failed) = self.steps.iter().find(|s| !s.ok) else { return w::works() };
        match failed.fault {
            Some(Fault::Key) => w::key_refused(),
            Some(Fault::Silent) => w::no_answer(),
            Some(Fault::Model) => w::no_model(),
            Some(Fault::Server) | None => w::server_error(),
        }
    }
}

/// Where a server of `kind` at `base_url` lists its models: an Anthropic
/// server's address has no `/v1`, an OpenAI one's has it.
pub fn models_url(kind: ApiKind, base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    match kind {
        ApiKind::Anthropic => format!("{}/v1/models", base.strip_suffix("/v1").unwrap_or(base)),
        ApiKind::OpenAi => format!("{base}/models"),
    }
}

/// How much of the server's answer is shown.
const SAID_CHARS: usize = 300;

fn said(reply: &Reply) -> String {
    let body: String = reply.body.trim().chars().take(SAID_CHARS).collect();
    match (reply.status, &reply.error) {
        (Some(status), _) if body.is_empty() => format!("HTTP {status}"),
        (Some(status), _) => format!("HTTP {status} · {body}"),
        (None, Some(error)) => error.clone(),
        (None, None) => w::none_said().into(),
    }
}

fn ms(took: Duration) -> String {
    w::ms(took.as_millis())
}

/// The model ids of a model list (`{"data":[{"id":…}]}`, both APIs).
pub fn model_ids(body: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else { return Vec::new() };
    let list = json.get("data").or_else(|| json.get("models")).and_then(|d| d.as_array()).cloned().unwrap_or_default();
    list.iter().filter_map(|m| m.get("id").or_else(|| m.get("name")).and_then(|i| i.as_str()).map(String::from)).collect()
}

/// Check `endpoint` through `fetch`.
pub fn probe(endpoint: &Endpoint, fetch: &dyn Fetch) -> Probe {
    let url = models_url(endpoint.kind, &endpoint.base_url);
    let mut steps = Vec::new();
    let bare = fetch.get(&url, endpoint.kind, None);
    let Some(_) = bare.status else {
        let why = bare.error.clone().unwrap_or_else(|| w::none_said().into());
        steps.push(Step::failed(Fault::Silent, w::address_silent(&why)));
        // No answer to show: the step says why.
        return Probe { steps, models: Vec::new(), said: None };
    };
    steps.push(Step::done(w::address_answers(&ms(bare.took))));
    let key = endpoint.key.as_ref().map(|k| k.expose());
    let keyed = fetch.get(&url, endpoint.kind, key);
    match keyed.status {
        Some(200..=299) => steps.push(Step::done(w::key_taken())),
        Some(401 | 403) => {
            let text = match key {
                None => w::key_missing().to_string(),
                Some(k) => w::key_not_taken(keyed.status.unwrap_or_default(), k.chars().count()),
            };
            steps.push(Step::failed(Fault::Key, text));
            return Probe { steps, models: Vec::new(), said: Some(said(&keyed)) };
        }
        Some(404) => {
            steps.push(Step::failed(Fault::Server, w::no_list(&url)));
            return Probe { steps, models: Vec::new(), said: Some(said(&keyed)) };
        }
        _ => {
            steps.push(Step::failed(Fault::Server, w::server_failed()));
            return Probe { steps, models: Vec::new(), said: Some(said(&keyed)) };
        }
    }
    let models = model_ids(&keyed.body);
    match &endpoint.model {
        Some(model) if !models.is_empty() && !models.contains(model) => {
            steps.push(Step::failed(Fault::Model, w::model_missing(model, &models.join(", "))));
            Probe { steps, models, said: None }
        }
        Some(model) if models.contains(model) => {
            steps.push(Step::done(w::model_there(model)));
            Probe { steps, models, said: None }
        }
        _ => Probe { steps, models, said: None },
    }
}

/// Check saved profile `name`: with its key, or without one when the
/// keyring has none (the server may need none). Errors: no such profile,
/// the keyring did not answer.
pub fn saved(profiles: &crate::profiles::Profiles, name: &str, fetch: &dyn Fetch) -> Result<Probe, String> {
    match profiles.endpoint(name) {
        Ok(endpoint) => Ok(probe(&endpoint, fetch)),
        Err(err) => match (profiles.key_len(name), profiles.get(name)) {
            (Ok(None), Ok(Some(p))) => Ok(probe(&Endpoint { window: None, kind: p.kind, base_url: p.base_url, model: p.model, key: None }, fetch)),
            _ => Err(err),
        },
    }
}

/// Requests through `curl`.
pub struct Curl;

impl Fetch for Curl {
    fn get(&self, url: &str, kind: ApiKind, key: Option<&str>) -> Reply {
        Curl::request(url, kind, key, None)
    }

    fn post(&self, url: &str, kind: ApiKind, key: Option<&str>, body: &str) -> Reply {
        Curl::request(url, kind, key, Some(body))
    }
}

impl Curl {
    /// `GET url`, or `POST` with `data` as JSON; the key and the data go
    /// to curl's standard input (`--config -`), never into its arguments.
    fn request(url: &str, kind: ApiKind, key: Option<&str>, data: Option<&str>) -> Reply {
        let started = Instant::now();
        let failed = |error: String| Reply { status: None, body: String::new(), error: Some(error), took: started.elapsed() };
        // The key is a header read from standard input (`--config -`): never an argument.
        let header = key.map(|k| match kind {
            ApiKind::Anthropic => format!("header = \"x-api-key: {}\"\nheader = \"anthropic-version: 2023-06-01\"\n", k.replace(['"', '\\', '\n'], "")),
            ApiKind::OpenAi => format!("header = \"Authorization: Bearer {}\"\n", k.replace(['"', '\\', '\n'], "")),
        });
        let child = Command::new("curl")
            .args(["--silent", "--show-error", "--proto", "=https,http", "--max-time", &ANSWER_WAIT.as_secs().to_string()])
            .args(["--write-out", "\n%{http_code}", "--config", "-", "--"])
            .arg(url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(err) => return failed(format!("curl: {err}")),
        };
        let quoted = |t: &str| t.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ");
        let data = data.map(|d| format!("header = \"Content-Type: application/json\"\ndata = \"{}\"\n", quoted(d))).unwrap_or_default();
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(format!("{}{data}", header.unwrap_or_default()).as_bytes());
        }
        let output = match child.wait_with_output() {
            Ok(output) => output,
            Err(err) => return failed(format!("curl: {err}")),
        };
        let out = String::from_utf8_lossy(&output.stdout);
        let (body, code) = out.rsplit_once('\n').unwrap_or(("", &out));
        match code.trim().parse::<u16>() {
            Ok(status) if status > 0 => Reply { status: Some(status), body: body.to_string(), error: None, took: started.elapsed() },
            _ => failed(String::from_utf8_lossy(&output.stderr).trim().trim_start_matches("curl: ").to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Secret;
    use std::cell::RefCell;

    /// A server that takes `good` and lists `models`.
    struct Server {
        good: Option<&'static str>,
        models: &'static str,
        asked: RefCell<Vec<(String, Option<String>)>>,
    }

    impl Fetch for Server {
        fn get(&self, url: &str, _: ApiKind, key: Option<&str>) -> Reply {
            self.asked.borrow_mut().push((url.into(), key.map(String::from)));
            let took = Duration::from_millis(18);
            let Some(good) = self.good else { return Reply { status: None, body: String::new(), error: Some("Connection refused".into()), took } };
            if key == Some(good) {
                Reply { status: Some(200), body: self.models.into(), error: None, took }
            } else {
                Reply { status: Some(401), body: r#"{"error":"missing or wrong API key"}"#.into(), error: None, took }
            }
        }
    }

    fn server(good: Option<&'static str>) -> Server {
        Server { good, models: r#"{"data":[{"id":"deepseek-v4.1-flash"}]}"#, asked: RefCell::default() }
    }

    fn endpoint(key: &str, model: &str) -> Endpoint {
        Endpoint { window: None, kind: ApiKind::Anthropic, base_url: "http://192.0.2.29:8080/".into(), model: Some(model.into()), key: Some(Secret::new(key)) }
    }

    #[test]
    fn a_working_server_says_so_step_by_step() {
        let s = server(Some("good"));
        let p = probe(&endpoint("good", "deepseek-v4.1-flash"), &s);
        assert!(p.ok(), "{p:?}");
        assert_eq!(p.steps.len(), 3);
        assert_eq!(p.models, ["deepseek-v4.1-flash"]);
        assert_eq!(s.asked.borrow()[0], ("http://192.0.2.29:8080/v1/models".into(), None), "first without the key");
    }

    #[test]
    fn a_refused_key_shows_what_the_server_said_and_how_long_the_key_is() {
        let p = probe(&endpoint("test", "deepseek-v4.1-flash"), &server(Some("good")));
        assert!(!p.ok());
        assert!(p.steps[0].ok && p.steps[1].text.contains("не принял ключ") && p.steps[1].text.contains("знаков: 4"), "{p:?}");
        assert_eq!(p.said.as_deref(), Some(r#"HTTP 401 · {"error":"missing or wrong API key"}"#));
        assert!(!format!("{p:?}").contains("test"), "the key itself is never shown");
    }

    #[test]
    fn no_answer_and_an_unknown_model_are_told_apart() {
        let p = probe(&endpoint("good", "x"), &server(None));
        assert!(p.steps.len() == 1 && p.steps[0].text.contains("Connection refused"), "{p:?}");
        assert_eq!(p.said, None, "no answer to show twice");
        let p = probe(&endpoint("good", "qwen"), &server(Some("good")));
        assert!(!p.ok() && p.steps[2].text.contains("deepseek-v4.1-flash"), "{p:?}");
    }

    #[test]
    fn curl_sends_the_key_as_a_header_and_reads_the_status() {
        use std::io::{BufRead, BufReader};
        if Command::new("curl").arg("--version").output().is_err() {
            return eprintln!("no curl: skipped");
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut heard = Vec::new();
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let head: Vec<String> = lines.by_ref().take_while(|l| !l.is_empty()).collect();
                let keyed = head.iter().any(|l| l.eq_ignore_ascii_case("x-api-key: k-1"));
                let (status, body) = if keyed { ("200 OK", r#"{"data":[{"id":"m"}]}"#) } else { ("401 Unauthorized", "no key") };
                write!(&stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                heard.push(head);
            }
            heard
        });
        let e = Endpoint { window: None, kind: ApiKind::Anthropic, base_url: format!("http://127.0.0.1:{port}"), model: Some("m".into()), key: Some(Secret::new("k-1")) };
        let p = probe(&e, &Curl);
        assert!(p.ok(), "{p:?}");
        let heard = server.join().unwrap();
        assert!(heard[0].iter().all(|l| !l.contains("k-1")), "first without the key");
    }

    #[test]
    fn each_api_lists_its_models_where_it_does() {
        assert_eq!(models_url(ApiKind::Anthropic, "http://h:8080"), "http://h:8080/v1/models");
        assert_eq!(models_url(ApiKind::Anthropic, "http://h:8080/v1/"), "http://h:8080/v1/models");
        assert_eq!(models_url(ApiKind::OpenAi, "http://h:8000/v1"), "http://h:8000/v1/models");
        assert_eq!(model_ids(r#"{"models":[{"name":"llama3"}]}"#), ["llama3"], "Ollama's own list");
        assert!(model_ids("not json").is_empty());
    }
}

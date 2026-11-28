// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user's own model server holds: the window its model was
//! started with, as the server says it. Where the common servers say it
//! (their documentation, 2026-11-15):
//!
//! | Server | Where | What |
//! |---|---|---|
//! | llama.cpp `llama-server` | `GET /props` | `default_generation_settings.n_ctx` (or `n_ctx`): the context it runs with |
//! | Ollama | `GET /api/ps` | `models[].context_length`: the context the loaded model got |
//! | Ollama, model not loaded | `POST /api/show` | `model_info["<arch>.context_length"]`, `num_ctx` of its parameters |
//! | vLLM | `GET /v1/models` | `data[].max_model_len` (its `--max-model-len`) |
//! | llama.cpp | `GET /v1/models` | `data[].meta.n_ctx_train` (trained; `/props` is asked first) |
//! | LM Studio | `GET /api/v0/models/<model>` | `loaded_context_length`, else `max_context_length` |
//!
//! What the server runs with wins over what the model was trained for: a
//! `num_ctx` of 8 192 on a model of 128 000 holds 8 192. Nothing found is
//! `None`, and the caller does not guess big ([`super::UNTOLD_SERVER`]).
//! Off any thread that must not wait: each request is a `curl` of its own
//! ([`crate::probe::Fetch`]).

use crate::probe::{Fetch, Reply};
use crate::Endpoint;
use serde_json::Value;

/// The window a server holds and where it said it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Served {
    pub tokens: u64,
    pub said: &'static str,
}

/// What `endpoint`'s server holds for its model, asked through `fetch`.
pub fn served(endpoint: &Endpoint, fetch: &dyn Fetch) -> Option<Served> {
    let base = endpoint.base_url.trim().trim_end_matches('/');
    let root = base.strip_suffix("/v1").unwrap_or(base);
    let model = endpoint.model.as_deref().unwrap_or("");
    let key = endpoint.key.as_ref().map(|k| k.expose());
    let ask = |path: &str| fetch.get(&format!("{root}{path}"), endpoint.kind, key);
    let found = |said: &'static str, tokens: Option<u64>| tokens.filter(|&t| t > 0).map(|tokens| Served { tokens, said });

    let props = ask("/props");
    // Nothing answers at the address: the rest would not either.
    props.status?;
    if let Some(s) = found("/props", ok(&props).and_then(|v| llama_props(&v))) {
        return Some(s);
    }
    if let Some(s) = found("/api/ps", ok(&ask("/api/ps")).and_then(|v| ollama_running(&v, model))) {
        return Some(s);
    }
    if let Some(s) = found("/v1/models", ok(&ask("/v1/models")).and_then(|v| listed(&v, model))) {
        return Some(s);
    }
    if !model.is_empty() {
        if let Some(s) = found("/api/v0/models", ok(&ask(&format!("/api/v0/models/{model}"))).and_then(|v| lm_studio(&v))) {
            return Some(s);
        }
        let show = fetch.post(&format!("{root}/api/show"), endpoint.kind, key, &serde_json::json!({ "model": model }).to_string());
        if let Some(s) = found("/api/show", ok(&show).and_then(|v| ollama_show(&v))) {
            return Some(s);
        }
    }
    None
}

/// The JSON of a reply that went well.
fn ok(reply: &Reply) -> Option<Value> {
    matches!(reply.status, Some(200..=299)).then(|| serde_json::from_str(&reply.body).ok()).flatten()
}

/// llama.cpp's `/props`: the context it runs with.
fn llama_props(v: &Value) -> Option<u64> {
    v["default_generation_settings"]["n_ctx"].as_u64().or(v["n_ctx"].as_u64())
}

/// Ollama's `/api/ps`: the context the loaded `model` got.
fn ollama_running(v: &Value, model: &str) -> Option<u64> {
    let models = v["models"].as_array()?;
    let named = |m: &&Value| ["name", "model"].iter().any(|k| m[*k].as_str().is_some_and(|n| same(n, model)));
    models.iter().find(named).and_then(|m| m["context_length"].as_u64())
}

/// An Ollama name with its default tag is the name without it.
fn same(name: &str, model: &str) -> bool {
    name == model || name.strip_suffix(":latest") == Some(model) || model.strip_suffix(":latest") == Some(name)
}

/// A model list's entry for `model` (the only one, when no model is named):
/// vLLM's `max_model_len`, llama.cpp's `meta.n_ctx_train`, or a gateway's
/// `context_length` / `context_window`.
fn listed(v: &Value, model: &str) -> Option<u64> {
    let data = v["data"].as_array()?;
    let entry = match model.is_empty() {
        true => data.first().filter(|_| data.len() == 1)?,
        false => data.iter().find(|m| m["id"].as_str() == Some(model))?,
    };
    ["max_model_len", "context_length", "context_window"].iter().find_map(|k| entry[*k].as_u64()).or(entry["meta"]["n_ctx_train"].as_u64())
}

/// LM Studio's `/api/v0/models/<model>`: loaded with, else at most.
fn lm_studio(v: &Value) -> Option<u64> {
    v["loaded_context_length"].as_u64().or(v["max_context_length"].as_u64())
}

/// Ollama's `/api/show`: the model's length, less a `num_ctx` it was given.
fn ollama_show(v: &Value) -> Option<u64> {
    let trained = v["model_info"].as_object()?.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, n)| n.as_u64());
    let text = [v["parameters"].as_str(), v["modelfile"].as_str()].into_iter().flatten().collect::<Vec<_>>().join("\n");
    let num_ctx = text.lines().find_map(|l| {
        let mut words = l.split_whitespace();
        let first = words.next()?;
        let name = if first.eq_ignore_ascii_case("PARAMETER") { words.next()? } else { first };
        (name == "num_ctx").then(|| words.next()?.parse::<u64>().ok()).flatten()
    });
    match (trained, num_ctx) {
        (Some(t), Some(n)) => Some(t.min(n)),
        (t, n) => t.or(n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ApiKind;
    use std::{cell::RefCell, collections::HashMap, time::Duration};

    /// A server answering paths it knows, 404 to the rest.
    struct Server {
        answers: HashMap<&'static str, &'static str>,
        silent: bool,
        asked: RefCell<Vec<String>>,
    }

    impl Fetch for Server {
        fn get(&self, url: &str, _: ApiKind, _: Option<&str>) -> Reply {
            self.reply(url)
        }
        fn post(&self, url: &str, _: ApiKind, _: Option<&str>, _: &str) -> Reply {
            self.reply(url)
        }
    }

    impl Server {
        fn reply(&self, url: &str) -> Reply {
            self.asked.borrow_mut().push(url.to_string());
            let took = Duration::from_millis(3);
            if self.silent {
                return Reply { status: None, body: String::new(), error: Some("Connection refused".into()), took };
            }
            let path = url.trim_start_matches("http://llm.local:11434");
            match self.answers.get(path) {
                Some(body) => Reply { status: Some(200), body: body.to_string(), error: None, took },
                None => Reply { status: Some(404), body: String::new(), error: None, took },
            }
        }
    }

    fn server(answers: &[(&'static str, &'static str)]) -> Server {
        Server { answers: answers.iter().copied().collect(), silent: false, asked: RefCell::default() }
    }

    fn endpoint(base: &str, model: &str) -> Endpoint {
        Endpoint { window: None, kind: ApiKind::OpenAi, base_url: base.into(), model: Some(model.into()), key: None }
    }

    fn at(s: &Server, model: &str) -> Option<Served> {
        served(&endpoint("http://llm.local:11434/v1/", model), s)
    }

    #[test]
    fn llama_cpp_says_the_context_it_runs_with() {
        let s = server(&[("/props", r#"{"default_generation_settings":{"n_ctx":131072}}"#)]);
        assert_eq!(at(&s, "qwen3"), Some(Served { tokens: 131_072, said: "/props" }));
        assert_eq!(s.asked.borrow()[0], "http://llm.local:11434/props", "the root, not the API's /v1");
    }

    #[test]
    fn ollama_running_wins_and_a_num_ctx_below_the_model_holds() {
        let s = server(&[("/api/ps", r#"{"models":[{"name":"qwen3:latest","model":"qwen3:latest","context_length":8192}]}"#)]);
        assert_eq!(at(&s, "qwen3").map(|s| s.tokens), Some(8_192));
        let show = r#"{"parameters":"num_ctx                        16384\nstop \"<|im_end|>\"","model_info":{"qwen3.context_length":131072}}"#;
        let s = server(&[("/api/ps", r#"{"models":[]}"#), ("/api/show", show)]);
        assert_eq!(at(&s, "qwen3"), Some(Served { tokens: 16_384, said: "/api/show" }), "not loaded: the model's, less its num_ctx");
        let s = server(&[("/api/show", r#"{"model_info":{"llama.context_length":131072}}"#)]);
        assert_eq!(at(&s, "llama3").map(|s| s.tokens), Some(131_072));
    }

    #[test]
    fn vllm_and_lm_studio_say_theirs() {
        let s = server(&[("/v1/models", r#"{"data":[{"id":"Qwen/Qwen3-32B","max_model_len":40960}]}"#)]);
        assert_eq!(at(&s, "Qwen/Qwen3-32B").map(|s| s.tokens), Some(40_960));
        let s = server(&[("/api/v0/models/gemma", r#"{"max_context_length":131072,"loaded_context_length":4096}"#)]);
        assert_eq!(at(&s, "gemma").map(|s| s.tokens), Some(4_096), "what it was loaded with");
        let s = server(&[("/v1/models", r#"{"data":[{"id":"m","meta":{"n_ctx_train":32768}}]}"#)]);
        assert_eq!(served(&endpoint("http://llm.local:11434", ""), &s).map(|s| s.tokens), Some(32_768), "the only model");
    }

    #[test]
    fn a_server_that_says_nothing_or_is_silent_gives_no_window() {
        let s = server(&[("/v1/models", r#"{"data":[{"id":"m"}]}"#)]);
        assert_eq!(at(&s, "m"), None);
        let s = Server { silent: true, ..server(&[]) };
        assert_eq!(at(&s, "m"), None);
        assert_eq!(s.asked.borrow().len(), 1, "a silent server is asked once");
    }
}

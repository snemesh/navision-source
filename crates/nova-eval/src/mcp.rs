// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A small client of an MCP server on stdio (`nova-mcp`): the eval asks it
//! the names of its tools, to let the model use them without asking, and
//! reads the accessibility tree of a window through it to grade a case
//! (`ui_find`), with the same code the model's tools use.

use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

/// The longest one request to the server may take.
///
/// - Why: `ui_find` walks a window's tree in 2 s at most and `tools/list`
///   answers at once; a server stuck on a bus that is gone would hold the
///   whole run otherwise.
/// - What it cuts: that request only: its check fails and says why.
/// - Who sees it: the person running the eval, in the case's failures.
pub const CALL_LIMIT: Duration = Duration::from_secs(30);

pub struct Client {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next: u64,
    name: String,
}

impl Client {
    /// `program` started with this process's environment and `env`, past
    /// its `initialize`.
    pub fn start(program: &Path, env: &[(String, String)]) -> Result<Client, String> {
        let name = program.display().to_string();
        let mut child = Command::new(program)
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{name}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let (tx, lines) = mpsc::channel();
        nova_panic::spawn("nova-eval-mcp", move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        })
        .map_err(|e| format!("{name}: {e}"))?;
        let mut c = Client { child, stdin, lines, next: 1, name };
        c.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "nova-eval", "version": "1" } }))?;
        c.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        Ok(c)
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{message}").and_then(|()| self.stdin.flush()).map_err(|e| format!("{}: {e}", self.name))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let until = Instant::now() + CALL_LIMIT;
        loop {
            let line = match self.lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(format!("{}: no answer to {method} in {} s", self.name, CALL_LIMIT.as_secs())),
                Err(RecvTimeoutError::Disconnected) => return Err(format!("{}: gone before it answered {method}", self.name)),
            };
            let Ok(answer) = serde_json::from_str::<Value>(&line) else { continue };
            if answer["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(err) = answer.get("error") {
                return Err(format!("{method}: {err}"));
            }
            return Ok(answer["result"].clone());
        }
    }

    /// The names of the server's tools.
    pub fn tools(&mut self) -> Result<Vec<String>, String> {
        let listed = self.request("tools/list", json!({}))?;
        Ok(names(&listed))
    }

    /// Tool `name` called with `args`: its text, or its text as the error
    /// when the tool says it failed.
    pub fn call(&mut self, name: &str, args: Value) -> Result<String, String> {
        let result = self.request("tools/call", json!({ "name": name, "arguments": args }))?;
        let text = text_of(&result);
        match result["isError"].as_bool() {
            Some(true) => Err(text),
            _ => Ok(text),
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn names(listed: &Value) -> Vec<String> {
    listed["tools"].as_array().into_iter().flatten().filter_map(|t| t["name"].as_str().map(String::from)).collect()
}

fn text_of(result: &Value) -> String {
    let parts = result["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str());
    parts.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_and_texts_are_read_from_the_answers() {
        assert_eq!(names(&json!({ "tools": [{ "name": "ui_act" }, { "name": "how_to" }, {}] })), ["ui_act", "how_to"]);
        let r = json!({ "content": [{ "type": "text", "text": "a" }, { "type": "image" }, { "type": "text", "text": "b" }] });
        assert_eq!(text_of(&r), "a\nb");
    }

    #[test]
    fn a_server_on_stdio_answers_its_requests() {
        // A stand-in server: answers each request with its id and the method.
        let dir = std::env::temp_dir().join(format!("nova-eval-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("server");
        std::fs::write(&script, concat!(
            "#!/usr/bin/env python3\nimport json,sys\n",
            "for l in sys.stdin:\n  m=json.loads(l)\n  if 'id' not in m: continue\n",
            "  r={'tools':[{'name':'ui_find'}]} if m['method']=='tools/list' else {'content':[{'type':'text','text':m['method']}],'isError':m.get('params',{}).get('name')=='bad'}\n",
            "  print(json.dumps({'jsonrpc':'2.0','id':m['id'],'result':r}),flush=True)\n"
        ))
        .unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let Ok(mut c) = Client::start(&script, &[]) else { return }; // no python3: nothing to try it on
        assert_eq!(c.tools().unwrap(), ["ui_find"]);
        assert_eq!(c.call("ui_find", json!({})).unwrap(), "tools/call");
        assert_eq!(c.call("bad", json!({})).unwrap_err(), "tools/call");
        let _ = std::fs::remove_dir_all(dir);
    }
}

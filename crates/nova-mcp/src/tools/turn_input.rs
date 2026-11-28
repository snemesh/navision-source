// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One delivery of the whole request per role turn. A CLI may retry or issue concurrent MCP calls; validate
//! the active turn on every call and keep only the last successful delivery. Explicit briefs are independent.

use super::{dispatch::{Ask, Service}, Args};
use nova_agent::wire::{Message, Request};
use serde_json::Value;
use std::sync::Mutex;

struct Delivered { turn: u64, args: Value, result: Vec<Value> }

#[derive(Default)]
pub(super) struct Delivery(Mutex<Option<Delivered>>);

impl Delivery {
    pub(super) fn send(&self, service: &dyn Service, args: &Value, send: impl FnOnce(String) -> Result<Vec<Value>, String>) -> Result<Vec<Value>, String> {
        let turn = Args(args).int("request_turn")?;
        let mut last = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let words = service.reply(Request::TurnInput { turn }, |m| match m {
            Message::Said { text } if !text.trim().is_empty() => Ok(text),
            other => Err(Box::new(other)),
        }).map_err(|e| format!("{e} Use an explicit, self-contained message when request_turn is unavailable."))?;
        if let Some(delivered) = last.as_ref().filter(|d| d.turn == turn) {
            if delivered.args == *args { return Ok(delivered.result.clone()); }
            return Err("The whole request was already delivered this turn. Supply an explicit brief for a separate assignment.".into());
        }
        let result = send(words)?;
        *last = Some(Delivered { turn, args: args.clone(), result: result.clone() });
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::dispatch::Failure;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ActiveTurn;
    impl Service for ActiveTurn {
        fn request(&self, req: Request) -> Result<Message, Failure> {
            assert!(matches!(req, Request::TurnInput { turn: 8 }));
            Ok(Message::Said { text: "request".into() })
        }
    }

    #[test]
    fn a_failed_delivery_retries_and_concurrent_successful_retries_send_once() {
        let d = Delivery::default();
        let args = json!({"request_turn": 8, "id": 1});
        assert!(d.send(&ActiveTurn, &args, |_| Err("busy".into())).is_err());
        let count = AtomicUsize::new(0);
        let send = || d.send(&ActiveTurn, &args, |words| {
            assert_eq!(words, "request");
            count.fetch_add(1, Ordering::SeqCst);
            Ok(vec![json!("accepted")])
        }).unwrap();
        std::thread::scope(|s| {
            let a = s.spawn(send);
            let b = s.spawn(send);
            assert_eq!(a.join().unwrap(), b.join().unwrap());
        });
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(d.send(&ActiveTurn, &json!({"request_turn": 8, "id": 2}), |_| panic!("wrong recipient")).is_err());
    }
}

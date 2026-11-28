// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Trusted isolated harness control. Commit narrower authority off Hub, then serialize live cutoff on Hub.
use super::Door;
use crate::actor::Msg;
use serde::Deserialize;
use std::{io::{BufRead, BufReader, Read, Write}, path::PathBuf, sync::{Arc, mpsc}};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reduction { device: String, projects: Vec<String>, allow_say: bool }
pub fn serve(path: PathBuf, door: Arc<Door>) -> Result<(), String> {
    let listener = crate::doors::Doors::bind(&path)?;
    std::thread::Builder::new().name("phone-test-control".into()).spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut input = String::new();
            if BufReader::new(&stream).take(4096).read_line(&mut input).is_err() || !input.ends_with('\n') { continue; }
            let input = input.trim(); if input.is_empty() { continue; }
            let (reply, rx) = mpsc::channel();
            let command = if input.starts_with('{') {
                serde_json::from_str::<Reduction>(input).map_err(|_| ()).and_then(|r| {
                    door.authority.persist_reduce(&r.device, r.projects, r.allow_say).map_err(|_| ())
                }).map(|device| Msg::PhoneReduce { authority: door.authority.clone(), device, reply })
            } else {
                door.authority.persist_revoke(input).map_err(|_| ())
                    .map(|()| Msg::PhoneRevoke { authority: door.authority.clone(), device: input.into(), reply })
            };
            let result = match command {
                Ok(command) => {
                    if door.hub.send(command).is_ok() { match rx.recv() { Ok(Ok(())) => "cutoff\n", _ => "failed\n" } }
                    else { "failed\n" }
                }
                _ => "failed\n",
            };
            let _ = stream.write_all(result.as_bytes());
        }
    }).map(drop).map_err(|e| e.to_string())
}

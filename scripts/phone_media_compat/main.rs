// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the released contract (an older `nova-phone`, as an app or an owner of that revision builds it) makes of
//! frames: one line `NAME HEX` in, one line `NAME ok|noncanonical|err:<reason>` out (scripts/check-phone-media-compat).
use std::io::{BufRead, Write};

fn unhex(s: &str) -> Option<Vec<u8>> {
    (0..s.len()).step_by(2).map(|i| s.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect()
}

fn main() {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        let Some((name, hex)) = line.split_once(' ') else { continue };
        let Some(bytes) = unhex(hex.trim()) else { writeln!(out, "{name} err:hex").unwrap(); continue };
        let verdict = match nova_phone::app::decode(&bytes) {
            Ok(s) if nova_phone::app::encode(&s).as_deref() == Ok(bytes.as_slice()) => "ok".to_string(),
            Ok(_) => "noncanonical".to_string(),
            Err(e) => format!("err:{e}"),
        };
        writeln!(out, "{name} {verdict}").unwrap();
    }
}

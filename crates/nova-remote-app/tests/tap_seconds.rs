// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--seconds N` that `tap::parse` accepts (any u64) does not make
//! `tap::run` panic: a time past what the clock can name is no end, and the
//! run ends with the connection (none here: nothing listens on the port).
use nova_remote_app::tap::{parse, run};

#[test]
fn a_seconds_that_parse_takes_does_not_panic_the_run() {
    let attach = r#"{"port":9,"fingerprint":"abababababababababababababababababababababababababababababababab","token":"t","versions":[1,1],"build":"x"}"#;
    let file = std::env::temp_dir().join(format!("nova-remote-tap-seconds-{}.raw", std::process::id()));
    let args: Vec<String> = ["--attach", attach, "--host", "127.0.0.1", "--audio-tap", file.to_str().unwrap(), "--seconds", "18446744073709551615"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let tap = parse(&args).expect("parse takes it").expect("a tap");
    let ran = std::panic::catch_unwind(move || run(tap));
    let _ = std::fs::remove_file(&file);
    assert!(ran.is_ok(), "--seconds {} accepted by parse, then the run panicked", u64::MAX);
}

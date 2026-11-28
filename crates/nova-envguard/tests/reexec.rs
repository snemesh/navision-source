// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`nova_envguard::guard`] for real: this test's own binary, started with
//! `LD_PRELOAD` and `LD_AUDIT`, runs again without them and with the rest.

use std::process::Command;

const CHILD: &str = "NOVA_ENVGUARD_CHILD";

#[test]
fn a_guarded_program_starts_again_without_the_loader_variables() {
    if std::env::var_os(CHILD).is_some() {
        nova_envguard::guard("reexec-test");
        let clean = std::env::var_os("LD_PRELOAD").is_none() && std::env::var_os("LD_AUDIT").is_none();
        println!("after guard: clean={clean} keep={}", std::env::var("KEEP").unwrap_or_default());
        return;
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_guarded_program_starts_again_without_the_loader_variables", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        // Empty: the loader has nothing to load, the guard still sees them.
        .env("LD_PRELOAD", "")
        .env("LD_AUDIT", "")
        .env("KEEP", "yes")
        .output()
        .unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("after guard: clean=true keep=yes"), "{stdout}\n{stderr}");
    let said = stderr.lines().find(|l| l.starts_with("reexec-test: ")).unwrap_or_default();
    assert!(said.contains("LD_PRELOAD") && said.contains("LD_AUDIT") && said.ends_with("in the environment; starting again without it"), "{stderr}");
    assert_eq!(stderr.matches("starting again").count(), 1, "once: the second run is clean\n{stderr}");
}

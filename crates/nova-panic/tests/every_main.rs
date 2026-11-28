// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The crate's rule, checked over the workspace: every binary installs the
//! panic hook in its `main` (lib.rs //!), or a thread that panics dies
//! quietly and the program runs on half-broken (#2599).

use std::path::{Path, PathBuf};

fn mains(crates: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for c in std::fs::read_dir(crates).unwrap().flatten() {
        let src = c.path().join("src");
        out.push(src.join("main.rs"));
        if let Ok(bins) = std::fs::read_dir(src.join("bin")) {
            out.extend(bins.flatten().map(|b| b.path()).filter(|p| p.extension().is_some_and(|e| e == "rs")));
        }
    }
    out.into_iter().filter(|p| p.is_file()).collect()
}

#[test]
fn every_binary_installs_the_panic_hook() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates");
    let mut without = Vec::new();
    for main in mains(&crates) {
        let text = std::fs::read_to_string(&main).unwrap();
        // nova-comp installs it with its crash report (`install_panic_hook` calls `nova_panic::install`).
        if text.contains("fn main(") && !(text.contains("nova_panic::install") || text.contains("install_panic_hook")) {
            without.push(main.strip_prefix(&crates).unwrap().display().to_string());
        }
    }
    without.sort();
    assert_eq!(without, Vec::<String>::new(), "binaries that never install nova-panic's hook");
}

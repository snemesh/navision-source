// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The print of the motion code ([`hello::MOTION`](src/hello.rs)): a
//! BLAKE3 hash of the shared crates' code that moves the shell, the same
//! on the server and on the client when both are built from the same
//! code. What counts as code of motion:
//! - all of `nova-anim/src` (springs, curves, the clock);
//! - all of `nova-shell-live/src` (each part's motion, stepped on both sides);
//! - the files of `nova-shell-ui/src` that use `nova_anim` (the parts'
//!   own motion, as `command_bar/motion.rs`).
//!
//! Tests are left out (`tests.rs`, `tests/`): a change of a test moves nothing.
//! Each file goes in by its path and its bytes, in the order of the paths.

use std::path::{Path, PathBuf};

/// (crate directory, only files that name this, or every file).
const MOTION_CODE: [(&str, Option<&str>); 3] = [("nova-anim/src", None), ("nova-shell-live/src", None), ("nova-shell-ui/src", Some("nova_anim"))];

fn main() {
    let crates = Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for (dir, naming) in MOTION_CODE {
        let root = crates.join(dir);
        println!("cargo:rerun-if-changed={}", root.display());
        let mut found = Vec::new();
        walk(&root, &mut found);
        assert!(!found.is_empty(), "the motion code is not where build.rs looks for it: {}", root.display());
        for path in found {
            let text = std::fs::read(&path).unwrap_or_else(|err| panic!("reading {}: {err}", path.display()));
            if naming.is_some_and(|n| !String::from_utf8_lossy(&text).contains(n)) {
                continue;
            }
            let name = path.strip_prefix(&crates).expect("under crates/").to_string_lossy().replace('\\', "/");
            files.push((name, text));
        }
    }
    files.sort();
    let mut hash = blake3::Hasher::new();
    for (name, text) in &files {
        hash.update(name.as_bytes()).update(&[0]).update(&(text.len() as u64).to_le_bytes()).update(text);
    }
    let print = hash.finalize().to_hex();
    let out = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("motion");
    std::fs::write(&out, &print.as_str()[..16]).unwrap_or_else(|err| panic!("writing {}: {err}", out.display()));
}

/// The `.rs` files under `dir`, tests left out.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|err| panic!("reading {}: {err}", dir.display()));
    for entry in entries {
        let path = entry.unwrap_or_else(|err| panic!("reading {}: {err}", dir.display())).path();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if path.is_dir() {
            if name != "tests" {
                walk(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" {
            out.push(path);
        }
    }
}

// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `lang::set` changes the language of the whole process, so it is tested
//! in a test binary of its own: in the crate's unit tests it changed the
//! language under every other test running beside it (CI on main 021d4eb1
//! read «odkaz» for «ссылка» in `speech`).

use nova_words::lang::{current, set, with, Lang};

#[test]
fn set_changes_the_process_and_with_stays_on_its_thread() {
    let seen = std::thread::spawn(|| {
        set(Lang::Sk);
        let here = with(Lang::En, current);
        let other = std::thread::spawn(current).join().unwrap();
        set(Lang::Ru);
        (here, other)
    });
    assert_eq!(seen.join().unwrap(), (Lang::En, Lang::Sk));
}

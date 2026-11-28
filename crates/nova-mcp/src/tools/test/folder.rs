// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where test sessions are kept: «NovaOS Tests» in the user's pictures
//! folder, as screenshots go to «Снимки экрана» there (the same rule as
//! `nova-screenshot/src/files.rs`: `XDG_PICTURES_DIR` of `user-dirs.dirs`,
//! else `~/Изображения`, `nova_paths::user_dirs`), one folder a session named by its time and goal.

use std::path::{Path, PathBuf};

pub const SUBFOLDER: &str = "NovaOS Tests";
/// Characters of the goal in a folder name.
const GOAL_CHARS: usize = 48;

/// «NovaOS Tests» in the pictures folder.
pub fn root() -> PathBuf {
    nova_paths::user_dirs::folder("PICTURES").join(SUBFOLDER)
}

/// `2026-10-25 14.03.12 Оформить заказ`: the start and the goal, cut at a
/// word, without characters a file name should not have.
pub fn name(started: jiff::civil::DateTime, goal: &str) -> String {
    let clean: String = goal.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':') { ' ' } else { c }).collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let mut short = String::new();
    for w in words {
        let len = short.chars().count() + w.chars().count() + usize::from(!short.is_empty());
        if len > GOAL_CHARS {
            if short.is_empty() {
                short = w.chars().take(GOAL_CHARS).collect();
            }
            break;
        }
        if !short.is_empty() {
            short.push(' ');
        }
        short.push_str(w);
    }
    let short = short.trim_end_matches(['.', ',', ';', '!', '?', '…']).trim_start_matches('.');
    let time = started.strftime("%Y-%m-%d %H.%M.%S");
    if short.is_empty() { time.to_string() } else { format!("{time} {short}") }
}

/// `name` in `parent`, or `name 2`, `name 3`… when taken; made now.
pub fn create(parent: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    for n in 1..1000 {
        let path = if n == 1 { parent.join(name) } else { parent.join(format!("{name} {n}")) };
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("{}: too many sessions named {name}", parent.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> jiff::civil::DateTime {
        jiff::civil::date(2026, 10, 25).at(14, 3, 12, 0)
    }

    #[test]
    fn names_are_time_and_a_short_goal() {
        assert_eq!(name(at(), "Оформить заказ."), "2026-10-25 14.03.12 Оформить заказ");
        assert_eq!(name(at(), "a/b: c\nd"), "2026-10-25 14.03.12 a b c d");
        assert_eq!(name(at(), "   "), "2026-10-25 14.03.12");
        let long = name(at(), "Найти в магазине зимнюю куртку подешевле и положить её в корзину, потом оплатить");
        assert_eq!(long, "2026-10-25 14.03.12 Найти в магазине зимнюю куртку подешевле и");
        assert_eq!(name(at(), &"я".repeat(80)).chars().count(), 20 + GOAL_CHARS);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = std::env::temp_dir().join(format!("nova-mcp-folder-{}", std::process::id()));
        let a = create(&dir, "x").unwrap();
        let b = create(&dir, "x").unwrap();
        assert_eq!((a.file_name().unwrap(), b.file_name().unwrap()), ("x".as_ref(), "x 2".as_ref()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

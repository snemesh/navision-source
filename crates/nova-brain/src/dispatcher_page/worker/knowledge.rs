// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the disk says about each knowledge path: found or not, file or folder, size, how many notes, when changed.
use nova_settings::dispatcher::PathRow;
use std::{path::{Path, PathBuf}, time::SystemTime};

/// Entries a folder's walk looks at before it says «не меньше»: a knowledge folder is a few hundred notes,
/// and a path that is a whole tree (node_modules, a home folder) must not hold the worker for minutes.
const WALK_LIMIT: usize = 20_000;

/// Facts for `paths` (relative ones from `folder`), as rows for the Knowledge tab. Blocking: the worker's.
pub fn facts(folder: Option<&Path>, paths: &[String]) -> Vec<PathRow> {
    paths.iter().map(|shown| {
        let path = absolute(folder, shown);
        let label = folder.and_then(|f| path.strip_prefix(f).ok()).map_or_else(|| nova_paths::xdg::tilde(&path),
            |rel| rel.display().to_string());
        let label = if path.is_dir() && !label.ends_with('/') { format!("{label}/") } else { label };
        match std::fs::metadata(&path) {
            Err(_) => PathRow { path: label, detail: "не найден — Диспетчер получит путь, но прочитать не сможет".into(), found: false },
            Ok(meta) if meta.is_dir() => {
                let (notes, newest, complete) = walk(&path);
                let more = if complete { "" } else { "не меньше " };
                let newest = newest.map(|t| format!(" · последний изменён {}", when(t))).unwrap_or_default();
                PathRow { path: label, detail: format!("папка · {more}{notes} {}{newest}", notes_word(notes)), found: true }
            }
            Ok(meta) => {
                let changed = meta.modified().ok().map(|t| format!(" · изменён {}", when(t))).unwrap_or_default();
                PathRow { path: label, detail: format!("файл · {}{changed}", size(meta.len())), found: true }
            }
        }
    }).collect()
}

fn absolute(folder: Option<&Path>, shown: &str) -> PathBuf {
    let path = PathBuf::from(shown);
    if path.is_absolute() { path } else { folder.map_or(path.clone(), |f| f.join(&path)) }
}

/// Markdown notes under `dir` (hidden folders skipped), the newest one's time, and whether the walk ended by itself.
fn walk(dir: &Path) -> (usize, Option<SystemTime>, bool) {
    let (mut notes, mut newest, mut seen) = (0, None::<SystemTime>, 0);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > WALK_LIMIT { return (notes, newest, false); }
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') { continue; }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() { stack.push(entry.path()); continue; }
            if entry.path().extension().is_some_and(|e| e == "md") {
                notes += 1;
                if let Some(t) = entry.metadata().ok().and_then(|m| m.modified().ok()) { newest = Some(newest.map_or(t, |n| n.max(t))); }
            }
        }
    }
    (notes, newest, true)
}

fn notes_word(n: usize) -> &'static str { nova_words::plural(n, ["файл .md", "файла .md", "файлов .md"]) }

fn size(bytes: u64) -> String {
    if bytes < 1024 { format!("{bytes} Б") } else if bytes < 1024 * 1024 { format!("{} КБ", bytes.div_ceil(1024)) }
    else { format!("{:.1} МБ", bytes as f64 / 1048576.0) }
}

fn when(t: SystemTime) -> String {
    // Past the years counted (a file of year 10000): the Unix epoch, as a date.
    when_at(nova_time::local_of(t).unwrap_or_else(|| nova_time::local(jiff::Timestamp::UNIX_EPOCH)), nova_time::today())
}

/// `t` on the wall clock as [`when`] says it on day `today`.
fn when_at(t: jiff::civil::DateTime, today: jiff::civil::Date) -> String {
    if t.date() == today { format!("сегодня {}", t.strftime("%H:%M")) } else { t.strftime("%d.%m.%Y").to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_time_reads_as_today_or_a_date() {
        let wall = |s: &str| jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap();
        let today = wall("2026-11-25 23:00").date();
        assert_eq!(when_at(wall("2026-11-25 07:40"), today), "сегодня 07:40");
        assert_eq!(when_at(wall("2026-01-05 07:40"), today), "05.01.2026");
    }

    #[test]
    fn rows_tell_what_is_there_and_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("nova-dispatcher-knowledge-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("docs/deep")).unwrap();
        std::fs::create_dir_all(dir.join("docs/.hidden")).unwrap();
        std::fs::write(dir.join("README.md"), "x".repeat(3000)).unwrap();
        for name in ["docs/a.md", "docs/deep/b.md", "docs/.hidden/c.md", "docs/d.txt"] { std::fs::write(dir.join(name), "z").unwrap(); }
        let rows = facts(Some(&dir), &["README.md".into(), "docs".into(), "gone.md".into()]);
        assert_eq!(rows[0].path, "README.md");
        assert!(rows[0].detail.starts_with("файл · 3 КБ · изменён сегодня"), "{}", rows[0].detail);
        assert_eq!(rows[1].path, "docs/");
        assert!(rows[1].detail.starts_with("папка · 2 файла .md"), "hidden folders and other files do not count: {}", rows[1].detail);
        assert!(!rows[2].found && rows[2].detail.contains("не найден"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn russian_counts_agree() {
        assert_eq!([1, 2, 5, 11, 21, 22, 214].map(notes_word),
            ["файл .md", "файла .md", "файлов .md", "файлов .md", "файл .md", "файла .md", "файлов .md"]);
    }
}

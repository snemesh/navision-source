// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a link points at — a web address, a file (with a line) or a chat
//! of Помощник (`nova-chat:N`, [`CHAT`]) — and
//! the addresses and absolute paths found in plain text, which become
//! links too. A path may have spaces in its names (`~/Videos/Записи
//! экрана/Запись экрана 2026-10-31 в 13.24.30.mp4`): the text is not
//! looked up on disk, so it is told by the words around it — a path on a
//! line of its own, in quotes, or with more of the path (a `/`, a file's
//! `.ext`) after the space ([`spaced_end`]).

mod name;
pub use name::{folders, name, names};

/// Where a link goes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Link {
    /// `http(s)://…` or `mailto:…`.
    Url(String),
    /// A file or folder; relative ones are taken from the chat's folder.
    /// `line`: from `path:12` (or `path:12:5`).
    Path { path: String, line: Option<u32> },
    /// A chat of Помощник by its id: `nova-chat:177`. Only Markdown names
    /// one (`[«Название»](nova-chat:177)`); plain text never becomes one.
    Chat(u64),
}

/// The scheme of a link to a chat of Помощник ([`Link::Chat`]).
pub const CHAT: &str = "nova-chat:";

impl Link {
    /// The link a Markdown destination names; none for an anchor (`#…`)
    /// or nothing.
    pub fn of(dest: &str) -> Option<Self> {
        let dest = dest.trim();
        if dest.is_empty() || dest.starts_with('#') {
            return None;
        }
        let lower = dest.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
            return Some(Self::Url(dest.to_string()));
        }
        if lower.starts_with(CHAT) {
            return dest[CHAT.len()..].trim_start_matches('/').parse().ok().map(Self::Chat);
        }
        // `file:/p` is the URI's short form (RFC 8089); `file:12` is a name and a line.
        if lower.starts_with("file:/") {
            // Split the line suffix while escaped colons still belong to the URI path.
            let uri = dest.split(['?', '#']).next().unwrap_or(dest);
            let (uri, line) = split_path_line(uri);
            let path = crate::uri::file_path(uri)?.into_os_string().into_string().ok()?;
            return Some(Self::Path { path, line });
        }
        if lower.contains("://") {
            return None;
        }
        Some(path_line(dest))
    }

    /// A whole string that reads as a link by itself (inline code that is
    /// a path or an address): an absolute or home path, or a web address.
    /// A path may have spaces in its names here: inline code is the path
    /// whole (but not a command with options, `/usr/bin/ls -la`).
    pub fn bare(s: &str) -> Option<Self> {
        let s = s.trim();
        let lower = s.to_ascii_lowercase();
        if (lower.starts_with("http://") || lower.starts_with("https://")) && !s.contains(char::is_whitespace) {
            return Some(Self::Url(s.to_string()));
        }
        let words_ok = s.split(' ').skip(1).all(|w| !w.is_empty() && !w.starts_with('-') && !path_start(w));
        let path = path_start(s) && s.len() > 1 && words_ok && s.chars().all(|c| path_char_or_colon(c) || c == ' ');
        (path && !command(s)).then(|| path_line(s))
    }
}

/// `path` with its `:line` (and `:column`) split off.
fn path_line(path: &str) -> Link {
    let (path, line) = split_path_line(path);
    Link::Path { path: path.to_string(), line }
}

fn split_path_line(path: &str) -> (&str, Option<u32>) {
    let mut parts = path.rsplitn(3, ':');
    let last = parts.next().unwrap_or_default();
    let mid = parts.next();
    let first = parts.next();
    let num = |s: &str| (!s.is_empty() && s.len() <= 7 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    match (first, mid, num(last)) {
        (Some(p), Some(m), Some(_)) if num(m).is_some() => (p, num(m)),
        (_, Some(_), Some(l)) => (&path[..path.len() - last.len() - 1], Some(l)),
        _ => (path, None),
    }
}

/// The folders at the root of a Linux system: `/tmp` alone is a path.
const ROOT_DIRS: &[&str] = &[
    "bin", "boot", "dev", "etc", "home", "lib", "lib32", "lib64", "media", "mnt", "nix",
    "opt", "proc", "root", "run", "sbin", "snap", "srv", "sys", "tmp", "usr", "var",
];

/// Whether `body` (a path found, its `:line` included) is an agent's
/// slash command and no path: one name after a single `/`, without a
/// file's `.ext` and not a folder at the root — `/btw`, `/clear`,
/// `/review` (#846). `/etc`, `/tmp/x`, `/notes.md` and `~/x` are paths.
fn command(body: &str) -> bool {
    let Some(name) = body.strip_prefix('/') else { return false };
    let name = name.split(':').next().unwrap_or_default();
    !name.contains(['/', ' ']) && !has_ext(name) && !ROOT_DIRS.contains(&name)
}

fn path_start(s: &str) -> bool {
    (s.starts_with('/') && !s.starts_with("//")) || s.starts_with("~/")
}

fn path_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | '@' | '%' | '~' | '=')
}

fn path_char_or_colon(c: char) -> bool {
    path_char(c) || c == ':'
}

/// May a link start right after `prev`?
fn opens(prev: Option<char>) -> bool {
    prev.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '«' | '"' | '\'' | '“' | '„' | '<'))
}

/// The quote or bracket that closes the one a link starts after.
fn closing(open: char) -> Option<char> {
    Some(match open {
        '"' => '"',
        '\'' => '\'',
        '«' => '»',
        '“' => '”',
        '„' => '“',
        '(' => ')',
        '[' => ']',
        '<' => '>',
        _ => return None,
    })
}

/// Web addresses and absolute paths in `text`: their byte ranges and links.
/// Punctuation after them (a full stop, a closing bracket) stays out.
pub fn find(text: &str) -> Vec<(usize, usize, Link)> {
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut line = 0;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if opens(prev) {
            if let Some(end) = url_end(rest) {
                out.push((i, i + end, Link::Url(rest[..end].to_string())));
                prev = rest[..end].chars().last();
                i += end;
                continue;
            }
            let at = At { alone: text[line..i].trim().is_empty(), close: prev.and_then(closing) };
            if let Some(end) = path_end(rest, at) {
                out.push((i, i + end, path_line(&rest[..end])));
                prev = rest[..end].chars().last();
                i += end;
                continue;
            }
        }
        prev = Some(c);
        i += c.len_utf8();
        if c == '\n' {
            line = i;
        }
    }
    out
}

/// Where a path starts in its text: alone on its line (nothing but spaces
/// before it), and the quote that closes the one before it.
#[derive(Debug, Clone, Copy, Default)]
struct At {
    alone: bool,
    close: Option<char>,
}

/// The length of the web address `s` starts with.
fn url_end(s: &str) -> Option<usize> {
    let lower: String = s.chars().take(8).collect::<String>().to_ascii_lowercase();
    let scheme = if lower.starts_with("https://") {
        8
    } else if lower.starts_with("http://") {
        7
    } else {
        return None;
    };
    let mut end = s.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '»' | '`')).unwrap_or(s.len());
    loop {
        let t = &s[..end];
        let Some(last) = t.chars().last() else { break };
        let unbalanced = last == ')' && t.matches('(').count() < t.matches(')').count();
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_') || unbalanced {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    (end > scheme + 1).then_some(end)
}

/// The length of the absolute or home path `s` starts with, its `:line`
/// included; spaces in its names as [`spaced_end`] tells.
fn path_end(s: &str, at: At) -> Option<usize> {
    if !path_start(s) {
        return None;
    }
    let plain = s.find(|c: char| !path_char(c)).unwrap_or(s.len());
    let mut end = spaced_end(s, at).filter(|&e| e > plain).unwrap_or(plain);
    // `:12` or `:12:5` after it.
    for _ in 0..2 {
        let rest = &s[end..];
        let digits = rest.strip_prefix(':').map(|r| r.len() - r.trim_start_matches(|c: char| c.is_ascii_digit()).len()).unwrap_or(0);
        if digits == 0 {
            break;
        }
        end += 1 + digits;
    }
    while let Some(last) = s[..end].chars().last().filter(|c| matches!(c, '.' | '-' | '=' | '+')) {
        end -= last.len_utf8();
    }
    let body = &s[..end];
    // A path has letters after its slash: «/» alone or «/ 2» is not one.
    let named = body.trim_start_matches(['/', '~']).chars().next().is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_');
    (named && body.len() >= 2 && !command(body)).then_some(end)
}

/// `word` ends as a file's name does: `.mp4`, `.tar.gz` — a dot and one to
/// five letters or digits, a letter among them (not `в 13.24`).
fn has_ext(word: &str) -> bool {
    let word = word.trim_end_matches(['.', '-', '=', '+']);
    word.rsplit_once('.').is_some_and(|(name, ext)| !name.is_empty() && (1..=5).contains(&ext.chars().count()) && ext.chars().all(char::is_alphanumeric) && ext.chars().any(char::is_alphabetic))
}

/// The end of the path `s` starts with when its names have spaces in
/// them; none when they are not told to. The words after the first space
/// are taken while each is path text after a single space and none starts
/// another path or an option (`-x`), and kept when:
/// - the quote the path opened after closes right after them (`«…»`);
/// - they end the line and the path is alone on it, or the last of them
///   is a file's name (`.mp4`);
/// - up to the last word with a `/` in it (`Записи экрана/…`), and after
///   that up to the last file's name.
///
/// A click looks at the disk and cuts a path that is not there back at
/// its spaces (`nova_launch::link`), so a guess too long still opens.
fn spaced_end(s: &str, at: At) -> Option<usize> {
    // The words: byte ranges, the first one the path's start. A word that
    // ends a sentence (`…/out. Готово`) ends them.
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    let mut end = s.len();
    for (i, c) in s.char_indices() {
        if path_char(c) {
            continue;
        }
        if c == ' ' && i > start {
            words.push((start, i));
            start = i + 1;
            let next = &s[start..];
            if s[..i].ends_with('.') || path_start(next) || next.starts_with('-') {
                end = start;
                break;
            }
            continue;
        }
        end = i;
        break;
    }
    if end > start {
        words.push((start, end));
    }
    if words.len() < 2 {
        return None;
    }
    let word = |w: (usize, usize)| &s[w.0..w.1];
    let last = *words.last()?;
    let whole = last.1 - (word(last).len() - word(last).trim_end_matches(['.', '-', '=', '+']).len());
    let after = &s[whole..];
    if at.close.is_some_and(|q| after.starts_with(q)) {
        return Some(whole);
    }
    let rest = after.trim_start_matches(['.', ',', ';', ':', '!', '?', ')', ']', '»', '”', '"', '\'']).trim_start_matches([' ', '\t']);
    if (rest.is_empty() || rest.starts_with('\n')) && (at.alone || has_ext(word(last))) {
        return Some(whole);
    }
    let mut best = None;
    let mut slash = false;
    for &w in &words[1..] {
        if word(w).contains('/') {
            slash = true;
            best = Some(w.1);
        } else if slash && has_ext(word(w)) {
            best = Some(w.1);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(&str, Link)> {
        find(text).into_iter().map(|(a, z, l)| (&text[a..z], l)).collect()
    }

    fn path(p: &str, line: Option<u32>) -> Link {
        Link::Path { path: p.into(), line }
    }

    #[test]
    fn a_chat_link_names_the_chat_and_text_never_does() {
        assert_eq!(Link::of("nova-chat:177"), Some(Link::Chat(177)));
        assert_eq!(Link::of("nova-chat://5"), Some(Link::Chat(5)));
        assert_eq!(Link::of("nova-chat:x"), None, "no id, no link (never a path «nova-chat»)");
        assert_eq!(Link::bare("nova-chat:177"), None);
    }

    #[test]
    fn addresses_and_paths_in_text_without_the_punctuation_after_them() {
        let text = "См. https://example.com/a_(b). Файл /etc/os-release, лог ~/logs/x.log: и (src /home/u/p/main.rs:42).";
        assert_eq!(
            found(text),
            [
                ("https://example.com/a_(b)", Link::Url("https://example.com/a_(b)".into())),
                ("/etc/os-release", path("/etc/os-release", None)),
                ("~/logs/x.log", path("~/logs/x.log", None)),
                ("/home/u/p/main.rs:42", path("/home/u/p/main.rs", Some(42))),
            ]
        );
    }

    #[test]
    fn slashes_inside_words_and_numbers_are_not_paths() {
        assert!(found("и/или 1/2 скорость 10 МБ/с, / и // комментарий").is_empty(), "{:?}", found("и/или 1/2 скорость 10 МБ/с, / и // комментарий"));
        assert!(found("http:// без адреса").is_empty());
    }

    #[test]
    fn paths_with_spaces_in_their_names_are_found_whole() {
        let video = "/home/user/Videos/Записи экрана/Запись экрана 2026-10-31 в 13.24.30.mp4";
        // Alone on its line, as an answer writes it.
        assert_eq!(found(video), [(video, path(video, None))]);
        assert_eq!(found(&format!("Нашёл:\n{video}\nЭто MP4.")), [(video, path(video, None))]);
        assert_eq!(found("/home/u/Videos/Записи экрана"), [("/home/u/Videos/Записи экрана", path("/home/u/Videos/Записи экрана", None))], "a folder alone on its line");
        // In a sentence: a file's name ends it, or a `/` after the space.
        assert_eq!(found(&format!("Сохранено в {video}.")), [(video, path(video, None))]);
        assert_eq!(found(&format!("Файл {video} — это она")), [(video, path(video, None))]);
        assert_eq!(found("Папка /home/u/Записи экрана/ пуста"), [("/home/u/Записи экрана/", path("/home/u/Записи экрана/", None))]);
        assert_eq!(found("см. /a/My Docs/main.rs:12 там"), [("/a/My Docs/main.rs:12", path("/a/My Docs/main.rs", Some(12)))]);
        // In quotes: up to the closing one.
        assert_eq!(found("Открой «~/Мои документы» и всё"), [("~/Мои документы", path("~/Мои документы", None))]);
        assert_eq!(found("Открой \"/srv/My Data\" и всё"), [("/srv/My Data", path("/srv/My Data", None))]);
    }

    #[test]
    fn words_after_a_path_stay_words() {
        assert_eq!(found("Файл /etc/hosts содержит хосты"), [("/etc/hosts", path("/etc/hosts", None))]);
        assert_eq!(found("Готово: /tmp/out. Дальше b.txt"), [("/tmp/out", path("/tmp/out", None))]);
        assert_eq!(found("Сравни /a/x и /a/y.txt"), [("/a/x", path("/a/x", None)), ("/a/y.txt", path("/a/y.txt", None))]);
        assert_eq!(found("Запусти /usr/bin/ls -la сейчас"), [("/usr/bin/ls", path("/usr/bin/ls", None))]);
        assert_eq!(found("Лог /var/log/x и в 13.24 всё"), [("/var/log/x", path("/var/log/x", None))], "no file's name: 13.24 is a time");
        assert_eq!(found("/var/log — журналы"), [("/var/log", path("/var/log", None))]);
    }

    #[test]
    fn slash_commands_are_not_paths() {
        // #846: «/btw» in an answer was drawn as a link to nowhere.
        assert!(found("Спросите через /btw, пока агент работает").is_empty(), "{:?}", found("Спросите через /btw, пока агент работает"));
        assert!(found("Команды /clear и /review:").is_empty());
        assert!(found("«/btw»").is_empty());
        assert_eq!(Link::bare("/btw"), None, "inline code `/btw` stays code");
        // Paths of one name still are.
        assert_eq!(found("Папка /tmp пуста"), [("/tmp", path("/tmp", None))]);
        assert_eq!(found("Файл /notes.md:3"), [("/notes.md:3", path("/notes.md", Some(3)))]);
        assert_eq!(Link::bare("/etc"), Some(path("/etc", None)));
        assert_eq!(found("Лог ~/btw"), [("~/btw", path("~/btw", None))]);
    }

    #[test]
    fn file_uri_decodes_the_path_before_opening() {
        assert_eq!(Link::of("file:///tmp/a%20b%3A42"), Some(path("/tmp/a b:42", None)));
    }

    #[test]
    fn file_uri_accepts_localhost_and_keeps_the_line() {
        assert_eq!(Link::of("file://localhost/tmp/a.txt:12:5"), Some(path("/tmp/a.txt", Some(12))));
    }

    #[test]
    fn file_uri_distinguishes_encoded_names_from_line_suffixes() {
        assert_eq!(Link::of("file:///tmp/a%3A42:12?x=:90#ignored"), Some(path("/tmp/a:42", Some(12))));
        assert_eq!(Link::of("file://remote/tmp/a.txt:12"), None);
        assert_eq!(Link::of("file://localhost"), None);
        assert_eq!(Link::of("file://"), None);
    }

    #[test]
    fn destinations_name_addresses_files_and_lines() {
        assert_eq!(Link::of("https://x.org"), Some(Link::Url("https://x.org".into())));
        assert_eq!(Link::of("file:///tmp/a.txt"), Some(path("/tmp/a.txt", None)));
        assert_eq!(Link::of("src/main.rs:10:3"), Some(path("src/main.rs", Some(10))));
        assert_eq!(Link::of("#раздел"), None);
        assert_eq!(Link::of("ftp://x"), None);
        assert_eq!(Link::bare("/srv/www/index.html:7"), Some(path("/srv/www/index.html", Some(7))));
        assert_eq!(Link::bare("cargo test"), None);
        assert_eq!(Link::bare("a-2.txt"), None, "a relative name in code stays code");
        assert_eq!(Link::bare("/home/u/Записи экрана/a b.mp4"), Some(path("/home/u/Записи экрана/a b.mp4", None)), "code is the path whole");
        assert_eq!(Link::bare("/usr/bin/ls -la"), None, "a command with options");
        assert_eq!(Link::bare("/bin/cp /a /b"), None, "two paths");
    }

    // Review-2 (w18): Markdown links to files that open the wrong place.

    #[test]
    fn review2_a_short_file_uri_is_a_file() {
        // `file:/p` is a file URI (RFC 8089), as `uri::file_path` reads it;
        // here it became a relative path «file:/tmp/a.txt» from the chat's folder.
        assert_eq!(Link::of("file:/tmp/a.txt"), Some(path("/tmp/a.txt", None)));
        assert_eq!(Link::of("FILE:/tmp/a%20b.txt:7"), Some(path("/tmp/a b.txt", Some(7))));
        assert_eq!(Link::of("file:12"), Some(path("file", Some(12))), "a file named «file», at a line");
    }
}

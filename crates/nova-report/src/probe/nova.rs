// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own logs, as they already are on disk: the compositor's log of
//! this session and the one before (`nova-comp.log`, `.prev.log`), the
//! log of the last crash when it is recent, and the session holder's
//! (`nova-hold.log`). Only NovaOS's own warnings and errors are taken —
//! never the lines other programs write into the same log (a browser's),
//! never what Помощник and the voice say (their logs carry what people
//! said) — repeats folded, fields that may carry content hidden, every line
//! redacted, and only the latest of them. Panics are taken wherever they are.

use super::{time, Ctx};
use crate::model::Section;
use regex::Regex;
use std::sync::OnceLock;

/// Lines of each log shown: the latest ones.
const SHOWN: usize = 60;
/// The end of a log read, bytes. Why: the trouble now is at its end, and
/// nested copies (stands, agents' desks) may make a log of hundreds of MB.
/// What it cuts: older lines of a long session, the counts say «в конце журнала».
const LOG_TAIL: u64 = 8 << 20;
/// A crash log older than this is not about the trouble now.
const CRASH_AGE: std::time::Duration = std::time::Duration::from_secs(7 * 86_400);

/// Targets whose lines may carry what people said or typed: left out.
const PRIVATE: &[&str] = &["nova_agent", "nova_brain", "nova_voice", "nova_voxd", "nova_mcp", "nova_dictation", "nova_comp::dictation", "nova_comp::agent",
    "nova_keyring"];

/// A line of the `tracing` format NovaOS writes: its moment, level, target, the rest.
fn tracing_line() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    let moment = r"^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)(?:\.\d+)?Z";
    R.get_or_init(|| Regex::new(&format!(r"{moment}\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+([\w:]+):\s?(.*)$")).expect("a valid pattern"))
}

/// Fields whose values may be content (a window's title, a typed text, a command line).
fn content_fields() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    let names = "title|text|prompt|query|said|transcript|words|content|body|url|uri|cmd|command|args|argv|exec|label|summary";
    // `window_title=` as `title=`; a quoted value to its closing quote, past escaped ones.
    R.get_or_init(|| Regex::new(&format!(r#"\b(\w*?(?:{names}))=("(?:[^"\\]|\\.)*"|\S+)"#)).expect("a valid pattern"))
}

/// A NovaOS line of a log, kept: its moment (seconds since the epoch), level, target and what it says.
#[derive(Debug, PartialEq)]
pub struct Kept {
    pub secs: i64,
    pub level: String,
    pub target: String,
    pub said: String,
}

/// `2026-11-14T16:23:13Z` to seconds since the epoch (`libc::timegm`).
fn epoch(c: &regex::Captures<'_>) -> i64 {
    let n = |i: usize| c[i].parse::<i32>().unwrap_or(0);
    // Safety: plain data, filled here; timegm reads it only.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    (tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec) = (n(1) - 1900, n(2) - 1, n(3), n(4), n(5), n(6));
    unsafe { libc::timegm(&mut tm) as i64 }
}

/// NovaOS's lines of `log` worth the report: warnings and errors of its
/// own targets (and Smithay's), the line that says what it draws with.
pub fn kept(log: &str) -> Vec<Kept> {
    log.lines()
        .filter_map(|raw| {
            let line = crate::redact::strip_ansi(raw);
            let c = tracing_line().captures(&line)?;
            let (level, target, said) = (&c[7], &c[8], &c[9]);
            let ours = target.starts_with("nova") || target.starts_with("smithay");
            let wanted = matches!(level, "WARN" | "ERROR") || said.starts_with("gpu:") || said.contains("NovaOS compositor starting");
            (ours && wanted && !PRIVATE.iter().any(|p| target.starts_with(p))).then(|| Kept {
                secs: epoch(&c),
                level: level.to_string(),
                target: target.to_string(),
                said: content_fields().replace_all(said, "$1=…").into_owned(),
            })
        })
        .collect()
}

/// `kept` with repeats of one message folded into its last line: «×N».
pub fn folded(kept: Vec<Kept>) -> Vec<(Kept, usize)> {
    let mut out: Vec<(Kept, usize)> = Vec::new();
    for k in kept {
        match out.iter().position(|(o, _)| o.target == k.target && o.said == k.said) {
            Some(i) => {
                let (_, n) = out.remove(i);
                out.push((k, n + 1));
            }
            None => out.push((k, 1)),
        }
    }
    out
}

/// Panics anywhere in `log`, with the line after (where Rust says the message).
pub fn panics(log: &str) -> Vec<String> {
    let lines: Vec<String> = log.lines().map(crate::redact::strip_ansi).collect();
    lines.iter().enumerate().filter(|(_, l)| l.contains("panicked at")).map(|(i, l)| [l.as_str(), lines.get(i + 1).map_or("",
        String::as_str)].join(" ").trim().to_string()).collect()
}

/// The last `limit` bytes of `path`, from the first whole line in them.
fn tail(path: &std::path::Path, limit: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let from = len.saturating_sub(limit);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some(if from > 0 { text.split_once('\n').map_or(String::new(), |(_, rest)| rest.to_string()) } else { text })
}

pub fn read(cx: &mut Ctx<'_>) -> Section {
    let mut s = Section::new("Журналы NovaOS");
    let dir = cx.host.state();
    let mut any = false;
    for (file, what) in [("nova-comp.log", "текущий сеанс"), ("nova-comp.prev.log", "предыдущий сеанс"), ("nova-comp.crash.log", "последнее падение")] {
        let path = dir.join(file);
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if file.contains("crash") && meta.modified().ok().and_then(|m| m.elapsed().ok()).is_none_or(|age| age > CRASH_AGE) {
            continue;
        }
        let Some(log) = tail(&path, LOG_TAIL) else { continue };
        any = true;
        let lines = kept(&log);
        // Nested copies (an agent's desk, a stand) write into the same log.
        let mut sockets: Vec<String> = Vec::new();
        for k in lines.iter().filter(|k| k.said.contains("NovaOS compositor starting")) {
            let socket = k.said.split("socket=").nth(1).and_then(|w| w.split_whitespace().next()).unwrap_or("?").trim_matches('"').to_string();
            if !sockets.contains(&socket) {
                sockets.push(socket);
            }
        }
        if sockets.len() > 1 {
            s.row(format!("{file}: копии NovaOS"), format!("в журнал пишут и вложенные копии (столы агентов, стенды): {}", sockets.join(", ")));
        }
        let started = lines.first().map(|k| time::local(k.secs)).unwrap_or_default();
        let warnings = lines.iter().filter(|k| k.level == "WARN").count();
        let errors = lines.iter().filter(|k| k.level == "ERROR").count();
        s.row(format!("{file} ({what})"), format!("ошибок {errors}, предупреждений {warnings}{}",
            if started.is_empty() { String::new() } else { format!(", первая запись {started}") }));
        let shown: Vec<String> = folded(lines)
            .into_iter()
            .map(|(k, n)| cx.red.line(&format!("{} {} {}: {}{}", time::clock(k.secs), k.level, k.target, k.said,
                if n > 1 { format!(" (×{n})") } else { String::new() })))
            .collect();
        s.block(format!("{file}: предупреждения и ошибки NovaOS"), shown, SHOWN);
        let p: Vec<String> = panics(&log).iter().map(|l| cx.red.line(l)).collect();
        cx.facts.nova_panics.extend(p.iter().cloned());
        s.block(format!("{file}: паники"), p, 10);
    }
    if let Ok(hold) = std::fs::read_to_string(dir.join("nova-hold.log")) {
        let restarts: Vec<String> = hold.lines().filter(|l| ["exit", "crash", "restart", "signal", "gave up",
            "died"].iter().any(|w| l.contains(w))).map(|l| cx.red.line(l)).collect();
        s.block("nova-hold.log: перезапуски и падения компоновщика", restarts, 20);
    }
    if !any {
        cx.gap("журналы NovaOS", format!("нет nova-comp.log в {}", cx.red.line(&dir.to_string_lossy())));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\x1b[2m2026-11-14T16:23:13.410291Z\x1b[0m \x1b[32m INFO\x1b[0m \x1b[2mnova_comp::backend::udev::gpu_info\x1b[0m\x1b[2m:\x1b[0m gpu: drawing with driver=\"amdgpu\"
2026-11-14T16:23:14.000000Z  WARN smithay::backend::egl::ffi: [EGL] 0x3003 (BAD_ALLOC) eglCreateWindowSurface
2026-11-14T16:23:15.000000Z  WARN smithay::backend::egl::ffi: [EGL] 0x3003 (BAD_ALLOC) eglCreateWindowSurface
2026-11-14T16:23:16.000000Z  WARN nova_comp::windows: window gone title=\"Переписка с Анной\" id=4
2026-11-14T16:23:16.500000Z  WARN nova_comp::windows: x window_title=\"say \\\"secret plan\\\" now\" id=5
2026-11-14T16:23:17.000000Z ERROR nova_agent::providers: the chat said something private
2026-11-14T16:23:18.000000Z  INFO nova_comp::state: a quiet line
[1082441:1082441:1114/175959.620089:ERROR:content/public/browser/web_contents_delegate.cc:325] Chrome's own line
thread 'main' panicked at crates/nova-comp/src/x.rs:1:2:
index out of bounds
";

    #[test]
    fn only_novaos_warnings_errors_and_its_gpu_line_are_kept() {
        let k = kept(LOG);
        let said: Vec<&str> = k.iter().map(|k| k.said.as_str()).collect();
        assert_eq!(said, ["gpu: drawing with driver=\"amdgpu\"", "[EGL] 0x3003 (BAD_ALLOC) eglCreateWindowSurface",
            "[EGL] 0x3003 (BAD_ALLOC) eglCreateWindowSurface", "window gone title=… id=4", "x window_title=… id=5"]);
        assert_eq!(k[0].secs, 1_794_673_393, "the moment is UTC");
        let f = folded(k);
        assert_eq!(f.len(), 4);
        assert_eq!(f.iter().find(|(k, _)| k.said.contains("EGL")).map(|(_, n)| *n), Some(2), "a repeat is folded");
    }

    #[test]
    fn panics_come_with_their_message() {
        assert_eq!(panics(LOG), ["thread 'main' panicked at crates/nova-comp/src/x.rs:1:2: index out of bounds"]);
    }
}

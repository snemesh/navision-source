// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Веб: ошибки консоли и сети» — the section a test browser adds to a
//! test session's report: how many console errors, exceptions, failed
//! requests and error responses there were while the session ran, and each
//! of them with its time from the session's start and the step under way.
//! Pure: a journal and a span in, markdown out.

use crate::words::report as w;
use super::journal::{ConsoleEntry, Journal, Level, Source};
use crate::tools::test::{Section, Span};

/// Rows the section lists at most; the rest are counted.
pub const MAX_ROWS: usize = 100;
/// Entries this long after the session's end still count (the last
/// gesture's errors may arrive a moment late).
const LATE_MS: u64 = 2_000;

/// The section for `span`, or `None` when the browser was not open during
/// it.
pub fn section(j: &Journal, span: &Span) -> Option<Section> {
    let end = span.begun_ms + span.end_ms + LATE_MS;
    if j.opened_ms > end || j.ended.as_ref().is_some_and(|(at, _)| *at < span.begun_ms) {
        return None;
    }
    let within = |at: u64| at >= span.begun_ms && at <= end;
    let net: Vec<_> = j.failures.iter().filter(|e| within(e.at_ms)).collect();
    // The browser's «Failed to load resource» of a request the network rows
    // already show is the same error twice.
    let shown = |e: &ConsoleEntry| e.source == Source::Log("network".into()) && net.iter().any(|n| e.place.as_deref() == Some(n.url.as_str()));
    let console: Vec<_> = j.console.iter().filter(|e| within(e.at_ms) && e.level >= Level::Warning && !shown(e)).collect();
    let errors: Vec<_> = console.iter().filter(|e| e.level == Level::Error).collect();
    let exceptions = errors.iter().filter(|e| e.source == Source::Exception).count();
    let warnings = console.len() - errors.len();
    let failed = net.iter().filter(|e| e.failure.is_some()).count();
    let answered = net.len() - failed;

    let mut md = format!("## {}\n\n", w::web_head());
    md.push_str(&format!("{}\n\n", w::web_about()));
    md.push_str(&format!(
        "| | |\n|---|---|\n| {} | {} ({}) |\n| {} | {warnings} |\n| {} | {failed} |\n| {} | {answered} |\n",
        w::console_errors(),
        errors.len(),
        w::exceptions(exceptions),
        w::console_warnings(),
        w::failed_requests(),
        w::error_answers()
    ));
    let mut rows: Vec<(u64, u64, String, String)> = errors
        .iter()
        .map(|e| {
            let place = e.place.as_deref().map_or(String::new(), |p| format!(" — {p}"));
            (e.at_ms, e.seq, w::console(e.source.name()), format!("{}{place}", first_line(&e.text)))
        })
        .chain(net.iter().map(|e| {
            let method = e.method.as_deref().map_or(String::new(), |m| format!("{m} "));
            let kind = e.kind.as_deref().map_or(String::new(), |k| format!(" ({k})"));
            (e.at_ms, e.seq, w::network().into(), format!("{method}{} → {}{kind}", e.url, e.result()))
        }))
        .collect();
    rows.sort_by_key(|(at, seq, _, _)| (*at, *seq));
    if rows.is_empty() {
        md.push_str(&format!("\n{}\n", w::web_clean()));
    } else {
        md.push_str(&format!("\n| {} |\n|---|---|---|---|\n", [w::time(), w::step(), w::place(), w::what()].join(" | ")));
        for (at, _, place, what) in rows.iter().take(MAX_ROWS) {
            let offset = span.offset(*at);
            let step = match span.step_at(offset) {
                (_, "") => w::before_first().to_string(),
                (i, name) => format!("{i}. {name}"),
            };
            md.push_str(&format!("| {} | {} | {place} | {} |\n", clock(offset), cell(&step), cell(&shorten(what, 300))));
        }
        if rows.len() > MAX_ROWS {
            md.push_str(&format!("\n{}\n", w::more_rows(rows.len() - MAX_ROWS)));
        }
    }
    if j.console.dropped() + j.failures.dropped() > 0 {
        md.push_str(&format!("\n{}\n", w::ring(super::journal::RING)));
    }
    let brief = format!("Web: {} console error(s), {warnings} warning(s), {} failed request(s) or error response(s).", errors.len(), net.len());
    Some(Section { markdown: md, brief })
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

/// `03:12` from the start (`1:03:12` past an hour), as the rest of the
/// report.
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Text that stays inside one table cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::journal::{ConsoleEntry, NetEntry};
    use super::*;

    const T0: u64 = 1_793_000_000_000;

    fn span() -> Span {
        Span { begun_ms: T0, end_ms: 60_000, steps: vec![(0, String::new()), (10_000, "Открыть корзину".into()), (40_000, "Оплатить".into())] }
    }

    fn log(j: &mut Journal, at: u64, level: Level, source: Source, text: &str) {
        j.console(ConsoleEntry { seq: 0, at_ms: at, level, source, text: text.into(), place: Some("http://shop/app.js:10".into()), page: "http://shop/".into() });
    }

    fn net(j: &mut Journal, at: u64, url: &str, status: Option<u16>, failure: Option<&str>) {
        j.network(NetEntry { seq: 0, at_ms: at, method: Some("GET".into()), url: url.into(), status, status_text: if status == Some(404) { "Not Found".into() } else { String::new() }, failure: failure.map(Into::into), canceled: false, kind: Some("Fetch".into()), page: String::new() });
    }

    #[test]
    fn errors_are_counted_and_placed_in_steps() {
        let mut j = Journal::new(T0 - 5_000);
        log(&mut j, T0 - 1_000, Level::Error, Source::Console, "before the session");
        log(&mut j, T0 + 3_000, Level::Error, Source::Console, "boom | bang\n    at x");
        log(&mut j, T0 + 12_500, Level::Error, Source::Exception, "Uncaught TypeError: x is not a function");
        log(&mut j, T0 + 13_000, Level::Warning, Source::Console, "deprecated");
        log(&mut j, T0 + 13_500, Level::Info, Source::Console, "hello");
        net(&mut j, T0 + 12_000, "http://shop/api/cart", Some(404), None);
        // The same 404 as the browser logs it: not counted twice.
        j.console(ConsoleEntry { seq: 0, at_ms: T0 + 12_001, level: Level::Error, source: Source::Log("network".into()), text: "Failed to load resource: 404".into(), place: Some("http://shop/api/cart".into()), page: String::new() });
        // One the network rows do not have (it ended before the browser was followed).
        j.console(ConsoleEntry { seq: 0, at_ms: T0 + 12_002, level: Level::Error, source: Source::Log("network".into()), text: "Failed to load resource: 500".into(), place: Some("http://shop/early".into()), page: String::new() });
        net(&mut j, T0 + 41_000, "http://shop/api/pay", None, Some("net::ERR_CONNECTION_REFUSED"));
        net(&mut j, T0 + 41_500, "http://shop/ok", Some(200), None);
        let s = section(&j, &span()).unwrap();
        let md = &s.markdown;
        for part in [
            "## Веб: ошибки консоли и сети\n",
            "| Ошибки консоли | 3 (из них исключений: 1) |",
            "| 00:12 | 1. Открыть корзину | консоль: network | Failed to load resource: 500 — http://shop/early |",
            "| Предупреждения консоли | 1 |",
            "| Сбои запросов | 1 |",
            "| Ответы с ошибкой (4xx, 5xx) | 1 |",
            "| 00:03 | До первого шага | консоль: console | boom \\| bang — http://shop/app.js:10 |",
            "| 00:12 | 1. Открыть корзину | сеть | GET http://shop/api/cart → 404 Not Found (Fetch) |",
            "| 00:12 | 1. Открыть корзину | консоль: exception | Uncaught TypeError: x is not a function — http://shop/app.js:10 |",
            "| 00:41 | 2. Оплатить | сеть | GET http://shop/api/pay → net::ERR_CONNECTION_REFUSED (Fetch) |",
        ] {
            assert!(md.contains(part), "missing {part:?} in\n{md}");
        }
        assert!(!md.contains("before the session") && !md.contains("deprecated") && !md.contains("hello") && !md.contains("/ok"), "{md}");
        assert!(!md.contains("Failed to load resource: 404"), "a 404 the network rows show is not repeated: {md}");
        let cart = md.find("api/cart").unwrap();
        assert!(cart < md.find("TypeError").unwrap(), "rows go by time");
        assert_eq!(s.brief, "Web: 3 console error(s), 1 warning(s), 2 failed request(s) or error response(s).");
    }

    #[test]
    fn a_clean_session_says_so() {
        let j = Journal::new(T0 + 1_000);
        let md = section(&j, &span()).unwrap().markdown;
        assert!(md.contains("Ошибок консоли и сети за сеанс не было."), "{md}");
        assert!(md.contains("| Ошибки консоли | 0 (из них исключений: 0) |"));
    }

    #[test]
    fn a_browser_outside_the_session_says_nothing() {
        assert!(section(&Journal::new(T0 + 70_000), &span()).is_none(), "opened after the end");
        let mut j = Journal::new(T0 - 50_000);
        j.ended = Some((T0 - 1, "the browser closed".into()));
        assert!(section(&j, &span()).is_none(), "closed before the start");
        j.ended = Some((T0 + 5_000, "the browser closed".into()));
        assert!(section(&j, &span()).is_some(), "closed during the session");
    }

    #[test]
    fn long_lists_are_cut_and_dropped_entries_noted() {
        let mut j = Journal::with_ring(T0, 150);
        for i in 0..160 {
            log(&mut j, T0 + 100 + i, Level::Error, Source::Console, &format!("e{i}"));
        }
        let md = section(&j, &span()).unwrap().markdown;
        assert_eq!(md.lines().filter(|l| l.starts_with("| 00:00 |")).count(), MAX_ROWS);
        assert!(md.contains("И ещё 50 — "), "{md}");
        assert!(md.contains("более старые вытеснены"), "{md}");
    }
}
